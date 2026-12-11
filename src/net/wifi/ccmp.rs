// SPDX-License-Identifier: MIT OR Apache-2.0
//! CCMP (WPA2, 802.11-2016 12.5.3) et dechiffrement de la cle de groupe
//! (BOUCHAUD_WIFI_CCMP_V1). Les primitives AES-CCM et AES-KW (RFC 3394) viennent
//! des crates RustCrypto `aes`, `ccm`, `aes-kw` (MIT OR Apache-2.0) : on ne
//! reecrit pas AES. Ce module n'ajoute que ce qui est propre au Wi-Fi :
//! construction de l'AAD (champs masques), du nonce et de l'en-tete CCMP.
//!
//! NIVEAU : HOST (aller-retour, falsification, invariants de masquage de l'AAD,
//! vecteur RFC 3394). Pas de vecteur officiel 802.11 reproduit : un echange
//! avec un vrai point d'acces reste a faire.

extern crate alloc;
use alloc::vec::Vec;

use aes::Aes128;
use ccm::aead::{generic_array::GenericArray, Aead, KeyInit, Payload};
use ccm::consts::{U13, U8};
use ccm::Ccm;

type Aes128Ccm = Ccm<Aes128, U8, U13>;

pub const TAILLE_ENTETE: usize = 8;
pub const TAILLE_MIC: usize = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurCcmp {
    Court,
    /// MIC invalide : trame falsifiee, mauvaise cle ou mauvais PN.
    Mic,
    /// En-tete CCMP sans ExtIV : pas du CCMP.
    EnteteInvalide,
}

/// Champs de l'en-tete MAC dont CCMP a besoin.
pub struct EnteteMac<'a> {
    /// 24 octets (ou 30 avec A4) d'en-tete MAC, QoS Control exclu.
    pub mac: &'a [u8],
    /// QoS Control (2 octets) si trame QoS.
    pub qos: Option<[u8; 2]>,
}

/// AAD : FC masque, A1-A3, SC masque (seul le numero de fragment reste), A4, QoS (TID).
pub fn aad(h: &EnteteMac) -> Vec<u8> {
    let m = h.mac;
    let mut a = Vec::with_capacity(30);
    let mut fc0 = m[0];
    // Donnees : les bits 4-6 du sous-type sont masques ; bit 7 (QoS) conserve.
    if (fc0 >> 2) & 3 == 2 {
        fc0 &= 0x8F;
    }
    let fc1 = (m[1] & !(0x08 | 0x10 | 0x20)) | 0x40; // retry, PM, more data a 0 ; protege a 1
    a.push(fc0);
    a.push(fc1);
    a.extend_from_slice(&m[4..22]); // A1, A2, A3
    a.push(m[22] & 0x0F); // numero de fragment seul
    a.push(0);
    if m[1] & 0x03 == 0x03 && m.len() >= 30 {
        a.extend_from_slice(&m[24..30]); // A4
    }
    if let Some(q) = h.qos {
        a.push(q[0] & 0x0F);
        a.push(0);
    }
    a
}

/// Nonce : priorite (TID), A2, PN sur 6 octets, poids fort en premier.
pub fn nonce(h: &EnteteMac, pn: u64) -> [u8; 13] {
    let mut n = [0u8; 13];
    n[0] = h.qos.map_or(0, |q| q[0] & 0x0F);
    n[1..7].copy_from_slice(&h.mac[10..16]);
    for i in 0..6 {
        n[7 + i] = (pn >> (8 * (5 - i))) as u8;
    }
    n
}

/// En-tete CCMP de 8 octets : PN0 PN1 reserve (ExtIV | index de cle) PN2..PN5.
pub fn entete_ccmp(pn: u64, index_cle: u8) -> [u8; 8] {
    [pn as u8, (pn >> 8) as u8, 0, 0x20 | (index_cle << 6), (pn >> 16) as u8, (pn >> 24) as u8, (pn >> 32) as u8, (pn >> 40) as u8]
}

/// PN lu dans l'en-tete CCMP, et index de cle ; `None` si ExtIV absent.
pub fn lit_entete(e: &[u8]) -> Option<(u64, u8)> {
    if e.len() < TAILLE_ENTETE || e[3] & 0x20 == 0 {
        return None;
    }
    let pn = e[0] as u64 | (e[1] as u64) << 8 | (e[4] as u64) << 16 | (e[5] as u64) << 24 | (e[6] as u64) << 32 | (e[7] as u64) << 40;
    Some((pn, e[3] >> 6))
}

/// Chiffre : rend `entete_ccmp || donnees chiffrees || MIC`.
pub fn chiffre(tk: &[u8; 16], h: &EnteteMac, pn: u64, index_cle: u8, clair: &[u8]) -> Vec<u8> {
    let c = Aes128Ccm::new(GenericArray::from_slice(tk));
    let n = nonce(h, pn);
    let a = aad(h);
    let chiffre = c.encrypt(GenericArray::from_slice(&n), Payload { msg: clair, aad: &a })
        .expect("CCM : longueur acceptee");
    let mut sortie = Vec::with_capacity(TAILLE_ENTETE + chiffre.len());
    sortie.extend_from_slice(&entete_ccmp(pn, index_cle));
    sortie.extend_from_slice(&chiffre);
    sortie
}

/// Dechiffre `entete_ccmp || donnees || MIC` ; rend (clair, PN). Le PN doit
/// ensuite etre compare au dernier recu (anti-rejeu) par l'appelant.
pub fn dechiffre(tk: &[u8; 16], h: &EnteteMac, corps: &[u8]) -> Result<(Vec<u8>, u64), ErreurCcmp> {
    if corps.len() < TAILLE_ENTETE + TAILLE_MIC {
        return Err(ErreurCcmp::Court);
    }
    let (pn, _) = lit_entete(corps).ok_or(ErreurCcmp::EnteteInvalide)?;
    let c = Aes128Ccm::new(GenericArray::from_slice(tk));
    let n = nonce(h, pn);
    let a = aad(h);
    let clair = c.decrypt(GenericArray::from_slice(&n), Payload { msg: &corps[TAILLE_ENTETE..], aad: &a })
        .map_err(|_| ErreurCcmp::Mic)?;
    Ok((clair, pn))
}

/// Defait l'enveloppe AES Key Wrap (RFC 3394) des donnees de cle EAPOL
/// (GTK, 4e message). `kek` : 16 octets de la PTK.
pub fn desenveloppe_cle(kek: &[u8; 16], enveloppe: &[u8]) -> Option<Vec<u8>> {
    use aes_kw::KekAes128;
    let k = KekAes128::from(*kek);
    if enveloppe.len() < 24 || enveloppe.len() % 8 != 0 {
        return None;
    }
    let mut sortie = alloc::vec![0u8; enveloppe.len() - 8];
    k.unwrap(enveloppe, &mut sortie).ok()?;
    Some(sortie)
}
