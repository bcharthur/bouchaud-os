//! Reception TCP, PURE : options de la poignee, remise en ordre, fenetre.
//!
//! BOUCHAUD_TCP_RECEPTION_V1. Trigkey, 25/12 : 0,85 Mo/s sur un cable gigabit,
//! 9 % de segments renvoyes. Le SYN des prises n'annoncait rien : le pair
//! retombait sur des segments de 536 octets, une fenetre de 64 Kio, et ne
//! savait pas lesquels manquaient. Le SYN annonce desormais la taille de
//! segment (RFC 9293), l'echelle de fenetre (RFC 7323) et l'acquittement
//! selectif (RFC 2018). La fenetre dit la place REELLE : une application lente
//! ralentit le pair au lieu de faire grossir la memoire du noyau.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

pub const MSS: u16 = 1460;
/// Ce que le noyau garde pour une application qui n'a pas encore lu.
pub const FENETRE: usize = 1 << 20;
const ECHELLE: u8 = 5;
/// Taille de segment d'un pair qui n'annonce rien (RFC 9293).
const MSS_DEFAUT: u16 = 536;
const BLOCS_SACK: usize = 3;
/// Deux NOP, l'en-tete SACK, trois blocs.
pub const OPTIONS_MAX: usize = 4 + 8 * BLOCS_SACK;

pub const OPTIONS_SYN: [u8; 12] = [
    2, 4, (MSS >> 8) as u8, MSS as u8, // taille de segment
    1, 1, 4, 2, // acquittement selectif
    1, 3, 3, ECHELLE,
];

/// Ce que le pair a accepte dans son SYN-ACK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accord {
    pub mss: u16,
    /// Son decalage : ses fenetres se lisent multipliees par 2 puissance ceci.
    pub echelle: Option<u8>,
    pub sack: bool,
}

pub fn accord(mut o: &[u8]) -> Accord {
    let mut a = Accord { mss: MSS_DEFAUT, echelle: None, sack: false };
    while let Some(&genre) = o.first() {
        if genre == 0 { break; }
        if genre == 1 { o = &o[1..]; continue; }
        let Some(&n) = o.get(1) else { break };
        let n = n as usize;
        if n < 2 || n > o.len() { break; }
        match (genre, n) {
            (2, 4) => a.mss = u16::from_be_bytes([o[2], o[3]]).max(64),
            (3, 3) => a.echelle = Some(o[2].min(14)), // RFC 7323
            (4, 2) => a.sack = true,
            _ => {}
        }
        o = &o[n..];
    }
    a
}

/// Octets en ordre, pas encore lus. Lire avance un index : retirer quatre
/// kibioctets n'en deplace pas un million.
pub struct Tampon {
    octets: Vec<u8>,
    debut: usize,
}

impl core::ops::Deref for Tampon {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.octets[self.debut..] }
}

impl Tampon {
    pub fn prend(&mut self, n: usize) -> Vec<u8> {
        let n = n.min(self.len());
        let pris = self[..n].to_vec();
        self.debut += n;
        if self.debut == self.octets.len() {
            self.octets.clear();
            self.debut = 0;
        } else if self.debut >= FENETRE {
            self.octets.drain(..self.debut);
            self.debut = 0;
        }
        pris
    }
}

pub struct Reception {
    pub rx: Tampon,
    /// Prochain octet attendu.
    ack: u32,
    accord: Accord,
    /// Segments en avance, ranges par distance au debut du flux.
    avance: BTreeMap<u64, Vec<u8>>,
    avance_octets: usize,
    recus: u64,
    dernier: u64,
    /// Fin de la derniere fenetre annoncee, en distance au debut du flux.
    bord: u64,
}

impl Reception {
    pub fn neuve(ack: u32, accord: Accord) -> Self {
        Reception {
            rx: Tampon { octets: Vec::new(), debut: 0 }, ack, accord,
            avance: BTreeMap::new(), avance_octets: 0, recus: 0, dernier: 0, bord: 0,
        }
    }

    pub fn ack(&self) -> u32 { self.ack }

    /// Le FIN du pair consomme un numero de sequence sans porter d'octet.
    pub fn fin(&mut self) { self.ack = self.ack.wrapping_add(1); }

    /// Charge maximale d'un segment envoye au pair.
    pub fn mss_pair(&self) -> usize { self.accord.mss.min(1400) as usize }

