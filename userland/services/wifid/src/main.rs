// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_WIFID_V1 -- le Wi-Fi, hors du noyau.
//!
//! Les balises de tout le voisinage, la poignee de main WPA2, les cles de la liaison et
//! le dialogue avec le firmware de la carte se tiennent ici, dans un programme sans
//! fichier, sans reseau et sans droit de lancer quoi que ce soit : il n'a que deux tubes
//! vers le noyau (`protocole`), qui garde la carte et sa memoire. S'il tombe, le noyau
//! le relance.

// Les constantes et les fabriques de trames que seuls les bancs emploient.
#![allow(dead_code)]

extern crate alloc;

mod assoc;
mod connexion;
mod eapol;
#[path = "../../commun/messages.rs"]
mod messages;
mod moteur;
mod nvm;
mod proto;
mod protocole;
#[path = "../../../../src/drivers/network/iwx/regs.rs"]
mod regs;
mod scan;
mod trame;
mod wpa;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use messages::{message, Lecteur};
use moteur::{Carte, Moteur};
use proto::{CommandeOwned, Phase};
use protocole::{de, vers, Demarrage, Recu, Securite};

/// Une file de donnees de 256 emplacements ; au-dela de 224 on refuse, sous 192 on reprend.
const EMPLACEMENTS: usize = 256;
const MARQUE_HAUTE: usize = 224;
const MARQUE_BASSE: usize = 192;

/// La carte, au bout du tube. Les emplacements se comptent des deux cotes : le noyau
/// refuse une commande qui n'est pas a son tour.
#[derive(Default)]
struct Tube {
    sortie: Vec<u8>,
    commande: u8,
    emission: usize,
    libre: usize,
    en_vol: usize,
    pleine: bool,
}

impl Tube {
    fn dit(&mut self, genre: u8, morceaux: &[&[u8]]) { self.sortie.extend_from_slice(&message(genre, morceaux)); }

    fn vide(&mut self) {
        if self.sortie.is_empty() { return; }
        let mut s = std::io::stdout().lock();
        // Sans noyau au bout, il n'y a plus rien a faire.
        if s.write_all(&self.sortie).and_then(|_| s.flush()).is_err() { std::process::exit(0); }
        self.sortie.clear();
    }

    /// La carte a fini d'emettre jusqu'a `idx` compris.
    fn libere(&mut self, idx: u8) {
        while self.libre != (idx as usize + 1) % EMPLACEMENTS && self.en_vol > 0 {
            self.libre = (self.libre + 1) % EMPLACEMENTS;
            self.en_vol -= 1;
        }
        if self.en_vol < MARQUE_BASSE { self.pleine = false; }
    }

    fn emplacement(&mut self) -> u8 {
        let i = self.commande;
        self.commande = i.wrapping_add(1);
        i
    }
}

impl Carte for Tube {
    fn commande(&mut self, c: &CommandeOwned) -> Option<u8> {
        let i = self.emplacement();
        self.dit(de::COMMANDE, &[&[i, c.groupe, c.opcode, c.version], &c.charge]);
        Some(i)
    }
    fn cree_file_tx(&mut self) -> Option<u8> {
        let i = self.emplacement();
        self.dit(de::FILE_TX, &[&[i]]);
        Some(i)
    }
    fn emet(&mut self, trame: &[u8], entete: usize, flags: u32, rate: u32) -> Option<usize> {
        if self.en_vol >= EMPLACEMENTS - 1 { return None; }
        let i = self.emission;
        self.dit(de::EMET, &[&[i as u8, entete as u8], &flags.to_le_bytes(), &rate.to_le_bytes(), trame]);
        self.emission = (i + 1) % EMPLACEMENTS;
        self.en_vol += 1;
        self.pleine |= self.en_vol > MARQUE_HAUTE;
        Some(i)
    }
    fn file_pleine(&self) -> bool { self.pleine }
    fn lit_mac(&mut self) { self.dit(de::LIT_MAC, &[]); }
    fn table_erreurs(&mut self, lmac: u32) { self.dit(de::TABLE, &[&lmac.to_le_bytes()]); }
}

struct Radio {
    m: Moteur<Tube>,
    lecteur: Lecteur,
    ordres: VecDeque<(u8, Vec<u8>)>,
    reliee: bool,
}

