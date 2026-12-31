// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_BLUETOOTHD_V1 -- le Bluetooth, hors du noyau.
//!
//! Tout ce qu'un appareil radio envoie se lit ici, dans un programme sans fichier,
//! sans reseau et sans droit de lancer quoi que ce soit : il n'a que deux tubes vers
//! le noyau (`protocole`). S'il tombe, le noyau le relance.

extern crate alloc;

mod att;
mod enceinte;
mod hci;
mod intel;
mod l2cap;
mod lien;
#[path = "../../commun/messages.rs"]
mod messages;
mod protocole;
mod sbc;
mod smp;

use std::collections::VecDeque;
use std::io::{Read, Write};

use enceinte::{Enceinte, Envoi, Etat};
use hci::{execute, Remontage, Transport};
use messages::{message, Lecteur};
use protocole::{de, vers};

const PROFONDEUR: usize = 64;
const FIRMWARE_MAX: usize = 4 << 20;
/// 5 x 1,28 s d'ecoute, puis les noms qui manquent : quinze secondes au plus.
const ECOUTE: u8 = 5;
/// Ce que dure l'ecoute d'une recherche.
const ECOUTE_LE: std::time::Duration = std::time::Duration::from_secs(8);
const RECHERCHE_TICS: u32 = 15_000 / protocole::TIC_MS as u32;
const OP_ANNULE_CONNEXION: u16 = 0x200E;
const OP_RACCROCHE: u16 = 0x0406;

/// Le noyau, vu comme un controleur Bluetooth.
#[derive(Default)]
struct Noyau {
    lecteur: Lecteur,
    evenements: VecDeque<Vec<u8>>,
    acl: VecDeque<Vec<u8>>,
    pcm: VecDeque<Vec<u8>>,
    ordres: VecDeque<(u8, Vec<u8>)>,
    morceaux: [Remontage; 2],
    /// Pendant l'amorcage, les donnees portent des evenements.
    amorce: bool,
    /// Une liaison est ouverte : ses donnees comptent.
    liaison: bool,
    arrete: bool,
    rompu: bool,
    sans_son: bool,
    firmware: Vec<u8>,
    firmware_la: Option<bool>,
}

impl Noyau {
    fn dit(&mut self, genre: u8, morceaux: &[&[u8]]) {
        let mut s = std::io::stdout().lock();
        // Sans noyau au bout, il n'y a plus rien a faire.
        if s.write_all(&message(genre, morceaux)).and_then(|_| s.flush()).is_err() { std::process::exit(0); }
    }

    fn journal(&mut self, texte: &str) { self.dit(de::JOURNAL, &[texte.as_bytes()]); }

