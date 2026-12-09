// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! « Context info » de l'AX200 (BOUCHAUD_IWX_CTXT_V1) : la structure que le
//! materiel lit pour charger LUI-MEME le firmware depuis la memoire DMA.
//! PUR : construit les octets ; le pilote fournit les adresses physiques.
//!
//! Adapte de `iwx_ctxt_info_init()` et `iwx_init_fw_sec()` d'OpenBSD
//! (`if_iwx.c`, ISC) et de `struct iwx_context_info` (`if_iwxreg.h`).

extern crate alloc;
use alloc::vec::Vec;

use super::fw::{Firmware, Section, TypeImage};
use super::regs::*;

/// Separateurs de sections dans l'image du firmware.
pub const SEPARATEUR_CPU1_CPU2: u32 = 0xFFFF_CCCC;
pub const SEPARATEUR_PAGING: u32 = 0xAAAA_BBBB;

pub const TAILLE: usize = 8 + 8 + 8 + 24 + 16 + 16 + 16 + 16 + 16 + 64 + 3 * (MAX_DRAM_ENTRY as usize) * 8 + 64;

// Decalages des champs dans `iwx_context_info`.
const O_VERSION: usize = 0;
const O_CONTROL: usize = 8;
const O_RBD: usize = 24;
const O_HCMD: usize = 48;
const O_DRAM: usize = 8 + 8 + 8 + 24 + 16 + 16 + 16 + 16 + 16 + 64;

/// Sections d'une image, decoupees en blocs LMAC, UMAC et pagination.
#[derive(Debug, PartialEq, Eq)]
pub struct Decoupage {
    pub lmac: Vec<Section>,
    pub umac: Vec<Section>,
    pub paging: Vec<Section>,
}

/// `iwx_get_num_sections` : cinq groupes separes par deux marqueurs.
pub fn decoupe(sections: &[Section]) -> Decoupage {
    let (mut lmac, mut umac, mut paging) = (Vec::new(), Vec::new(), Vec::new());
    let mut groupe = 0;
    for s in sections {
        match s.adresse {
            SEPARATEUR_CPU1_CPU2 | SEPARATEUR_PAGING => {
                groupe += 1;
                continue;
            }
            _ => {}
        }
        match groupe {
            0 => lmac.push(*s),
            1 => umac.push(*s),
            _ => paging.push(*s),
        }
    }
    Decoupage { lmac, umac, paging }
}

/// Adresses physiques deja allouees par le pilote.
pub struct Adresses<'a> {
    pub hw_rev: u32,
    pub rx_libres: u64,
    pub rx_utilises: u64,
    pub rx_etat: u64,
    pub file_commandes: u64,
    /// Adresses physiques des blocs DMA de chaque section (meme ordre que `Decoupage`).
    pub lmac: &'a [u64],
    pub umac: &'a [u64],
    pub paging: &'a [u64],
}

fn ecrit16(b: &mut [u8], o: usize, v: u16) { b[o..o + 2].copy_from_slice(&v.to_le_bytes()); }
fn ecrit32(b: &mut [u8], o: usize, v: u32) { b[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
fn ecrit64(b: &mut [u8], o: usize, v: u64) { b[o..o + 8].copy_from_slice(&v.to_le_bytes()); }

/// Exposant de la taille de la file RX (`IWX_RX_QUEUE_CB_SIZE`).
pub fn cb_rx(n: u32) -> u32 {
    31 - n.leading_zeros() // fls(n) - 1
}

/// Construit le `struct iwx_context_info`.
pub fn construit(a: &Adresses) -> Result<Vec<u8>, &'static str> {
    let max = MAX_DRAM_ENTRY as usize;
    if a.lmac.len() > max || a.umac.len() > max || a.paging.len() > max {
        return Err("trop de sections pour le context info");
    }
    let mut b = alloc::vec![0u8; TAILLE];
    ecrit16(&mut b, O_VERSION, a.hw_rev as u16); // mac_id
    ecrit16(&mut b, O_VERSION + 2, 0); // version
    ecrit16(&mut b, O_VERSION + 4, (TAILLE / 4) as u16); // taille en mots
    let cb = cb_rx(MQ_RX_TABLE_SIZE);
    if cb >= 0xF {
        return Err("taille de file RX hors borne");
    }
    let flags = CTXT_INFO_TFD_FORMAT_LONG
        | (cb << CTXT_INFO_RB_CB_SIZE_POS)
        | (CTXT_INFO_RB_SIZE_4K << CTXT_INFO_RB_SIZE_POS);
    ecrit32(&mut b, O_CONTROL, flags);
    ecrit64(&mut b, O_RBD, a.rx_libres);
    ecrit64(&mut b, O_RBD + 8, a.rx_utilises);
    ecrit64(&mut b, O_RBD + 16, a.rx_etat);
    ecrit64(&mut b, O_HCMD, a.file_commandes);
    // cmd_queue_size : exposant de TX_RING_COUNT, moins 3 (IWX_TFD_QUEUE_CB_SIZE).
    b[O_HCMD + 8] = (cb_rx(TX_RING_COUNT) - 3) as u8;
    // dram : umac_img[64], lmac_img[64], virtual_img[64].
    for (i, p) in a.umac.iter().enumerate() { ecrit64(&mut b, O_DRAM + i * 8, *p); }
    for (i, p) in a.lmac.iter().enumerate() { ecrit64(&mut b, O_DRAM + (max + i) * 8, *p); }
    for (i, p) in a.paging.iter().enumerate() { ecrit64(&mut b, O_DRAM + (2 * max + i) * 8, *p); }
    Ok(b)
}

/// Raccourci : sections de l'image reguliere d'un firmware.
pub fn sections_regulieres(fw: &Firmware) -> Decoupage {
    decoupe(&fw.sections[TypeImage::Regulier as usize])
}
