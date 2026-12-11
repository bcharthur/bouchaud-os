// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Adresse MAC et donnees de la NVM (BOUCHAUD_IWX_NVM_V1). PUR. Adapte de
//! `iwx_set_mac_addr_from_csr()`, `iwx_flip_hw_address()`, `iwx_is_valid_mac_addr()`
//! et `iwx_nvm_get()` d'OpenBSD : la MAC se lit dans les registres (fusibles OEM
//! d'abord, puis OTP), le reste dans la reponse de `NVM_GET_INFO` (v4).

extern crate alloc;
use alloc::vec::Vec;

use super::proto::CommandeOwned;
use super::regs::*;

/// Base des registres d'adresse MAC pour la famille 22000 (AX200).
pub const CSR_BASE_MAC: u32 = 0x380;
pub const MAC_OTP0: u32 = CSR_BASE_MAC;
pub const MAC_OTP1: u32 = CSR_BASE_MAC + 4;
pub const MAC_STRAP0: u32 = CSR_BASE_MAC + 8;
pub const MAC_STRAP1: u32 = CSR_BASE_MAC + 12;

pub const NB_CANAUX: usize = 110;
/// Taille de la reponse `NVM_GET_INFO` v4 : general 8 + sku 4 + phy 8 + regulatoire (4 + 4 + 110 * 4).
pub const TAILLE_REPONSE_V4: usize = 8 + 4 + 8 + 4 + 4 + NB_CANAUX * 4;

pub const SKU_BANDE_2_4: u32 = 1 << 0;
pub const SKU_BANDE_5_2: u32 = 1 << 1;
pub const SKU_11N: u32 = 1 << 2;
pub const SKU_11AC: u32 = 1 << 3;
pub const SKU_11AX: u32 = 1 << 4;
pub const SKU_MIMO_DESACTIVE: u32 = 1 << 5;

/// `iwx_flip_hw_address` : deux mots lus dans les registres -> six octets.
pub fn retourne_adresse(mot0: u32, mot1: u32) -> [u8; 6] {
    let (a, b) = (mot0.to_le_bytes(), mot1.to_le_bytes());
    [a[3], a[2], a[1], a[0], b[1], b[0]]
}

/// `iwx_is_valid_mac_addr` : ni l'adresse reservee d'Intel, ni diffusion, ni nulle, ni multicast.
pub fn adresse_valide(m: &[u8; 6]) -> bool {
    *m != [0x02, 0xcc, 0xaa, 0xff, 0xee, 0x00] && *m != [0xff; 6] && *m != [0; 6] && m[0] & 1 == 0
}

/// Choisit l'adresse : fusibles OEM (STRAP) s'ils sont valides, sinon OTP.
pub fn choisit_mac(strap0: u32, strap1: u32, otp0: u32, otp1: u32) -> Option<[u8; 6]> {
    let s = retourne_adresse(strap0, strap1);
    if adresse_valide(&s) {
        return Some(s);
    }
    let o = retourne_adresse(otp0, otp1);
    adresse_valide(&o).then_some(o)
}

/// `NVM_GET_INFO` (groupe REGULATORY_AND_NVM, un mot reserve).
pub fn nvm_get_info() -> CommandeOwned {
    CommandeOwned { groupe: REGULATORY_AND_NVM_GROUP as u8, opcode: NVM_GET_INFO as u8, version: 0, charge: alloc::vec![0; 4] }
}

#[derive(Debug, PartialEq, Eq)]
pub struct DonneesNvm {
    pub version: u16,
    pub nb_adresses: u8,
    pub sku: u32,
    pub antennes_tx: u8,
    pub antennes_rx: u8,
    pub lar: bool,
    pub profil_canaux: Vec<u32>,
}

impl DonneesNvm {
    pub fn bande_2_4(&self) -> bool { self.sku & SKU_BANDE_2_4 != 0 }
    pub fn bande_5(&self) -> bool { self.sku & SKU_BANDE_5_2 != 0 }
    pub fn n(&self) -> bool { self.sku & SKU_11N != 0 }
    pub fn ac(&self) -> bool { self.sku & SKU_11AC != 0 }
    pub fn ax(&self) -> bool { self.sku & SKU_11AX != 0 }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurNvm {
    /// Taille inattendue (autre version de la reponse).
    Taille(usize),
}

/// Decode la reponse `NVM_GET_INFO` v4. `lar_supporte` : capacite du firmware.
pub fn decode_nvm_get_info(charge: &[u8], lar_supporte: bool) -> Result<DonneesNvm, ErreurNvm> {
    if charge.len() != TAILLE_REPONSE_V4 {
        return Err(ErreurNvm::Taille(charge.len()));
    }
    let u32at = |o: usize| u32::from_le_bytes([charge[o], charge[o + 1], charge[o + 2], charge[o + 3]]);
    let version = u16::from_le_bytes([charge[4], charge[5]]);
    let nb_adresses = charge[7];
    let sku = u32at(8);
    let (tx, rx) = (u32at(12) as u8, u32at(16) as u8);
    let lar = u32at(20) != 0 && lar_supporte;
    let profil_canaux = (0..NB_CANAUX).map(|i| u32at(28 + 4 * i)).collect();
    Ok(DonneesNvm { version, nb_adresses, sku, antennes_tx: tx, antennes_rx: rx, lar, profil_canaux })
}