    /// Lit et range UN message ; rend son genre.
    fn attend(&mut self) -> u8 {
        let (genre, c) = loop {
            match self.lecteur.prend() {
                Ok(Some(m)) => break m,
                Err(()) => std::process::exit(2),
                Ok(None) => {}
            }
            let mut t = [0u8; 8192];
            match std::io::stdin().lock().read(&mut t) {
                Ok(0) => std::process::exit(0),
                Ok(n) => self.lecteur.recoit(&t[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => std::process::exit(1),
            }
        };
        match genre {
            vers::RECU if c.len() > 3 => {
                let evenement = c[0] == 9 || self.amorce;
                let paquet = u16::from_le_bytes([c[1], c[2]]) as usize;
                if let Some(entier) = self.morceaux[!evenement as usize].recoit(!evenement, &c[3..], paquet) {
                    let file = if evenement { &mut self.evenements } else { &mut self.acl };
                    if file.len() >= PROFONDEUR { file.pop_front(); }
                    if evenement || self.liaison { file.push_back(entier); }
                }
            }
            vers::PCM => {
                if self.pcm.len() >= PROFONDEUR { self.pcm.pop_front(); }
                self.pcm.push_back(c);
            }
            vers::FIRMWARE => if self.firmware.len() + c.len() <= FIRMWARE_MAX { self.firmware.extend_from_slice(&c) },
            vers::FIRMWARE_FIN => self.firmware_la = Some(c == [1]),
            vers::ARRETE => self.arrete = true,
            vers::ENVOI_RATE => self.rompu = true,
            vers::SANS_SON => self.sans_son = true,
            vers::DEMARRE | vers::ETEINT | vers::CHERCHE | vers::CONNECTE => self.ordres.push_back((genre, c)),
            _ => {}
        }
        genre
    }

    fn fini(&self) -> bool { self.arrete || self.rompu }

    /// Un ordre commence : rien d'avant ne compte.
    fn a_neuf(&mut self) {
        *self = Noyau { lecteur: std::mem::take(&mut self.lecteur), ordres: std::mem::take(&mut self.ordres), ..Noyau::default() };
    }

    fn lit_firmware(&mut self, nom: &str) -> Option<Vec<u8>> {
        (self.firmware, self.firmware_la) = (Vec::new(), None);
        self.dit(de::DEMANDE_FIRMWARE, &[nom.as_bytes()]);
        while self.firmware_la.is_none() { self.attend(); }
        self.firmware_la.take()?.then(|| std::mem::take(&mut self.firmware))
    }

    fn etape(&mut self, e: Etape, d: &str) {
        self.journal(&format!("etape={e:?} statut=OK {d}"));
        self.dit(de::ETAT, &[&[e as u8]]);
    }
}

impl Transport for Noyau {
    fn envoie_commande(&mut self, octets: &[u8]) -> bool {
        self.dit(de::COMMANDE, &[octets]);
        !self.rompu
    }
    fn lit_evenement(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(e) = self.evenements.pop_front() { return Some(e); }
            if self.fini() || !self.acl.is_empty() || self.attend() == vers::TIC { return None; }
        }
    }
}

impl intel::TransportAmorce for Noyau {
    fn envoie_secure_send(&mut self, commande: &[u8]) -> bool {
        self.dit(de::ACL, &[commande]);
        !self.rompu
    }
}

impl lien::Liaison for Noyau {
    fn envoie_acl(&mut self, trame: &[u8]) -> bool {
        self.dit(de::ACL, &[trame]);
        !self.rompu
    }
    fn lit_acl(&mut self) -> Option<Vec<u8>> { self.acl.pop_front() }
}

/// Les memes numeros que `drivers::bluetooth::pilote::Etape`.
#[derive(Clone, Copy, Debug)]
enum Etape { Detecte = 1, VersionLue, FirmwareCharge, Operationnel, Amorce }

/// Lit la version et, si le controleur est en boot loader, lui envoie son firmware.
fn amorce_firmware(n: &mut Noyau, usb: u32) -> Result<(), String> {
    let usb = format!("usb={:04x}:{:04x}", usb >> 16, usb & 0xffff);
    let brut = match intel::sonde(n, 100).map_err(|e| format!("{usb} version Intel : {e}"))? {
        intel::Sonde::Intel(v) => v,
        intel::Sonde::Standard { fabricant, refus_intel } => {
            // Aucun firmware n'est charge ; l'amorce HCI qui suit dira si le
            // controleur est utilisable tel quel.
            let r = format!("{usb} fabricant={fabricant} sans chargement de firmware ({refus_intel})");
            n.journal(&format!("hci_standard {r}"));
            n.dit(de::ETAT, &[&[Etape::Detecte as u8], r.as_bytes()]);
            return Ok(());
        }
    };
    let v = intel::lit_version(&brut).ok_or_else(|| format!("version Intel illisible : {brut:02x?}"))?;
    n.etape(Etape::VersionLue, &format!("variante={:#x} materiel={} firmware={} mode={:?}", v.variante, v.revision_materiel, v.revision_firmware, v.mode));
    match v.mode {
        intel::Mode::Operationnel => Ok(()),
        intel::Mode::BootLoader => {
            let nom = v.fichier_sfi();
            let octets = n.lit_firmware(&nom).ok_or_else(|| format!("firmware absent : {nom}"))?;
            let sfi = intel::Sfi::analyse(octets).map_err(|e| format!("firmware invalide : {e:?}"))?;
            let morceaux = intel::charge(n, &sfi, 250).map_err(|e| format!("chargement {nom} : {e:?}"))?;
            n.etape(Etape::FirmwareCharge, &format!("{morceaux} morceaux envoyes, firmware demarre"));
            Ok(())
        }
        intel::Mode::Inconnu(o) => Err(format!("mode inconnu {o:#x}")),
    }
}

fn demarre(n: &mut Noyau, usb: u32) -> Result<[u8; 6], String> {
    n.etape(Etape::Detecte, "controleur HCI USB arme");
    // Un boot loader repond par l'interruption OU par le bulk IN : tant que le
    // mode n'est pas connu comme operationnel, les deux portent des evenements.
    n.amorce = true;
    let verdict = amorce_firmware(n, usb);
    n.amorce = false;
    n.morceaux = Default::default();
    verdict?;
    n.etape(Etape::Operationnel, "firmware operationnel");
    let i = hci::amorce(n, 300).map_err(|e| format!("amorce HCI : {e:?}"))?;
    n.etape(Etape::Amorce, &format!("hci={} fabricant={}", i.version_hci, i.fabricant));
    Ok(i.adresse)
}

/// Un nom venu des ondes, sans rien qui puisse passer pour une autre ligne.
fn lisible(octets: &[u8]) -> String {
    std::str::from_utf8(octets).unwrap_or("?").chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

fn ligne(a: &[u8; 6], rssi: i8, genre: u8, nom: Option<&[u8]>) -> String {
    format!("{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} rssi={rssi} type={genre} {}\n", a[0], a[1], a[2], a[3], a[4], a[5], nom.map(lisible).unwrap_or_default())
}

fn prepare(n: &mut Noyau) -> bool { enceinte::preparation().iter().all(|(op, p)| execute(n, *op, p, 100).is_ok()) }

/// Les enceintes et casques en mode appairage, a portee.
fn enceintes(n: &mut Noyau) -> Vec<enceinte::Trouvee> {
    let mut r = enceinte::Recherche::default();
    if !prepare(n) || !n.envoie_commande(&enceinte::Recherche::lance(ECOUTE)) { return r.vues; }
    let mut tics = 0;
    while tics < RECHERCHE_TICS && !n.fini() {
        let Some(e) = n.lit_evenement() else { tics += 1; continue };
        match r.evenement(&e) {
            Ok(None) => {}
            Ok(Some(suite)) => if !n.envoie_commande(&suite) { return r.vues; },
            Err(()) => return r.vues,
        }
    }
    n.envoie_commande(&enceinte::Recherche::arrete());
    r.vues
}

fn cherche(n: &mut Noyau) -> Result<String, String> {
    let debut = std::time::Instant::now();
    let vus = hci::scanne(n, 400, || debut.elapsed() < ECOUTE_LE).map_err(|e| format!("scan : {e:?}"))?;
    let audio = enceintes(n);
    let mut s = format!("{} peripherique(s)\n", vus.len() + audio.len());
    // Un message porte 4 Ko : les plus proches d'abord, trente-deux de chaque.
    let mut vus: Vec<_> = vus.iter().collect();
    vus.sort_by_key(|p| std::cmp::Reverse(p.rssi));
    for p in audio.iter().take(16) { s += &ligne(&p.adresse, p.rssi, 2, p.nom.as_deref()); }
    for p in vus.iter().take(32) { s += &ligne(&p.adresse, p.rssi, p.type_adresse, p.nom.as_deref()); }
    Ok(s)
}

fn envoie(n: &mut Noyau, e: &mut Enceinte) {
    while let Some(envoi) = e.envoi() {
        match envoi { Envoi::Commande(m) => n.dit(de::COMMANDE, &[&m]), Envoi::Acl(a) => n.dit(de::ACL, &[&a]) }
    }
}

/// Connecte l'enceinte et lui envoie le son jusqu'a `ARRETE`.
fn joue(n: &mut Noyau, adresse: [u8; 6], secret: &[u8]) -> Result<String, String> {
    if !prepare(n) { return Err("Bluetooth ne r\u{e9}pond pas".into()); }
    let tailles = execute(n, enceinte::OP_TAILLES, &[], 100).unwrap_or_default();
    let cle = enceinte::relit(secret).filter(|(a, _)| *a == adresse).map(|(_, c)| c);
    let mut e = Enceinte::appelle(adresse, cle, &tailles);
    let mut flux: Option<sbc::Codeur> = None;
    let (mut trames, mut paquets, mut sautes, mut vu) = (Vec::new(), 0u64, 0u64, e.etat);
    n.liaison = true;
    envoie(n, &mut e);
    while !n.fini() && !n.sans_son {
        n.attend();
        while let Some(v) = n.evenements.pop_front() { e.evenement(&v); }
        while let Some(a) = n.acl.pop_front() { e.acl(&a); }
        if e.etat != vu {
            vu = e.etat;
            n.journal(&format!("enceinte etat={vu:?}"));
        }
        if let Etat::Echec(_) = e.etat { break; }
        if let Some(c) = e.cle_neuve.take() { n.dit(de::SECRET, &[enceinte::retient(&adresse, &c).as_bytes()]); }
        if e.etat == Etat::Joue {
            let par_paquet = e.par_paquet();
            let codeur = flux.get_or_insert_with(|| {
                n.dit(de::ACTIF, &[&[1]]);
                n.dit(de::SON, &[&[par_paquet as u8]]);
                n.journal(&format!("enceinte joue bitpool={} trames_par_paquet={par_paquet}", e.bitpool()));
                sbc::Codeur::new(e.bitpool())
            });
            while let Some(pcm) = n.pcm.pop_front() {
                let pcm: Vec<i16> = pcm.chunks_exact(2).map(|o| i16::from_le_bytes([o[0], o[1]])).collect();
                trames.clear();
                for p in pcm.chunks_exact(2 * sbc::TRAMES) { codeur.code(p, &mut trames); }
                if e.engorgee() { sautes += 1; } else { e.joue(&trames, pcm.len() / (2 * sbc::TRAMES)); paquets += 1; }
            }
        }
        envoie(n, &mut e);
    }
    n.journal(&format!("enceinte fin etat={:?} paquets={paquets} sautes={sautes} radio={}", e.etat, !n.rompu as u8));
    let echec = match e.etat {
        Etat::Echec(m) => Some(m),
        _ if n.sans_son => Some("Aucune carte son"),
        _ if n.rompu => Some("Bluetooth ne r\u{e9}pond plus"),
        _ => None,
    };
    if !n.rompu {
        e.raccroche();
        envoie(n, &mut e);
    }
    echec.map_or(Ok(String::new()), |m| Err(m.into()))
}

/// Connecte un clavier ou une souris, l'appaire, puis rend ses rapports au noyau.
fn clavier(n: &mut Noyau, genre: u8, mut pair: [u8; 6], mut locale: [u8; 6], alea: [u8; 16]) -> Result<String, String> {
    // HCI ecrit les adresses poids faible d'abord ; ici, elles se lisent.
    pair.reverse();
    locale.reverse();
    let mut l = match lien::connecte(n, pair, genre, locale, alea, 600) {
        Ok(l) => l,
        Err(m) => {
            n.envoie_commande(&hci::commande(OP_ANNULE_CONNEXION, &[]));
            return Err(m.into());
        }
    };
    // Les donnees d'une liaison d'avant ne comptent pas.
    n.liaison = true;
    if !l.appaire(n) { return Err("envoi de la demande d'appairage".into()); }
    let (mut actif, mut rapports) = (false, Vec::new());
    while !n.fini() {
        let suit = l.pompe(n, &mut |r| rapports.push((r.genre as u8, r.octets.clone())));
        for (g, o) in rapports.drain(..) { n.dit(de::RAPPORT, &[&[g], &o]); }
        if !suit { break; }
        if (l.etat == lien::Etat::Actif) != actif {
            actif = !actif;
            n.dit(de::ACTIF, &[&[actif as u8]]);
        }
    }
    if l.etat != lien::Etat::Echec("deconnecte") {
        let h = l.handle.to_le_bytes();
        n.envoie_commande(&hci::commande(OP_RACCROCHE, &[h[0], h[1], 0x13]));
    }
    match l.etat { lien::Etat::Echec(m) => Err(m.into()), e => Ok(format!("etat={e:?}")) }
}

fn main() {
    std::panic::set_hook(Box::new(|p| {
        let ou = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let _ = std::io::stdout().lock().write_all(&message(de::JOURNAL, &[format!("PANIQUE {ou}").as_bytes()]));
    }));
    let mut n = Noyau::default();
    let mut adresse = None;
    loop {
        let Some((ordre, c)) = n.ordres.pop_front() else { n.attend(); continue };
        n.a_neuf();
        let issue = match (ordre, c.as_slice()) {
            (vers::DEMARRE, &[a, b, d, e]) => {
                adresse = None;
                demarre(&mut n, u32::from_le_bytes([a, b, d, e])).map(|a| { adresse = Some(a); String::new() })
            }
            (vers::ETEINT, _) => {
                adresse = None;
                execute(&mut n, hci::OP_RESET, &[], 300).map(|_| String::new()).map_err(|e| format!("{e:?}"))
            }
            (_, _) if adresse.is_none() => Err("Bluetooth \u{e9}teint".into()),
            (vers::CHERCHE, _) => cherche(&mut n),
            (vers::CONNECTE, c) if c.len() >= 23 => {
                let pair: [u8; 6] = c[1..7].try_into().unwrap_or_default();
                let alea: [u8; 16] = c[7..23].try_into().unwrap_or_default();
                if c[0] == 2 { joue(&mut n, pair, &c[23..]) } else { clavier(&mut n, c[0], pair, adresse.unwrap_or_default(), alea) }
            }
            _ => Err("ordre inconnu".into()),
        };
        let (reussi, texte) = match &issue { Ok(t) => (1, t), Err(t) => (0, t) };
        n.dit(de::RESULTAT, &[&[reussi], texte.as_bytes()]);
    }
}
