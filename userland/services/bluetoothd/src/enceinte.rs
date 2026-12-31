// SPDX-License-Identifier: MIT OR Apache-2.0
//! Une enceinte ou un casque Bluetooth « classique » (BOUCHAUD_BT_ENCEINTE_V1) :
//! recherche, appel, appairage, puis le flux A2DP. Cote source seulement.
//!
//! PUR : l'automate mange des evenements HCI et des trames ACL, et rend ce qu'il
//! faut envoyer. References : Core vol. 4 partie E (HCI), vol. 3 partie A
//! (L2CAP), AVDTP 1.3, A2DP 1.3.

extern crate alloc;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write;

use super::hci::{commande, nom_annonce, EVT_COMMAND_COMPLETE, EVT_COMMAND_STATUS, OP_MASQUE_EVENEMENTS};
use super::l2cap::{encode, Reassemblage};
use super::sbc;

const OP_RECHERCHE: u16 = 0x0401;
const OP_FIN_RECHERCHE: u16 = 0x0402;
const OP_APPELLE: u16 = 0x0405;
const OP_RACCROCHE: u16 = 0x0406;
const OP_ANNULE_APPEL: u16 = 0x0408;
const OP_CLE: u16 = 0x040B;
const OP_PAS_DE_CLE: u16 = 0x040C;
const OP_CODE: u16 = 0x040D;
const OP_AUTHENTIFIE: u16 = 0x0411;
const OP_CHIFFRE: u16 = 0x0413;
const OP_TAILLE_CLE: u16 = 0x1408;
/// BOUCHAUD_BT_CLE_FORTE_V1 : un intermediaire peut faire negocier une cle d'un
/// octet (CVE-2019-9506). La norme fixe depuis le minimum a sept.
const CLE_MIN: u8 = 7;
const OP_DEMANDE_NOM: u16 = 0x0419;
const OP_CAPACITES: u16 = 0x042B;
const OP_CONFIRME: u16 = 0x042C;
const OP_REFUSE_CONFIRMATION: u16 = 0x042D;
const OP_MODE_RECHERCHE: u16 = 0x0C45;
const OP_APPAIRAGE_SIMPLE: u16 = 0x0C56;
const OP_CLASSE: u16 = 0x0C24;
pub const OP_TAILLES: u16 = 0x1005;

/// Le masque du LE, plus les reponses etendues et l'appairage simple.
const MASQUE: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xBF, 0x3D];

/// Prepare le controleur au Bluetooth classique. Chaque commande rend un
/// Command Complete.
pub fn preparation() -> Vec<(u16, Vec<u8>)> {
    vec![
        (OP_MASQUE_EVENEMENTS, MASQUE.to_vec()),
        (OP_APPAIRAGE_SIMPLE, vec![1]),
        // Un ordinateur de bureau, qui sait envoyer du son.
        (OP_CLASSE, vec![0x04, 0x01, 0x20]),
        // Reponses etendues : le nom arrive sans avoir a le demander.
        (OP_MODE_RECHERCHE, vec![2]),
    ]
}

// --- La cle retenue --------------------------------------------------------------

const ENTETE: &str = "bouchaud-bluetooth/1";

/// La derniere enceinte appairee, pour s'y reconnecter sans appairage.
pub fn retient(adresse: &[u8; 6], cle: &[u8; 16]) -> String {
    let mut s = String::from(ENTETE);
    for champ in [&adresse[..], &cle[..]] {
        s.push('\n');
        for o in champ { let _ = write!(s, "{o:02x}"); }
    }
    s.push('\n');
    s
}

pub fn relit(texte: &[u8]) -> Option<([u8; 6], [u8; 16])> {
    let mut l = core::str::from_utf8(texte).ok()?.lines();
    if l.next()? != ENTETE { return None; }
    fn hexa<const N: usize>(t: &str) -> Option<[u8; N]> {
        if t.len() != 2 * N || !t.bytes().all(|c| c.is_ascii_hexdigit()) { return None; }
        let mut o = [0; N];
        for (i, o) in o.iter_mut().enumerate() { *o = u8::from_str_radix(&t[2 * i..2 * i + 2], 16).ok()?; }
        Some(o)
    }
    Some((hexa(l.next()?)?, hexa(l.next()?)?))
}

