// SPDX-License-Identifier: MIT OR Apache-2.0
//! Liaison LE avec un peripherique HID (BOUCHAUD_BT_LIEN_V1) : connexion, appairage
//! SMP (legacy Just Works), chiffrement, decouverte HOGP, puis notifications.
//! Generique sur `Liaison` : un controleur simule sur l'hote, l'USB sur la machine.
//!
//! NIVEAU : HOST contre un controleur et un peripherique SIMULES. Jamais execute
//! avec un vrai peripherique.

extern crate alloc;
use alloc::vec::Vec;

use super::att::{Hogp, Rapport};
use super::hci::{self, Transport};
use super::l2cap::{self, Reassemblage};
use super::smp::{self, Smp};

pub const OP_LE_CREER_CONNEXION: u16 = 0x200D;
pub const OP_LE_DEMARRE_CHIFFREMENT: u16 = 0x2019;
const EVT_DECONNEXION: u8 = 0x05;
const EVT_CHANGEMENT_CHIFFREMENT: u8 = 0x08;
const SOUS_CONNEXION: u8 = 0x01;
const SOUS_CONNEXION_AMELIOREE: u8 = 0x0A;

/// Un transport HCI qui sait aussi l'ACL.
pub trait Liaison: Transport {
    fn envoie_acl(&mut self, trame: &[u8]) -> bool;
    fn lit_acl(&mut self) -> Option<Vec<u8>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etat { Connecte, Appairage, Chiffre, Actif, Echec(&'static str) }

pub struct Lien {
    pub handle: u16,
    pub etat: Etat,
    reass: Reassemblage,
    smp: Smp,
    hogp: Hogp,
}

fn envoie_sdu<L: Liaison>(l: &mut L, handle: u16, cid: u16, charge: &[u8]) -> bool {
    l2cap::encode(handle, cid, charge, 27).iter().all(|t| l.envoie_acl(t))
}

/// Etablit la connexion LE (central). `locale` : adresse publique du controleur.
pub fn connecte<L: Liaison>(l: &mut L, pair: [u8; 6], type_pair: u8, locale: [u8; 6], alea: [u8; 16], tentatives: u32) -> Result<Lien, &'static str> {
    let mut p = Vec::with_capacity(25);
    p.extend_from_slice(&0x0060u16.to_le_bytes()); // intervalle de scan
    p.extend_from_slice(&0x0030u16.to_le_bytes()); // fenetre
    p.push(0); // pas de liste d'acceptation
    p.push(type_pair);
    p.extend_from_slice(&pair);
    p.push(0); // adresse propre publique
    p.extend_from_slice(&0x0018u16.to_le_bytes()); // intervalle 30 ms
    p.extend_from_slice(&0x0028u16.to_le_bytes());
    p.extend_from_slice(&0u16.to_le_bytes()); // latence
    p.extend_from_slice(&0x00C8u16.to_le_bytes()); // supervision 2 s
    p.extend_from_slice(&0u16.to_le_bytes());
    p.extend_from_slice(&0u16.to_le_bytes());
    if !l.envoie_commande(&hci::commande(OP_LE_CREER_CONNEXION, &p)) { return Err("envoi de la connexion"); }
    for _ in 0..tentatives {
        let Some(brut) = l.lit_evenement() else { continue };
        if brut.len() < 3 { continue; }
        match brut[0] {
            hci::EVT_COMMAND_STATUS if brut.len() >= 6 && brut[2] != 0 => return Err("connexion refusee par le controleur"),
            hci::EVT_LE_META if matches!(brut[2], SOUS_CONNEXION | SOUS_CONNEXION_AMELIOREE) && brut.len() >= 6 => {
                if brut[3] != 0 { return Err("connexion echouee"); }
                let handle = u16::from_le_bytes([brut[4], brut[5]]) & 0x0fff;
                return Ok(Lien {
                    handle, etat: Etat::Connecte, reass: Reassemblage::new(),
                    smp: Smp::new(locale, 0, pair, type_pair, alea), hogp: Hogp::new(),
                });
            }
            _ => {}
        }
    }
    Err("pas de connexion (delai)")
}

impl Lien {
    /// Lance l'appairage.
    pub fn appaire<L: Liaison>(&mut self, l: &mut L) -> bool {
        let pdu = self.smp.demarre();
        self.etat = Etat::Appairage;
        envoie_sdu(l, self.handle, l2cap::CID_SMP, &pdu)
    }

    fn echec(&mut self, m: &'static str) { self.etat = Etat::Echec(m); }

    /// Un tour : lit un evenement HCI et une trame ACL, fait avancer l'etat, injecte les rapports.
    /// Rend `false` quand la liaison est perdue ou en echec.
    pub fn pompe<L: Liaison>(&mut self, l: &mut L, injecte: &mut dyn FnMut(&Rapport)) -> bool {
        if let Some(e) = l.lit_evenement() {
            if e.len() >= 4 && e[0] == EVT_DECONNEXION { self.echec("deconnecte"); return false; }
            if e.len() >= 6 && e[0] == EVT_CHANGEMENT_CHIFFREMENT && self.etat == Etat::Appairage {
                if e[2] == 0 && e[5] == 1 { self.etat = Etat::Chiffre; } else { self.echec("chiffrement refuse"); }
            }
        }
        if let Some(acl) = l.lit_acl() {
            if let Some(sdu) = self.reass.recoit(&acl) {
                match sdu.cid {
                    l2cap::CID_SMP => {
                        let s = self.smp.recoit(&sdu.charge);
                        for p in &s.envoyer { envoie_sdu(l, self.handle, l2cap::CID_SMP, p); }
                        if let smp::Etape::Echec(_) = self.smp.etape { self.echec("appairage refuse"); return false; }
                        if let Some(stk) = s.stk {
                            let mut p = Vec::with_capacity(28);
                            p.extend_from_slice(&self.handle.to_le_bytes());
                            p.extend_from_slice(&[0u8; 8]); // Rand
                            p.extend_from_slice(&[0u8; 2]); // EDIV
                            p.extend_from_slice(&stk);
                            l.envoie_commande(&hci::commande(OP_LE_DEMARRE_CHIFFREMENT, &p));
                        }
                    }
                    l2cap::CID_ATT => {
                        for r in self.hogp.recoit(&sdu.charge) { injecte(&r); }
                    }
                    _ => {}
                }
            }
        }
        if matches!(self.etat, Etat::Chiffre | Etat::Actif) {
            if self.hogp.echec() { self.echec("decouverte HOGP echouee"); return false; }
            if let Some(r) = self.hogp.prochaine_requete() { envoie_sdu(l, self.handle, l2cap::CID_ATT, &r); }
            for c in core::mem::take(&mut self.hogp.commandes_sans_reponse) { envoie_sdu(l, self.handle, l2cap::CID_ATT, &c); }
            if self.hogp.actif() { self.etat = Etat::Actif; }
        }
        !matches!(self.etat, Etat::Echec(_))
    }
}
