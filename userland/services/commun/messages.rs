// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ce qui passe dans les deux tubes entre le noyau et un service confine. PUR, le
//! meme fichier des deux cotes. Un message : genre, longueur (deux octets, poids
//! faible d'abord), charge.

use alloc::vec::Vec;

pub const TETE: usize = 3;
pub const CHARGE_MAX: usize = 4096;

pub fn message(genre: u8, morceaux: &[&[u8]]) -> Vec<u8> {
    let n: usize = morceaux.iter().map(|m| m.len()).sum();
    let mut v = Vec::with_capacity(TETE + n.min(CHARGE_MAX));
    v.push(genre);
    v.extend_from_slice(&(n.min(CHARGE_MAX) as u16).to_le_bytes());
    for m in morceaux { v.extend_from_slice(m); }
    v.truncate(TETE + CHARGE_MAX);
    v
}

/// Recolle les messages d'un tube.
#[derive(Default)]
pub struct Lecteur { tampon: Vec<u8>, lus: usize }

impl Lecteur {
    pub const fn neuf() -> Self { Lecteur { tampon: Vec::new(), lus: 0 } }

    pub fn recoit(&mut self, octets: &[u8]) {
        self.tampon.drain(..core::mem::take(&mut self.lus));
        self.tampon.extend_from_slice(octets);
    }

    /// `Err` : une longueur impossible, plus rien n'est a sa place.
    pub fn prend(&mut self) -> Result<Option<(u8, Vec<u8>)>, ()> {
        let t = &self.tampon[self.lus..];
        let &[genre, a, b, ref reste @ ..] = t else { return Ok(None) };
        let n = u16::from_le_bytes([a, b]) as usize;
        if n > CHARGE_MAX { return Err(()); }
        let Some(charge) = reste.get(..n) else { return Ok(None) };
        let m = (genre, charge.to_vec());
        self.lus += TETE + n;
        Ok(Some(m))
    }
}
