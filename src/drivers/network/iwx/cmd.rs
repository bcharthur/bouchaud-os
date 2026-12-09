// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! File de commandes hote -> firmware (TFD) et decodage des paquets recus
//! (BOUCHAUD_IWX_CMD_V1). PUR : travaille sur des tampons que le pilote fournit
//! (memoire DMA reelle ou simple `Vec` dans les tests), et rend la valeur a
//! ecrire dans `HBUS_TARG_WRPTR`.
//!
//! Adapte de `iwx_send_cmd()`, `iwx_cmd_done()` et `iwx_rx_pkt()` d'OpenBSD
//! (`if_iwx.c`, ISC). Une commande est un en-tete « large » de 8 octets suivi
//! de sa charge ; le TFD (256 octets, 25 TB de 10 octets) la designe en un ou
//! deux morceaux (le premier TB est plafonne a 20 octets). Les commandes du
//! groupe 0 partent dans LONG_GROUP : les firmwares recents refusent l'ancien
//! format.

extern crate alloc;
use alloc::vec::Vec;

use super::regs::*;

pub const TAILLE_TFD: usize = 256;
pub const NB_TFD: usize = 256;
pub const ENTETE_LARGE: usize = 8;
pub const TAILLE_PREMIER_TB: usize = 20;
pub const TAILLE_Ppremier_TB: usize = 20;
/// Taille d'un emplacement de commande dans le tampon des commandes.
pub const TAILLE_EMPLACEMENT: usize = 512;
/// Charge maximale d'une commande (en-tete exclu), via le tampon « grand ».
pub const CHARGE_MAX: usize = 4096 - ENTETE_LARGE;
pub const TAILLE_GRAND: usize = 4096;
pub const GROUPE_LONG: u8 = 0x1;
pub const FILE_COMMANDES: u8 = 0; // IWX_DQA_CMD_QUEUE

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurCmd {
    /// Les 256 emplacements sont occupes.
    FilePleine,
    /// Charge au-dela de 4088 octets.
    TropGrosse,
    /// Une reponse arrive pour une file ou un indice inattendus.
    ReponseInattendue,
}

/// Une commande a envoyer.
pub struct Commande<'a> {
    pub groupe: u8,
    pub opcode: u8,
    pub version: u8,
    pub charge: &'a [u8],
}

/// Adresses physiques des tampons (la file elle-meme ne connait que des octets).
pub struct Dma {
    pub tfd_phys: u64,
    pub emplacements_phys: u64,
    pub grand_phys: u64,
}

pub struct FileCmd {
    pub tfd: Vec<u8>,
    pub emplacements: Vec<u8>,
    pub grand: Vec<u8>,
    dma: Dma,
    cur: usize,
    tail: usize,
    pub en_file: usize,
    /// Commandes du groupe 0 envoyees « etroites » (le code de retour doit les reconnaitre).
    etroites: [bool; NB_TFD],
}

fn ecrit16(b: &mut [u8], o: usize, v: u16) { b[o..o + 2].copy_from_slice(&v.to_le_bytes()); }
fn ecrit64(b: &mut [u8], o: usize, v: u64) { b[o..o + 8].copy_from_slice(&v.to_le_bytes()); }

impl FileCmd {
    pub fn new(dma: Dma) -> Self {
        FileCmd {
            tfd: alloc::vec![0; TAILLE_TFD * NB_TFD],
            emplacements: alloc::vec![0; TAILLE_EMPLACEMENT * NB_TFD],
            grand: alloc::vec![0; TAILLE_GRAND],
            dma, cur: 0, tail: 0, en_file: 0, etroites: [false; NB_TFD],
        }
    }

    /// Indice du prochain emplacement.
    pub fn courant(&self) -> usize { self.cur }