// --- Rechercher ----------------------------------------------------------------

/// Un appareil audio trouve. Adresse : octet de poids fort en premier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouvee { pub adresse: [u8; 6], pub rssi: i8, pub nom: Option<Vec<u8>>, repetition: u8, horloge: u16 }

#[derive(Default)]
pub struct Recherche { pub vues: Vec<Trouvee>, finie: bool, demande: usize }

fn a_l_envers(a: &[u8]) -> [u8; 6] {
    let mut o = [0u8; 6];
    for (o, a) in o.iter_mut().zip(a.iter().rev()) { *o = *a; }
    o
}

impl Recherche {
    /// `duree` en unites de 1,28 s.
    pub fn lance(duree: u8) -> Vec<u8> { commande(OP_RECHERCHE, &[0x33, 0x8B, 0x9E, duree.clamp(1, 0x30), 0]) }
    pub fn arrete() -> Vec<u8> { commande(OP_FIN_RECHERCHE, &[]) }

    fn voit(&mut self, e: &[u8], rssi: i8, avec_rssi: bool, etendu: &[u8]) {
        let c = if avec_rssi { 8 } else { 9 };
        // Classe majeure 4 : audio et video.
        if e[c + 1] & 0x1F != 4 { return; }
        let adresse = a_l_envers(&e[..6]);
        let nom = nom_annonce(etendu).filter(|n| !n.is_empty());
        if let Some(v) = self.vues.iter_mut().find(|v| v.adresse == adresse) {
            v.rssi = v.rssi.max(rssi);
            if v.nom.is_none() { v.nom = nom; }
        } else if self.vues.len() < 16 {
            self.vues.push(Trouvee { adresse, rssi, nom, repetition: e[6], horloge: u16::from_le_bytes([e[c + 3], e[c + 4]]) });
        }
    }

    /// Mange un evenement ; rend la commande suivante. `Err(())` : tout est vu.
    pub fn evenement(&mut self, brut: &[u8]) -> Result<Option<Vec<u8>>, ()> {
        let (Some(&code), Some(c)) = (brut.first(), brut.get(2..)) else { return Ok(None) };
        match code {
            0x02 | 0x22 => {
                for e in c.get(1..).unwrap_or(&[]).chunks_exact(14) {
                    self.voit(e, if code == 0x22 { e[13] as i8 } else { -127 }, code == 0x22, &[]);
                }
            }
            0x2F if c.len() >= 15 => self.voit(&c[1..15], c[14] as i8, true, &c[15..]),
            0x01 => { self.finie = true; return self.nom_suivant(); }
            EVT_COMMAND_STATUS if c.len() >= 4 && c[0] != 0 => match u16::from_le_bytes([c[2], c[3]]) {
                OP_RECHERCHE => return Err(()),
                OP_DEMANDE_NOM => { self.demande += 1; return self.nom_suivant(); }
                _ => {}
            },
            0x07 if self.finie && c.len() >= 7 => {
                let (adresse, nom) = (a_l_envers(&c[1..7]), c[7..].split(|o| *o == 0).next().unwrap_or(&[]));
                if c[0] == 0 && !nom.is_empty() {
                    if let Some(v) = self.vues.iter_mut().find(|v| v.adresse == adresse) { v.nom = Some(nom.to_vec()); }
                }
                self.demande += 1;
                return self.nom_suivant();
            }
            _ => {}
        }
        Ok(None)
    }

    fn nom_suivant(&mut self) -> Result<Option<Vec<u8>>, ()> {
        while let Some(v) = self.vues.get(self.demande) {
            if v.nom.is_none() {
                let mut p = a_l_envers(&v.adresse).to_vec();
                p.extend_from_slice(&[v.repetition, 0]);
                p.extend_from_slice(&(v.horloge | 0x8000).to_le_bytes());
                return Ok(Some(commande(OP_DEMANDE_NOM, &p)));
            }
            self.demande += 1;
        }
        Err(())
    }
}