    /// La place, en octets, que dit le champ `window` d'un segment du pair.
    pub fn fenetre_pair(&self, champ: u16) -> u32 { (champ as u32) << self.accord.echelle.unwrap_or(0) }

    pub fn trou(&self) -> bool { !self.avance.is_empty() }

    fn libre(&self) -> usize { FENETRE.saturating_sub(self.rx.len()) }

    /// Le champ `window` du prochain segment.
    pub fn fenetre(&mut self) -> u16 {
        let decalage = if self.accord.echelle.is_some() { ECHELLE } else { 0 };
        let champ = (self.libre() >> decalage).min(65535);
        self.bord = self.bord.max(self.recus + ((champ as u64) << decalage));
        champ as u16
    }

    /// Une lecture vient de rendre assez de place pour le dire au pair, qui
    /// s'etait arrete sur une fenetre presque close.
    pub fn a_rouvrir(&self) -> bool {
        let max = if self.accord.echelle.is_some() { FENETRE } else { 65535 };
        let annoncee = self.bord.saturating_sub(self.recus) as usize;
        annoncee < max / 4 && self.libre().min(max) >= annoncee + max / 4
    }

    pub fn accepte(&mut self, seq: u32, mut data: &[u8]) {
        let mut ecart = seq.wrapping_sub(self.ack) as i32 as i64;
        if ecart < 0 {
            let deja = (-ecart) as usize;
            if deja >= data.len() { return; }
            data = &data[deja..];
            ecart = 0;
        }
        // Hors de la place : jamais annonce, donc jamais du.
        if data.is_empty() || ecart as usize + data.len() > self.libre() { return; }
        if ecart == 0 {
            self.range(data);
            while let Some((&place, _)) = self.avance.first_key_value() {
                if place > self.recus { break; }
                let Some(suite) = self.avance.remove(&place) else { break };
                self.avance_octets -= suite.len();
                let deja = (self.recus - place) as usize;
                if deja < suite.len() { self.range(&suite[deja..]); }
            }
            return;
        }
        let place = self.recus + ecart as u64;
        self.dernier = place;
        // Des segments qui se recouvrent ne font pas depasser la fenetre.
        if self.avance_octets + data.len() > FENETRE { return; }
        if self.avance.get(&place).is_some_and(|d| d.len() >= data.len()) { return; }
        self.avance_octets += data.len();
        if let Some(ancien) = self.avance.insert(place, data.to_vec()) { self.avance_octets -= ancien.len(); }
    }

    fn range(&mut self, data: &[u8]) {
        self.rx.octets.extend_from_slice(data);
        self.ack = self.ack.wrapping_add(data.len() as u32);
        self.recus += data.len() as u64;
    }

    /// Options d'un ACK : ce qui est arrive au-dela du trou, le bloc du dernier
    /// segment recu d'abord. Rend la longueur ecrite, multiple de quatre.
    pub fn options(&self, o: &mut [u8; OPTIONS_MAX]) -> usize {
        if !self.accord.sack || self.avance.is_empty() { return 0; }
        let mut blocs: [(u64, u64); BLOCS_SACK] = [(0, 0); BLOCS_SACK];
        let mut n = 0;
        let mut pose = |b: (u64, u64)| {
            if b.0 <= self.dernier && self.dernier < b.1 {
                blocs.copy_within(0..BLOCS_SACK - 1, 1);
                blocs[0] = b;
                n = (n + 1).min(BLOCS_SACK);
            } else if n < BLOCS_SACK {
                blocs[n] = b;
                n += 1;
            }
        };
        let mut courant: Option<(u64, u64)> = None;
        for (&d, v) in &self.avance {
            let f = d + v.len() as u64;
            courant = match courant {
                Some((a, b)) if d <= b => Some((a, b.max(f))),
                Some(b) => { pose(b); Some((d, f)) }
                None => Some((d, f)),
            };
        }
        if let Some(b) = courant { pose(b); }
        o[..4].copy_from_slice(&[1, 1, 5, 2 + 8 * n as u8]);
        for (i, (d, f)) in blocs[..n].iter().enumerate() {
            let seq = |p: u64| self.ack.wrapping_add((p - self.recus) as u32).to_be_bytes();
            o[4 + 8 * i..8 + 8 * i].copy_from_slice(&seq(*d));
            o[8 + 8 * i..12 + 8 * i].copy_from_slice(&seq(*f));
        }
        4 + 8 * n
    }
}
