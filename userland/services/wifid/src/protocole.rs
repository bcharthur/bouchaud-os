// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_WIFID_V1 -- ce que le noyau et `wifid` se disent. PUR, le meme fichier des
//! deux cotes ; les messages : `commun/messages.rs`.
//!
//! Le noyau garde le bus, la memoire de la carte et ses anneaux ; il ecrit seul la
//! commande qui donne des adresses a la carte. Le service lit tout ce qui vient des
//! ondes et tient les cles de la liaison.

extern crate alloc;
use alloc::vec::Vec;

/// Du noyau vers le service.
pub mod vers {
    /// `Demarrage` : ce que le fichier du firmware et la puce imposent.
    pub const DEMARRE: u8 = 1;
    /// Nom recherche, vide pour tous.
    pub const BALAIE: u8 = 2;
    /// 32 octets de hasard, un octet « protege », la cle (32), le nom.
    pub const CONNECTE: u8 = 3;
    /// Longueur du nom, nom, mot de passe : la cle, en `RESULTAT`.
    pub const DERIVE: u8 = 4;
    /// Se croire deconnecte (qualification de la reprise).
    pub const PERDS: u8 = 5;
    /// Un paquet du firmware (`Recu`).
    pub const RECU: u8 = 6;
    /// Une trame Ethernet a emettre.
    pub const ETH: u8 = 7;
    pub const TIC: u8 = 8;
    /// Les quatre registres d'adresse.
    pub const MAC: u8 = 9;
    /// La carte s'est arretee : pourquoi.
    pub const PANNE: u8 = 10;
}

/// Du service vers le noyau.
pub mod de {
    /// Emplacement attendu, groupe, code, version, charge.
    pub const COMMANDE: u8 = 1;
    /// Emplacement attendu.
    pub const FILE_TX: u8 = 2;
    /// Emplacement attendu, longueur de l'en-tete, drapeaux, debit, trame 802.11.
    pub const EMET: u8 = 3;
    pub const LIT_MAC: u8 = 4;
    pub const JOURNAL: u8 = 5;
    /// Adresse, dans la carte, de la table d'erreurs de son firmware.
    pub const TABLE: u8 = 6;
    pub const RESEAU: u8 = 7;
    /// L'adresse de la carte, une fois connue.
    pub const ADRESSE: u8 = 8;
    /// Un octet : reliee.
    pub const LIAISON: u8 = 9;
    /// Une trame Ethernet recue.
    pub const ETH: u8 = 10;
    /// Le firmware a repondu.
    pub const ALIVE: u8 = 11;
    /// Un octet : reussi ; puis ce qu'il faut en dire. Finit l'ordre.
    pub const RESULTAT: u8 = 12;
}

/// Rythme des `TIC`, pendant un ordre.
pub const TIC_MS: u64 = 20;
/// Une trame Ethernet, au plus.
pub const TRAME_MAX: usize = 2048;

/// Une reponse ou notification du firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recu {
    /// Groupe (poids fort) et code.
    pub code: u16,
    pub idx: u8,
    pub qid: u8,
    pub est_reponse: bool,
    pub charge: Vec<u8>,
}

impl Recu {
    pub fn tete(&self) -> [u8; 5] {
        let [a, b] = self.code.to_le_bytes();
        [a, b, self.idx, self.qid, self.est_reponse as u8]
    }
    pub fn lit(m: &[u8]) -> Option<Self> {
        let &[a, b, idx, qid, reponse, ref charge @ ..] = m else { return None };
        Some(Recu { code: u16::from_le_bytes([a, b]), idx, qid, est_reponse: reponse == 1, charge: charge.to_vec() })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Demarrage {
    /// Capacite DQA_SUPPORT du firmware : sans elle, `DQA_ENABLE` le fait planter.
    pub dqa: bool,
    /// Versions de commande lues dans le firmware.
    pub scan_cfg: u8,
    pub scan_req: u8,
    pub tx: u8,
    /// Drapeaux et latence du quartz (`carte::soc`).
    pub soc: (u32, u32),
}

impl Demarrage {
    pub fn octets(&self) -> [u8; 12] {
        let (f, l) = (self.soc.0.to_le_bytes(), self.soc.1.to_le_bytes());
        [self.dqa as u8, self.scan_cfg, self.scan_req, self.tx, f[0], f[1], f[2], f[3], l[0], l[1], l[2], l[3]]
    }
    pub fn lit(m: &[u8]) -> Option<Self> {
        let &[dqa, scan_cfg, scan_req, tx, a, b, c, d, e, f, g, h] = m else { return None };
        Some(Demarrage { dqa: dqa == 1, scan_cfg, scan_req, tx, soc: (u32::from_le_bytes([a, b, c, d]), u32::from_le_bytes([e, f, g, h])) })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Securite { Ouvert, Wep, Wpa, Wpa2, Wpa3 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reseau {
    pub bssid: [u8; 6],
    pub ssid: Vec<u8>,
    pub canal: u8,
    pub securite: Securite,
    pub rssi: i8,
}

impl Reseau {
    pub fn octets(&self) -> Vec<u8> {
        let mut v = self.bssid.to_vec();
        v.extend_from_slice(&[self.canal, self.securite as u8, self.rssi as u8]);
        v.extend_from_slice(&self.ssid);
        v
    }
    pub fn lit(m: &[u8]) -> Option<Self> {
        let &[a, b, c, d, e, f, canal, securite, rssi, ref ssid @ ..] = m else { return None };
        let securite = [Securite::Ouvert, Securite::Wep, Securite::Wpa, Securite::Wpa2, Securite::Wpa3].get(securite as usize).copied()?;
        (ssid.len() <= 32).then(|| Reseau { bssid: [a, b, c, d, e, f], ssid: ssid.to_vec(), canal, securite, rssi: rssi as i8 })
    }
}