// --- La liaison ------------------------------------------------------------------

pub enum Envoi { Commande(Vec<u8>), Acl(Vec<u8>) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etat { Appel, Authentification, Chiffrement, Signalisation, Decouverte, Capacites, Configuration, Ouverture, Media, Depart, Joue, Echec(&'static str) }

const CID_SIGNAL: u16 = 1;
const PSM_AVDTP: u16 = 0x0019;
const MTU: u16 = 672;

#[derive(Default)]
struct Canal { local: u16, distant: u16, mtu: usize, accepte: bool, configure: bool }

impl Canal {
    fn ouvert(&self) -> bool { self.accepte && self.configure }
}

pub struct Enceinte {
    pub etat: Etat,
    /// Cle de liaison neuve, a retenir pour la prochaine fois.
    pub cle_neuve: Option<[u8; 16]>,
    /// La cle retenue n'est plus acceptee : l'oublier.
    pub cle_perimee: bool,
    pair: [u8; 6],
    cle: Option<[u8; 16]>,
    handle: Option<u16>,
    taille_acl: usize,
    credits: usize,
    recus: Reassemblage,
    signal: Canal,
    media: Canal,
    suite: u8,
    transaction: u8,
    /// Points de sortie de l'enceinte encore a interroger ; le premier est l'elu.
    points: Vec<u8>,
    bitpool: u8,
    sequence: u16,
    horodatage: u32,
    envois: VecDeque<Envoi>,
}

/// Discover, Get Capabilities, Set Configuration, Open, Start.
const DECOUVRE: u8 = 1;
const CAPACITES: u8 = 2;
const CONFIGURE: u8 = 3;
const OUVRE: u8 = 6;
/// Bien plus qu'un appairage et l'ouverture d'un flux n'en demandent.
const ENVOIS_MAX: usize = 128;
const DEMARRE: u8 = 7;

/// Media Transport, puis SBC 48 kHz, stereo jointe, 16 blocs, 8 bandes, loudness.
fn capacites(bitpool: u8) -> [u8; 10] { [1, 0, 7, 6, 0, 0, 0x11, 0x15, 2, bitpool] }

impl Enceinte {
    /// `pair` : poids fort en premier. `tailles` : la reponse a `OP_TAILLES`.
    pub fn appelle(pair: [u8; 6], cle: Option<[u8; 16]>, tailles: &[u8]) -> Self {
        let u = |i: usize| tailles.get(i..i + 2).map_or(0, |o| u16::from_le_bytes([o[0], o[1]]) as usize);
        let mut e = Enceinte {
            etat: Etat::Appel, cle_neuve: None, cle_perimee: false, pair: a_l_envers(&pair), cle, handle: None,
            taille_acl: if u(0) == 0 { 310 } else { u(0).min(1020) }, credits: u(3).clamp(1, 16),
            recus: Reassemblage::new(), signal: Canal { local: 0x40, ..Canal::default() }, media: Canal { local: 0x41, ..Canal::default() },
            suite: 0, transaction: 0, points: Vec::new(), bitpool: 51, sequence: 0, horodatage: 0, envois: VecDeque::new(),
        };
        let mut p = e.pair.to_vec();
        p.extend_from_slice(&[0x18, 0xCC, 1, 0, 0, 0, 1]);
        e.commande(OP_APPELLE, &p);
        e
    }

    pub fn envoi(&mut self) -> Option<Envoi> {
        if matches!(self.envois.front(), Some(Envoi::Acl(_))) {
            if self.credits == 0 { return None; }
            self.credits -= 1;
        }
        self.envois.pop_front()
    }

    fn commande(&mut self, op: u16, p: &[u8]) { self.empile(Envoi::Commande(commande(op, p))); }

    /// L'appareil d'en face provoque nos reponses : il ne les fait pas s'entasser.
    fn empile(&mut self, e: Envoi) {
        if self.envois.len() < ENVOIS_MAX { self.envois.push_back(e); } else { self.echoue("L'appareil envoie trop de demandes"); }
    }

    fn commande_pair(&mut self, op: u16, suite: &[u8]) {
        let mut p = self.pair.to_vec();
        p.extend_from_slice(suite);
        self.commande(op, &p);
    }

    fn sdu(&mut self, cid: u16, charge: &[u8]) {
        let Some(h) = self.handle else { return };
        for t in encode(h, cid, charge, self.taille_acl) { self.empile(Envoi::Acl(t)); }
    }

    fn echoue(&mut self, raison: &'static str) {
        if !matches!(self.etat, Etat::Echec(_)) { self.etat = Etat::Echec(raison); }
    }

    /// Rend l'enceinte aux autres appareils. Le reste de la file est abandonne.
    pub fn raccroche(&mut self) {
        self.envois.clear();
        match self.handle {
            Some(h) => { let h = h.to_le_bytes(); self.commande(OP_RACCROCHE, &[h[0], h[1], 0x13]); }
            None => self.commande_pair(OP_ANNULE_APPEL, &[]),
        }
    }

    // --- HCI ----------------------------------------------------------------------

    pub fn evenement(&mut self, brut: &[u8]) {
        let (Some(&code), Some(c)) = (brut.first(), brut.get(2..)) else { return };
        let est_pair = |debut: usize| c.get(debut..debut + 6) == Some(&self.pair[..]);
        let est_lien = |debut: usize| c.get(debut..debut + 2).map(|o| u16::from_le_bytes([o[0], o[1]]) & 0xFFF) == self.handle && self.handle.is_some();
        match code {
            0x03 if c.len() >= 11 && est_pair(3) => {
                if c[0] != 0 {
                    return self.echoue(if c[0] == 0x04 { "L'appareil ne r\u{e9}pond pas" } else { "Connexion refus\u{e9}e" });
                }
                self.handle = Some(u16::from_le_bytes([c[1], c[2]]) & 0xFFF);
                self.authentifie();
            }
            0x05 if est_lien(1) => {
                self.handle = None;
                self.echoue("Appareil d\u{e9}connect\u{e9}");
            }
            // La cle retenue, une seule fois : refusee, on s'apparie de nouveau.
            0x17 if est_pair(0) => match self.cle {
                Some(k) => self.commande_pair(OP_CLE, &k),
                None => self.commande_pair(OP_PAS_DE_CLE, &[]),
            },
            0x16 if est_pair(0) => self.commande_pair(OP_CODE, b"\x040000\0\0\0\0\0\0\0\0\0\0\0\0"),
            // Ni ecran ni clavier : la personne a choisi cet appareil dans la liste.
            0x31 if est_pair(0) => self.commande_pair(OP_CAPACITES, &[3, 0, 4]),
            0x33 if c.len() >= 6 => {
                if est_pair(0) && self.etat == Etat::Authentification {
                    self.commande_pair(OP_CONFIRME, &[]);
                } else {
                    let autre = c[..6].to_vec();
                    self.commande(OP_REFUSE_CONFIRMATION, &autre);
                }
            }
            0x18 if est_pair(0) && c.len() >= 22 => {
                let mut k = [0u8; 16];
                k.copy_from_slice(&c[6..22]);
                self.cle = Some(k);
                self.cle_neuve = Some(k);
                self.cle_perimee = false;
            }
            0x06 if est_lien(1) && self.etat == Etat::Authentification => match c[0] {
                0 => {
                    self.etat = Etat::Chiffrement;
                    let h = self.handle.unwrap_or(0).to_le_bytes();
                    self.commande(OP_CHIFFRE, &[h[0], h[1], 1]);
                }
                0x05 | 0x06 if self.cle.take().is_some() => { self.cle_perimee = true; self.authentifie(); }
                _ => self.echoue("Appairage refus\u{e9} : mettez l'appareil en mode appairage"),
            },
            0x08 if est_lien(1) && self.etat == Etat::Chiffrement => {
                if c[0] != 0 || c.get(3) == Some(&0) { return self.echoue("Liaison non chiffr\u{e9}e"); }
                let h = self.handle.unwrap_or(0).to_le_bytes();
                self.commande(OP_TAILLE_CLE, &h);
            }
            0x13 => {
                for e in c.get(1..).unwrap_or(&[]).chunks_exact(4) {
                    if Some(u16::from_le_bytes([e[0], e[1]]) & 0xFFF) == self.handle {
                        self.credits += u16::from_le_bytes([e[2], e[3]]) as usize;
                    }
                }
            }
            EVT_COMMAND_STATUS if c.len() >= 4 && c[0] != 0 => match u16::from_le_bytes([c[2], c[3]]) {
                OP_APPELLE => self.echoue("Connexion impossible"),
                OP_AUTHENTIFIE | OP_CHIFFRE => self.echoue("Appairage impossible"),
                _ => {}
            },
            // Nombre, commande, statut, liaison, taille. Aucune donnee ne part avant.
            EVT_COMMAND_COMPLETE if self.etat == Etat::Chiffrement && c.get(1..3) == Some(&OP_TAILLE_CLE.to_le_bytes()[..]) => {
                if c.get(3) != Some(&0) || !est_lien(4) || c.get(6).is_none_or(|t| *t < CLE_MIN) {
                    return self.echoue("Liaison trop faiblement chiffr\u{e9}e");
                }
                self.etat = Etat::Signalisation;
                self.demande_canal(false);
            }
            EVT_COMMAND_COMPLETE => {}
            _ => {}
        }
    }

    fn authentifie(&mut self) {
        self.etat = Etat::Authentification;
        let h = self.handle.unwrap_or(0).to_le_bytes();
        self.commande(OP_AUTHENTIFIE, &h);
    }

    // --- L2CAP --------------------------------------------------------------------

    fn dit(&mut self, code: u8, id: u8, corps: &[u8]) {
        let mut m = vec![code, id];
        m.extend_from_slice(&(corps.len() as u16).to_le_bytes());
        m.extend_from_slice(corps);
        self.sdu(CID_SIGNAL, &m);
    }

    fn id(&mut self) -> u8 { self.suite = self.suite % 255 + 1; self.suite }

    fn demande_canal(&mut self, media: bool) {
        let (p, l) = (PSM_AVDTP.to_le_bytes(), if media { self.media.local } else { self.signal.local }.to_le_bytes());
        let id = self.id();
        self.dit(0x02, id, &[p[0], p[1], l[0], l[1]]);
    }

    pub fn acl(&mut self, trame: &[u8]) {
        let Some(s) = self.recus.recoit(trame) else { return };
        if Some(s.handle) != self.handle { return; }
        if s.cid == CID_SIGNAL {
            let mut reste = &s.charge[..];
            while reste.len() >= 4 {
                let l = u16::from_le_bytes([reste[2], reste[3]]) as usize;
                let Some(corps) = reste.get(4..4 + l) else { return };
                self.signal_recu(reste[0], reste[1], corps);
                reste = &reste[4 + l..];
            }
        } else if s.cid == self.signal.local {
            self.avdtp(&s.charge);
        }
    }

    fn signal_recu(&mut self, code: u8, id: u8, c: &[u8]) {
        let u = |i: usize| c.get(i..i + 2).map_or(0, |o| u16::from_le_bytes([o[0], o[1]]));
        match code {
            // L'appareil veut ouvrir un canal vers nous (telecommande, annuaire) :
            // rien ne l'attend.
            0x02 if c.len() >= 4 => self.dit(0x03, id, &[0, 0, c[2], c[3], 2, 0, 0, 0]),
            0x03 if c.len() >= 8 => {
                let (distant, local, resultat) = (u(0), u(2), u(4));
                let Some(canal) = self.canal(|k| k.local == local && k.distant == 0) else { return };
                match resultat {
                    0 => {
                        canal.distant = distant;
                        let id = self.id();
                        let (d, m) = (distant.to_le_bytes(), MTU.to_le_bytes());
                        self.dit(0x04, id, &[d[0], d[1], 0, 0, 1, 2, m[0], m[1]]);
                    }
                    1 => {}
                    _ => self.echoue("Cet appareil ne joue pas de son"),
                }
            }
            0x04 if c.len() >= 4 => {
                let local = u(0);
                let (mut mtu, mut mode, mut i) = (MTU as usize, 0u8, 4);
                while let (Some(&t), Some(&l)) = (c.get(i), c.get(i + 1)) {
                    match (t & 0x7F, l) {
                        (1, 2) => mtu = u(i + 2) as usize,
                        (4, 1..) => mode = c.get(i + 2).copied().unwrap_or(0),
                        _ => {}
                    }
                    i += 2 + l as usize;
                }
                let Some(canal) = self.canal(|k| k.local == local && k.distant != 0) else { return };
                let d = canal.distant.to_le_bytes();
                if mode != 0 {
                    // Seul le mode de base est parle.
                    return self.dit(0x05, id, &[d[0], d[1], 0, 0, 1, 0, 4, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                }
                canal.mtu = mtu.max(48);
                canal.configure = true;
                self.dit(0x05, id, &[d[0], d[1], 0, 0, 0, 0]);
                self.canal_pret(local);
            }
            0x05 if c.len() >= 6 => {
                let local = u(0);
                let resultat = u(4);
                let Some(canal) = self.canal(|k| k.local == local && k.distant != 0) else { return };
                match resultat {
                    0 => { canal.accepte = true; self.canal_pret(local); }
                    4 => {}
                    _ => self.echoue("R\u{e9}glage du canal refus\u{e9}"),
                }
            }
            0x06 if c.len() >= 4 => {
                self.dit(0x07, id, &c[..4]);
                if self.canal(|k| k.local == u(0) && k.distant != 0).is_some() { self.echoue("L'appareil a coup\u{e9} le son"); }
            }
            0x08 => self.dit(0x09, id, &c[..c.len().min(64)]),
            0x0A if c.len() >= 2 => self.dit(0x0B, id, &[c[0], c[1], 1, 0]),
            0x01 | 0x03 | 0x05 | 0x07 | 0x09 | 0x0B => {}
            _ => self.dit(0x01, id, &[0, 0]),
        }
    }

    fn canal(&mut self, choix: impl Fn(&Canal) -> bool) -> Option<&mut Canal> { [&mut self.signal, &mut self.media].into_iter().find(|k| choix(k)) }

    fn canal_pret(&mut self, local: u16) {
        if local == self.signal.local && self.signal.ouvert() && self.etat == Etat::Signalisation {
            self.etat = Etat::Decouverte;
            self.ordre(DECOUVRE, &[]);
        } else if local == self.media.local && self.media.ouvert() && self.etat == Etat::Media {
            self.etat = Etat::Depart;
            let p = self.points.first().copied().unwrap_or(0);
            self.ordre(DEMARRE, &[p << 2]);
        }
    }

    // --- AVDTP --------------------------------------------------------------------

    fn ordre(&mut self, signal: u8, corps: &[u8]) {
        self.transaction = (self.transaction + 1) & 15;
        let mut m = vec![self.transaction << 4, signal];
        m.extend_from_slice(corps);
        self.sdu(self.signal.distant, &m);
    }

    fn avdtp(&mut self, m: &[u8]) {
        // Un seul paquet par message : ces echanges tiennent dans la MTU.
        let (Some(&t), Some(&s)) = (m.first(), m.get(1)) else { return };
        if t & 0x0C != 0 { return; }
        let (genre, signal, c) = (t & 3, s & 0x3F, &m[2..]);
        if genre == 0 {
            // L'appareil interroge notre unique point de depart, ou nous previent.
            let mut r = vec![(t & 0xF0) | 2, signal];
            match signal {
                DECOUVRE => r.extend_from_slice(&[1 << 2, 0]),
                CAPACITES | 0x0C => r.extend_from_slice(&capacites(53)),
                // Arret, fermeture : le flux n'existe plus.
                8 | 0x0A => self.echoue("L'appareil a coup\u{e9} le son"),
                DEMARRE | 9 | 0x0D => {}
                _ => r[0] = (t & 0xF0) | 1,
            }
            return self.sdu(self.signal.distant, &r);
        }
        if t >> 4 != self.transaction { return; }
        let attendu = match self.etat {
            Etat::Decouverte => DECOUVRE,
            Etat::Capacites => CAPACITES,
            Etat::Configuration => CONFIGURE,
            Etat::Ouverture => OUVRE,
            Etat::Depart => DEMARRE,
            _ => return,
        };
        if signal != attendu { return; }
        if genre != 2 {
            if self.etat == Etat::Capacites { self.points.remove(0); return self.interroge(); }
            return self.echoue("L'appareil refuse le flux audio");
        }
        let point = self.points.first().copied().unwrap_or(0) << 2;
        match self.etat {
            Etat::Decouverte => {
                // Une sortie audio libre.
                self.points = c.chunks_exact(2).filter(|p| p[0] & 2 == 0 && p[1] >> 4 == 0 && p[1] & 8 != 0).map(|p| p[0] >> 2).collect();
                self.interroge();
            }
            Etat::Capacites => {
                let mut i = 0;
                let mut max = None;
                while let (Some(&k), Some(&l)) = (c.get(i), c.get(i + 1)) {
                    if let (7, Some(&[0, 0, a, b, min, haut])) = (k, c.get(i + 2..i + 2 + l as usize)) {
                        if a & 0x11 == 0x11 && b & 0x15 == 0x15 && min <= 51 { max = Some(haut.min(51)); }
                    }
                    i += 2 + l as usize;
                }
                match max {
                    Some(b) if b >= 2 => {
                        self.bitpool = b;
                        self.etat = Etat::Configuration;
                        let mut p = vec![point, 1 << 2];
                        p.extend_from_slice(&capacites(b));
                        self.ordre(CONFIGURE, &p);
                    }
                    _ => { self.points.remove(0); self.interroge(); }
                }
            }
            Etat::Configuration => { self.etat = Etat::Ouverture; self.ordre(OUVRE, &[point]); }
            Etat::Ouverture => { self.etat = Etat::Media; self.demande_canal(true); }
            Etat::Depart => self.etat = Etat::Joue,
            _ => {}
        }
    }

    fn interroge(&mut self) {
        match self.points.first() {
            Some(&p) => { self.etat = Etat::Capacites; self.ordre(CAPACITES, &[p << 2]); }
            None => self.echoue("Cet appareil ne joue pas de son"),
        }
    }

    // --- Le flux -------------------------------------------------------------------

    pub fn bitpool(&self) -> u8 { self.bitpool }

    /// Trames SBC par paquet : ce que l'appareil accepte, sans fragmenter.
    pub fn par_paquet(&self) -> usize {
        ((self.media.mtu.min(self.taille_acl.saturating_sub(4)).saturating_sub(13)) / sbc::longueur(self.bitpool)).clamp(1, 7)
    }

    /// L'air ne suit plus : mieux vaut un trou qu'un retard qui grandit.
    pub fn engorgee(&self) -> bool { self.envois.len() >= 8 }

    /// Envoie `n` trames SBC bout a bout.
    pub fn joue(&mut self, trames: &[u8], n: usize) {
        if self.etat != Etat::Joue { return; }
        let mut p = vec![0x80, 0x60];
        p.extend_from_slice(&self.sequence.to_be_bytes());
        p.extend_from_slice(&self.horodatage.to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, 1, n as u8 & 15]);
        p.extend_from_slice(trames);
        self.sequence = self.sequence.wrapping_add(1);
        self.horodatage = self.horodatage.wrapping_add((n * sbc::TRAMES) as u32);
        self.sdu(self.media.distant, &p);
    }
}