type Issue = Result<Vec<u8>, String>;

impl Radio {
    /// Traite UN message, ou attend le suivant.
    fn tour(&mut self) {
        let (genre, c) = loop {
            match self.lecteur.prend() {
                Ok(Some(m)) => break m,
                Err(()) => std::process::exit(2),
                Ok(None) => {}
            }
            self.m.carte.vide();
            let mut t = [0u8; 65536];
            match std::io::stdin().lock().read(&mut t) {
                Ok(0) | Err(_) => std::process::exit(0),
                Ok(n) => self.lecteur.recoit(&t[..n]),
            }
        };
        match genre {
            vers::RECU => if let Some(p) = Recu::lit(&c) {
                if p.est_reponse && p.qid != 0 && (p.code & 0xff) as u8 == assoc::TX_CMD { self.m.carte.libere(p.idx); }
                self.m.recoit(p);
            },
            vers::ETH => { let _ = self.m.envoie_eth(&c); }
            vers::MAC if c.len() == 16 => {
                let mot = |i: usize| u32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
                self.m.adresse_lue([mot(0), mot(4), mot(8), mot(12)]);
            }
            vers::PANNE => self.m.erreur = Some(String::from_utf8_lossy(&c).into_owned()),
            vers::TIC => {}
            _ => self.ordres.push_back((genre, c)),
        }
        for t in std::mem::take(&mut self.m.rx_eth) { self.m.carte.dit(de::ETH, &[&t[..t.len().min(protocole::TRAME_MAX)]]); }
        for t in std::mem::take(&mut self.m.journal) { self.m.carte.dit(de::JOURNAL, &[t.as_bytes()]); }
        let reliee = self.m.connecte && self.m.erreur.is_none();
        if reliee != self.reliee {
            self.reliee = reliee;
            self.m.carte.dit(de::LIAISON, &[&[reliee as u8]]);
        }
    }

    /// Sert la carte jusqu'a `fin`. `false` : delai passe, ou carte en panne.
    fn jusqu_a(&mut self, fin: impl Fn(&Moteur<Tube>) -> bool, ms: u64) -> bool {
        let limite = Instant::now() + Duration::from_millis(ms);
        loop {
            if self.m.erreur.is_some() { return false; }
            if fin(&self.m) { return true; }
            if Instant::now() >= limite { return false; }
            self.tour();
        }
    }

    fn panne(&self, sinon: &str) -> String {
        self.m.erreur.clone().unwrap_or_else(|| format!("{sinon} (d\u{e9}lai), attente : {}", self.m.attente()))
    }

    fn demarre(&mut self, d: Demarrage) -> Issue {
        (self.m.dqa, self.m.version_scan_cfg, self.m.version_scan_req, self.m.version_tx, self.m.soc) = (d.dqa, d.scan_cfg, d.scan_req, d.tx, d.soc);
        self.m.seq.demarre();
        if !self.jusqu_a(|m| matches!(m.seq.phase, Phase::InitEnvoyee | Phase::ConfigEnvoyee | Phase::Pret), 2_000) {
            return Err(self.panne("ALIVE non recu"));
        }
        self.m.carte.dit(de::ALIVE, &[]);
        if !self.jusqu_a(|m| m.seq.phase == Phase::Pret && m.config_complete, 4_000) {
            return Err(self.panne("configuration non acceptee"));
        }
        self.m.demande_nvm();
        if !self.jusqu_a(|m| m.mac.is_some(), 1_000) { return Err(self.panne("NVM_GET_INFO sans reponse")); }
        let mac = self.m.mac.unwrap_or_default();
        self.m.carte.dit(de::ADRESSE, &[&mac]);
        Ok(Vec::new())
    }

    /// Balayage passif, ou sonde dirigee si `ssid` n'est pas vide. Un meme point d'acces
    /// n'apparait qu'une fois.
    fn balaie(&mut self, ssid: &[u8]) -> Result<Vec<protocole::Reseau>, String> {
        self.m.lance_scan(ssid)?;
        if !self.jusqu_a(|m| !m.scan_en_cours, 25_000) {
            return Err(self.panne(&format!("balayage sans fin ({} trames recues)", self.m.balises.len())));
        }
        let mut liste = Vec::new();
        for (t, rssi, canal) in &self.m.balises {
            if let Some(r) = trame::decode_balise(t, *rssi) { trame::fusionne(&mut liste, trame::sur_canal(r, *canal)); }
        }
        liste.retain(|r| r.ssid.len() <= 32);
        if let Some(f) = self.m.scan_fini.filter(|f| f.statut != 0) {
            self.m.journal.push(format!("scan statut={} reseaux={}", f.statut, liste.len()));
        }
        Ok(liste)
    }

