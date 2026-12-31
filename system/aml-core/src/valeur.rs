//! Ce que l'AML manipule.

use crate::{champ::Champ, Chemin, Erreur, Res};
use alloc::{format, rc::Rc, string::{String, ToString}, vec::Vec};
use core::cell::RefCell;

pub type Octets = Rc<RefCell<Vec<u8>>>;
pub type Liste = Rc<RefCell<Vec<Valeur>>>;

/// Un tampon plus grand est une erreur, pas un besoin.
pub(crate) const TAILLE_MAX: usize = 1 << 16;

#[derive(Clone)]
pub enum Valeur {
    Rien,
    Entier(u64),
    Texte(Octets),
    Tampon(Octets),
    Paquet(Liste),
    /// Une case d'un tampon ou d'un texte, d'un paquet.
    Octet(Octets, usize),
    Case(Liste, usize),
    /// Une partie d'un tampon, vue comme un champ.
    Morceau(Rc<Champ>),
    Nom(Chemin),
    /// Une variable designee par `RefOf` : l'appele y ecrit, l'appelant relit.
    Variable(Rc<RefCell<Valeur>>),
}

pub(crate) fn octets(v: Vec<u8>) -> Octets { Rc::new(RefCell::new(v)) }

impl Valeur {
    pub fn texte(t: &str) -> Self { Valeur::Texte(octets(t.as_bytes().to_vec())) }
    pub fn tampon(t: &[u8]) -> Self { Valeur::Tampon(octets(t.to_vec())) }
    pub fn paquet(v: Vec<Valeur>) -> Self { Valeur::Paquet(Rc::new(RefCell::new(v))) }

    /// Un entier, y compris ecrit en texte ou range dans un tampon.
    pub fn entier(&self) -> Option<u64> {
        match self {
            Valeur::Entier(n) => Some(*n),
            Valeur::Tampon(o) => Some(o.borrow().iter().take(8).enumerate().fold(0, |n, (i, &b)| n | (b as u64) << (8 * i))),
            Valeur::Texte(o) => {
                let o = o.borrow();
                let t = core::str::from_utf8(&o).ok()?.trim();
                let (t, base) = t.strip_prefix("0x").map_or((t, 10), |r| (r, 16));
                Some(t.chars().map_while(|c| c.to_digit(base)).fold(0u64, |n, c| n.wrapping_mul(base as u64).wrapping_add(c as u64)))
            }
            Valeur::Octet(o, i) => o.borrow().get(*i).map(|&b| b as u64),
            Valeur::Variable(v) => v.borrow().entier(),
            _ => None,
        }
    }

    pub fn chaine(&self) -> Option<String> {
        match self {
            // Certaines tables rangent leurs noms dans un tampon, zero compris.
            Valeur::Texte(o) | Valeur::Tampon(o) => {
                let o = o.borrow();
                let fin = o.iter().position(|&b| b == 0).unwrap_or(o.len());
                Some(String::from_utf8_lossy(&o[..fin]).trim().to_string())
            }
            Valeur::Entier(n) => Some(format!("{n:X}")),
            _ => None,
        }
    }

    pub fn brut(&self) -> Option<Vec<u8>> {
        match self {
            Valeur::Texte(o) | Valeur::Tampon(o) => Some(o.borrow().clone()),
            Valeur::Entier(n) => Some(n.to_le_bytes().to_vec()),
            _ => None,
        }
    }

    pub fn liste(&self) -> Option<Vec<Valeur>> { if let Valeur::Paquet(p) = self { Some(p.borrow().clone()) } else { None } }

    /// Une copie qui ne partage rien : ce que fait `Store`.
    pub(crate) fn copie(&self, etages: u8) -> Res<Valeur> {
        Ok(match self {
            Valeur::Texte(o) => Valeur::Texte(octets(o.borrow().clone())),
            Valeur::Tampon(o) => Valeur::Tampon(octets(o.borrow().clone())),
            Valeur::Paquet(p) => {
                // Un paquet peut se contenir lui-meme.
                if etages == 0 { return Err(Erreur::Trop); }
                let v: Res<Vec<_>> = p.borrow().iter().map(|v| v.copie(etages - 1)).collect();
                Valeur::paquet(v?)
            }
            v => v.clone(),
        })
    }

    /// `ObjectType`.
    pub(crate) fn genre(&self) -> u64 {
        match self {
            Valeur::Rien => 0,
            Valeur::Entier(_) | Valeur::Octet(..) => 1,
            Valeur::Texte(_) => 2,
            Valeur::Tampon(_) => 3,
            Valeur::Paquet(_) => 4,
            Valeur::Morceau(_) => 14,
            Valeur::Case(l, i) => l.borrow().get(*i).map_or(0, |v| if matches!(v, Valeur::Case(..)) { 0 } else { v.genre() }),
            Valeur::Variable(v) => v.borrow().genre(),
            Valeur::Nom(_) => 0,
        }
    }
}
