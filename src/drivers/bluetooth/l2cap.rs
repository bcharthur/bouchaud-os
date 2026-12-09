// SPDX-License-Identifier: MIT OR Apache-2.0
//! Trames ACL et L2CAP de base (BOUCHAUD_BT_L2CAP_V1) : fragmentation et
//! reassemblage sur les canaux fixes LE (ATT 0x0004, signalisation 0x0005, SMP
//! 0x0006). Formats : Bluetooth Core, volume 4 partie B (transport USB / ACL
//! data) et volume 3 partie A (L2CAP). PUR.

extern crate alloc;
use alloc::vec::Vec;

pub const CID_ATT: u16 = 0x0004;
pub const CID_SIGNALISATION_LE: u16 = 0x0005;
pub const CID_SMP: u16 = 0x0006;

const PB_DEBUT: u16 = 0x2;
const PB_SUITE: u16 = 0x1;

/// Decoupe une SDU L2CAP en trames ACL de `taille_max` octets de donnees au plus.
pub fn encode(handle: u16, cid: u16, charge: &[u8], taille_max: usize) -> Vec<Vec<u8>> {
    let mut l2 = Vec::with_capacity(4 + charge.len());
    l2.extend_from_slice(&(charge.len() as u16).to_le_bytes());
    l2.extend_from_slice(&cid.to_le_bytes());
    l2.extend_from_slice(charge);
    let taille_max = taille_max.max(8);
    let mut sortie = Vec::new();
    for (i, morceau) in l2.chunks(taille_max).enumerate() {
        let pb = if i == 0 { PB_DEBUT } else { PB_SUITE };
        let mut t = Vec::with_capacity(4 + morceau.len());
        t.extend_from_slice(&((handle & 0x0fff) | (pb << 12)).to_le_bytes());
        t.extend_from_slice(&(morceau.len() as u16).to_le_bytes());
        t.extend_from_slice(morceau);
        sortie.push(t);
    }
    sortie
}

/// Une SDU L2CAP complete.
#[derive(Debug, PartialEq, Eq)]
pub struct Sdu {
    pub handle: u16,
    pub cid: u16,
    pub charge: Vec<u8>,
}

/// Reassemble les trames ACL recues (une SDU en cours par connexion suffit ici :
/// le controleur ne melange pas deux SDU d'un meme handle).
#[derive(Default)]
pub struct Reassemblage {
    handle: u16,
    cid: u16,
    attendu: usize,
    tampon: Vec<u8>,
    en_cours: bool,
}

impl Reassemblage {
    pub fn new() -> Self { Self::default() }

    /// Consomme une trame ACL ; rend une SDU quand elle est complete.
    pub fn recoit(&mut self, acl: &[u8]) -> Option<Sdu> {
        if acl.len() < 4 { return None; }
        let (h, len) = (u16::from_le_bytes([acl[0], acl[1]]), u16::from_le_bytes([acl[2], acl[3]]) as usize);
        let (handle, pb) = (h & 0x0fff, (h >> 12) & 3);
        let donnees = acl.get(4..4 + len)?;
        match pb {
            0 | PB_DEBUT => {
                if donnees.len() < 4 { self.en_cours = false; return None; }
                self.attendu = u16::from_le_bytes([donnees[0], donnees[1]]) as usize;
                self.cid = u16::from_le_bytes([donnees[2], donnees[3]]);
                self.handle = handle;
                self.tampon.clear();
                self.tampon.extend_from_slice(&donnees[4..]);
                self.en_cours = true;
            }
            PB_SUITE => {
                if !self.en_cours || handle != self.handle { return None; }
                self.tampon.extend_from_slice(donnees);
            }
            _ => return None,
        }
        if self.tampon.len() > self.attendu {
            self.en_cours = false;
            return None; // trop long : SDU invalide
        }
        if self.tampon.len() == self.attendu {
            self.en_cours = false;
            return Some(Sdu { handle: self.handle, cid: self.cid, charge: core::mem::take(&mut self.tampon) });
        }
        None
    }
}
