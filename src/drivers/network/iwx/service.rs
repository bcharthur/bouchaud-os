// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_WIFID_V1 -- `wifid`, vu du noyau. Il lit ce qui vient des ondes et dit
//! quoi repondre ; le noyau tient la carte. Une commande ne part que si elle est de la
//! liste, et a son tour : aucune ne donne d'adresse a la carte, sauf celle que le noyau
//! ecrit lui-meme (`Anneaux::cree_file_tx`).

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use super::anneaux::Anneaux;
use super::cmd::Commande;
use super::pilote::Mmio;
use super::protocole::{de, vers, Reseau, TRAME_MAX};
use crate::kernel::service_confine::{texte, Service, CHARGE_MAX};

pub const TOMBE: &str = "Le Wi-Fi s'est arr\u{ea}t\u{e9} ; il repart";
pub const PROGRAMME: &str = "/bin/wifid";

/// (groupe, code) : initialisation et configuration, balayage, connexion. Le banc
/// `tools/wifi/banc_wifid.py` tient `wifid` a cette liste.
const COMMANDES: [(u8, u8); 20] = [
    (0x2, 0x03), (0xc, 0x00), (0xc, 0x02), (0x0, 0x98), (0x0, 0x9b), (0x2, 0x01), (0x5, 0x00), (0x0, 0x77), (0x0, 0xc8), (0x0, 0xd2),
    (0x1, 0x0c), (0x1, 0x0d),
    (0x1, 0x08), (0x1, 0x28), (0x1, 0x2b), (0x1, 0x18), (0x1, 0x19), (0x1, 0x17), (0x3, 0x05), (0x5, 0x08),
];
const RESEAUX_MAX: usize = 128;
const TRAMES_MAX: usize = 256;

pub struct Poste {
    pub service: Service,
    pub carte: Anneaux<Mmio>,
    pub trames: VecDeque<Vec<u8>>,
    pub reseaux: Vec<Reseau>,
    pub resultat: Option<(bool, Vec<u8>)>,
    pub adresse: Option<[u8; 6]>,
    pub reliee: bool,
    pub alive: bool,
    /// Le service est tombe, ou a demande ce qu'il n'a pas a demander.
    pub perdu: bool,
    panne_dite: bool,
}

impl Poste {
    pub fn new(service: Service, carte: Anneaux<Mmio>) -> Self {
        Poste {
            service, carte, trames: VecDeque::new(), reseaux: Vec::new(), resultat: None, adresse: None,
            reliee: false, alive: false, perdu: false, panne_dite: false,
        }
    }

    /// Porte au service ce que la carte a dit, et fait ce qu'il demande.
    pub fn tour(&mut self) {
        if self.perdu { return; }
        // Avant de lire : ce qu'il a dit juste avant de finir compte.
        let vivant = self.service.vivant();
        // Ce qui n'a pas sa place dans le tube attend dans l'anneau de la carte.
        if self.carte.recus.is_empty() { self.carte.pompe(); }
        while let Some(p) = self.carte.recus.front() {
            let tete = p.tete();
            if p.charge.len() + tete.len() <= CHARGE_MAX && !self.service.dit(vers::RECU, &[&tete, &p.charge]) { break; }
            self.carte.recus.pop_front();
        }
        if let Some(e) = self.carte.erreur.as_ref().filter(|_| !self.panne_dite) {
            self.panne_dite = self.service.dit(vers::PANNE, &[e.as_bytes()]);
        }
        self.service.ecoute();
        loop {
            match self.service.prend() {
                Ok(Some((genre, m))) => if !self.fait(genre, &m) {
                    crate::serial_println!("BOUCHAUD_WIFID_REFUS genre={} octets={} debut={:02x?}", genre, m.len(), &m[..m.len().min(3)]);
                    return self.perd();
                },
                Ok(None) => break,
                Err(()) => return self.perd(),
            }
        }
        if !vivant { self.perd(); }
    }

    fn perd(&mut self) { (self.perdu, self.reliee) = (true, false); }

    /// `false` : il n'a pas a le demander.
    fn fait(&mut self, genre: u8, m: &[u8]) -> bool {
        match (genre, m) {
            (de::COMMANDE, &[idx, groupe, opcode, version, ref charge @ ..]) => {
                COMMANDES.contains(&(groupe, opcode)) && idx as usize == self.carte.cmd.courant()
                    && self.carte.envoie(&Commande { groupe, opcode, version, charge }) == Some(idx)
            }
            (de::FILE_TX, &[idx]) => idx as usize == self.carte.cmd.courant() && self.carte.cree_file_tx() == Some(idx),
            (de::EMET, &[idx, entete, a, b, c, d, e, f, g, h, ref trame @ ..]) => {
                self.carte.tx.as_ref().is_some_and(|t| t.cur == idx as usize)
                    && self.carte.emet(trame, entete as usize, u32::from_le_bytes([a, b, c, d]), u32::from_le_bytes([e, f, g, h])).is_some()
            }
            // Une fois : le verrou de la carte peut dormir, le trafic non.
            (de::LIT_MAC, []) if self.adresse.is_none() => {
                let mut o = [0u8; 16];
                for (b, r) in o.chunks_exact_mut(4).zip(self.carte.registres_mac()) { b.copy_from_slice(&r.to_le_bytes()); }
                self.service.dit(vers::MAC, &[&o])
            }
            (de::JOURNAL, m) => {
                crate::serial_println!("BOUCHAUD_WIFID {}", texte(&m[..m.len().min(300)]).replace('\n', " "));
                true
            }
            (de::TABLE, &[a, b, c, d]) => { self.carte.tables_erreurs.1 = u32::from_le_bytes([a, b, c, d]); true }
            (de::RESEAU, m) => {
                let Some(r) = Reseau::lit(m) else { return false };
                if self.reseaux.len() < RESEAUX_MAX { self.reseaux.push(r); }
                true
            }
            (de::ADRESSE, m) if m.len() == 6 && m[0] & 1 == 0 => { self.adresse = m.try_into().ok(); true }
            (de::LIAISON, &[r]) if self.adresse.is_some() => { self.reliee = r == 1; true }
            (de::ETH, m) if (14..=TRAME_MAX).contains(&m.len()) => {
                if self.reliee && self.trames.len() < TRAMES_MAX { self.trames.push_back(m.to_vec()); }
                true
            }
            (de::ALIVE, []) => { self.alive = true; true }
            (de::RESULTAT, &[reussi, ref reste @ ..]) => { self.resultat = Some((reussi == 1, reste.to_vec())); true }
            _ => false,
        }
    }
}

/// Pourquoi un ordre n'a pas abouti.
pub fn raison(m: &[u8]) -> String { texte(&m[..m.len().min(600)]) }