    fn connecte(&mut self, snonce: [u8; 32], pmk: Option<[u8; 32]>, ssid: &[u8]) -> Issue {
        let reseaux = self.balaie(ssid)?;
        let r = reseaux.iter().filter(|r| r.ssid == ssid).max_by_key(|r| r.rssi).ok_or("reseau introuvable au balayage")?;
        match (r.securite, pmk) {
            (Securite::Ouvert, None) | (Securite::Wpa2, Some(_)) => {}
            // Un point d'acces ouvert qui prend le nom d'un reseau protege.
            (Securite::Ouvert, Some(_)) => return Err("ce r\u{e9}seau devait \u{ea}tre prot\u{e9}g\u{e9} et ne l'est pas".into()),
            (s, _) => return Err(format!("securite {s:?} non geree ou mot de passe manquant")),
        }
        let rsn_ap = self.m.balises.iter().find_map(|(t, _, _)| trame::ie_rsn(t, &r.bssid)).unwrap_or_default();
        let mac = self.m.mac.ok_or("adresse MAC inconnue")?;
        self.m.connecte_ap(connexion::Params {
            mac, bssid: r.bssid, ssid: ssid.to_vec(), canal: r.canal, bande_24: r.canal <= 14, rx_valides: self.m.antennes_tx,
            intervalle_balise: 100, pmk, rsn_ap, snonce, reprise: false,
        })?;
        let fini = self.jusqu_a(|m| m.connecte || m.erreur_conn.is_some(), 15_000);
        if let Some(e) = self.m.erreur_conn { return Err(e.into()); }
        if !fini || !self.m.connecte { return Err(self.panne("connexion sans issue")); }
        let b = r.bssid;
        Ok(format!("connecte a {} ({:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, canal {}, {} dBm)",
            core::str::from_utf8(ssid).unwrap_or("?"), b[0], b[1], b[2], b[3], b[4], b[5], r.canal, r.rssi).into_bytes())
    }

    fn execute(&mut self, ordre: u8, c: &[u8]) -> Issue {
        match (ordre, c) {
            (vers::DEMARRE, c) if self.m.seq.phase == Phase::Arret => self.demarre(Demarrage::lit(c).ok_or("demarrage illisible")?),
            (vers::BALAIE, ssid) => {
                for r in self.balaie(ssid)? { self.m.carte.dit(de::RESEAU, &[&r.octets()]); }
                Ok(Vec::new())
            }
            (vers::CONNECTE, c) if (66..=97).contains(&c.len()) => {
                let morceau = |i: usize| c[i..i + 32].try_into().unwrap_or([0u8; 32]);
                self.connecte(morceau(0), (c[32] == 1).then(|| morceau(33)), &c[65..])
            }
            (vers::DERIVE, &[n, ref reste @ ..]) if n as usize <= reste.len() => {
                let (ssid, secret) = reste.split_at(n as usize);
                Ok(wpa::pmk(secret, ssid).to_vec())
            }
            (vers::PERDS, _) => if self.m.simule_perte() { Ok(Vec::new()) } else { Err("wifi non connecte".into()) },
            _ => Err("ordre inconnu".into()),
        }
    }
}

fn main() {
    std::panic::set_hook(Box::new(|p| {
        let ou = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let _ = std::io::stdout().lock().write_all(&message(de::JOURNAL, &[format!("PANIQUE {ou}").as_bytes()]));
    }));
    let mut r = Radio { m: Moteur::new(Tube::default(), false, true), lecteur: Lecteur::neuf(), ordres: VecDeque::new(), reliee: false };
    loop {
        let Some((ordre, c)) = r.ordres.pop_front() else { r.tour(); continue };
        let (reussi, texte) = match r.execute(ordre, &c) { Ok(t) => (1, t), Err(t) => (0, t.into_bytes()) };
        r.m.carte.dit(de::RESULTAT, &[&[reussi], &texte]);
    }
}
