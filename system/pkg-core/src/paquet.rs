//! Le fichier `.bpkg` : manifeste signe + charge, verifies dans cet ordre.
//!
//!   "BPKG1\n"
//!   <longueur du manifeste : u32 LE, 1..=4096>
//!   <manifeste canonique>
//!   <signature Ed25519 du manifeste : 64 octets>
//!   <charge : jusqu'a la fin du fichier>
//!
//! SIGNATURE FIABLE (cle de confiance) -> CHARGE VALIDE (longueur + SHA-256
//! du manifeste) : rien n'est lu de la charge avant les deux.
use crate::manifeste::{self, Paquet, Refus};
use crate::sha256::sha256;
use crate::CleDeConfiance;

pub const MAGIE: &[u8; 6] = b"BPKG1\n";

pub struct Ouvert<'a> {
    pub paquet: Paquet,
    pub manifeste: &'a [u8],
    pub signature: &'a [u8; 64],
    pub charge: &'a [u8],
}

pub fn ouvre<'a>(octets: &'a [u8], cles: &[CleDeConfiance]) -> Result<Ouvert<'a>, Refus> {
    if octets.len() < 10 || &octets[..6] != MAGIE { return Err(Refus::Forme); }
    let n = u32::from_le_bytes([octets[6], octets[7], octets[8], octets[9]]) as usize;
    if n == 0 || n > 4096 { return Err(Refus::Forme); }
    let manifeste = octets.get(10..10 + n).ok_or(Refus::Forme)?;
    let signature: &[u8; 64] = octets.get(10 + n..74 + n).ok_or(Refus::Forme)?.try_into().map_err(|_| Refus::Forme)?;
    let charge = &octets[74 + n..];
    let paquet = manifeste::verifie_signe(manifeste, signature, cles)?;
    manifeste::verifie_charge(&paquet, charge.len() as u64, &sha256(charge))?;
    Ok(Ouvert { paquet, manifeste, signature, charge })
}

/// Assemble un `.bpkg` (outils et tests).
pub fn assemble(manifeste: &[u8], signature: &[u8; 64], charge: &[u8]) -> alloc::vec::Vec<u8> {
    let mut o = alloc::vec::Vec::new();
    o.extend_from_slice(MAGIE);
    o.extend_from_slice(&(manifeste.len() as u32).to_le_bytes());
    o.extend_from_slice(manifeste);
    o.extend_from_slice(signature);
    o.extend_from_slice(charge);
    o
}