    /// Place la commande dans la file ; rend la valeur de `HBUS_TARG_WRPTR`
    /// (`file << 16 | index`) a ecrire pour declencher le firmware.
    pub fn envoie(&mut self, c: &Commande) -> Result<u32, ErreurCmd> {
        if c.charge.len() > CHARGE_MAX {
            return Err(ErreurCmd::TropGrosse);
        }
        if self.en_file >= NB_TFD - 1 {
            return Err(ErreurCmd::FilePleine);
        }
        let idx = self.cur;
        let (groupe, etroite) = if c.groupe == 0 { (GROUPE_LONG, true) } else { (c.groupe, false) };
        self.etroites[idx] = etroite;
        let total = ENTETE_LARGE + c.charge.len();
        let (octets, phys): (&mut [u8], u64) = if c.charge.len() > TAILLE_EMPLACEMENT - ENTETE_LARGE {
            (&mut self.grand[..], self.dma.grand_phys)
        } else {
            let o = idx * TAILLE_EMPLACEMENT;
            (&mut self.emplacements[o..o + TAILLE_EMPLACEMENT], self.dma.emplacements_phys + o as u64)
        };
        octets[..total.max(ENTETE_LARGE)].fill(0);
        octets[0] = c.opcode;
        octets[1] = groupe;
        octets[2] = idx as u8;
        octets[3] = FILE_COMMANDES;
        ecrit16(octets, 4, c.charge.len() as u16);
        octets[7] = c.version;
        octets[ENTETE_LARGE..total].copy_from_slice(c.charge);

        let d = idx * TAILLE_TFD;
        let t = &mut self.tfd[d..d + TAILLE_TFD];
        t.fill(0);
        let premier = total.min(TAILLE_PREMIER_TB);
        // TB 0 : tb_len (u16) puis adresse (u64) ; num_tbs en tete (u16).
        ecrit16(t, 2, premier as u16);
        ecrit64(t, 4, phys);
        if total > TAILLE_PREMIER_TB {
            ecrit16(t, 2 + 10, (total - TAILLE_PREMIER_TB) as u16);
            ecrit64(t, 2 + 10 + 2, phys + TAILLE_PREMIER_TB as u64);
            ecrit16(t, 0, 2);
        } else {
            ecrit16(t, 0, 1);
        }
        self.en_file += 1;
        self.cur = (self.cur + 1) % NB_TFD;
        Ok(((FILE_COMMANDES as u32) << 16) | self.cur as u32)
    }

    /// Adresse physique du TFD d'indice `i` (pour les tests de coherence).
    pub fn tfd_phys(&self, i: usize) -> u64 { self.dma.tfd_phys + (i * TAILLE_TFD) as u64 }

    /// Le firmware a repondu a la commande d'indice `idx` de la file `qid`.
    pub fn termine(&mut self, qid: u8, idx: u8) -> Result<(), ErreurCmd> {
        if qid != FILE_COMMANDES || self.en_file == 0 || idx as usize != self.tail {
            return Err(ErreurCmd::ReponseInattendue);
        }
        self.tail = (self.tail + 1) % NB_TFD;
        self.en_file -= 1;
        Ok(())
    }

    /// La commande d'indice `idx` etait-elle envoyee dans LONG_GROUP au lieu du groupe 0 ?
    pub fn etait_etroite(&self, idx: u8) -> bool { self.etroites[idx as usize] }
}


/// Paquet recu du firmware : reponse a une commande ou notification.
#[derive(Debug, PartialEq, Eq)]
pub struct Paquet<'a> {
    pub taille_trame: usize,
    /// Code etendu : `groupe << 8 | opcode`.
    pub code: u16,
    pub idx: u8,
    pub qid: u8,
    pub charge: &'a [u8],
    /// Reponse a une commande (et non notification) : bit 7 de `qid` a zero.
    pub est_reponse: bool,
}

/// Decode un paquet (`struct iwx_rx_packet` : len_n_flags u32, puis code, flags=groupe, idx, qid).
pub fn decode_paquet(b: &[u8]) -> Option<Paquet<'_>> {
    if b.len() < 8 {
        return None;
    }
    let len_n_flags = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let taille = (len_n_flags & FH_RSCSR_FRAME_SIZE_MSK) as usize;
    let total = 4 + taille;
    if taille < 4 || total > b.len() {
        return None;
    }
    let (opcode, groupe, idx, qid) = (b[4], b[5], b[6], b[7]);
    Some(Paquet {
        taille_trame: total,
        code: ((groupe as u16) << 8) | opcode as u16,
        idx,
        qid: qid & 0x7f,
        charge: &b[8..total],
        est_reponse: qid & 0x80 == 0,
    })
}
