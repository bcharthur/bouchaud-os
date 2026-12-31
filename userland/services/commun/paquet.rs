// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_BUREAU_RING3_V1 -- ce qui passe entre le noyau et `/bin/bureau`.
//!
//! Le meme fichier des deux cotes. Tout est relu champ par champ : un message trop
//! court, une valeur inconnue ou une longueur folle donnent `None`, jamais une lecture
//! hors du tampon.

use alloc::string::String;
use alloc::vec::Vec;

pub struct Lu<'a> { o: &'a [u8] }

impl<'a> Lu<'a> {
    pub fn neuf(o: &'a [u8]) -> Self { Lu { o } }
    pub fn prend(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.o.len() { return None; }
        let (a, b) = self.o.split_at(n);
        self.o = b;
        Some(a)
    }
    pub fn reste(&self) -> usize { self.o.len() }
}

pub trait Paquet: Sized {
    fn met(&self, s: &mut Vec<u8>);
    fn lit(l: &mut Lu) -> Option<Self>;
}

macro_rules! entiers { ($($t:ty),*) => { $(impl Paquet for $t {
    fn met(&self, s: &mut Vec<u8>) { s.extend_from_slice(&self.to_le_bytes()); }
    fn lit(l: &mut Lu) -> Option<Self> { Some(<$t>::from_le_bytes(l.prend(core::mem::size_of::<$t>())?.try_into().ok()?)) }
})* } }
entiers!(u8, u16, u32, u64, usize, i32, i64);

impl Paquet for bool {
    fn met(&self, s: &mut Vec<u8>) { s.push(*self as u8); }
    fn lit(l: &mut Lu) -> Option<Self> { match l.prend(1)?[0] { 0 => Some(false), 1 => Some(true), _ => None } }
}

impl Paquet for String {
    fn met(&self, s: &mut Vec<u8>) { (self.len() as u32).met(s); s.extend_from_slice(self.as_bytes()); }
    fn lit(l: &mut Lu) -> Option<Self> {
        let n = u32::lit(l)? as usize;
        core::str::from_utf8(l.prend(n)?).ok().map(String::from)
    }
}

impl<T: Paquet> Paquet for Option<T> {
    fn met(&self, s: &mut Vec<u8>) { self.is_some().met(s); if let Some(v) = self { v.met(s); } }
    fn lit(l: &mut Lu) -> Option<Self> { Some(if bool::lit(l)? { Some(T::lit(l)?) } else { None }) }
}

impl<T: Paquet, U: Paquet> Paquet for Result<T, U> {
    fn met(&self, s: &mut Vec<u8>) { self.is_ok().met(s); match self { Ok(v) => v.met(s), Err(e) => e.met(s) } }
    fn lit(l: &mut Lu) -> Option<Self> { Some(if bool::lit(l)? { Ok(T::lit(l)?) } else { Err(U::lit(l)?) }) }
}

impl<T: Paquet> Paquet for Vec<T> {
    fn met(&self, s: &mut Vec<u8>) { (self.len() as u32).met(s); for v in self { v.met(s); } }
    fn lit(l: &mut Lu) -> Option<Self> {
        let n = u32::lit(l)? as usize;
        // Tout element pese au moins un octet : une longueur ne reserve jamais plus que recu.
        if n > l.reste() { return None; }
        let mut v = Vec::with_capacity(n);
        for _ in 0..n { v.push(T::lit(l)?); }
        Some(v)
    }
}

impl<T: Paquet, const N: usize> Paquet for [T; N] {
    fn met(&self, s: &mut Vec<u8>) { for v in self { v.met(s); } }
    fn lit(l: &mut Lu) -> Option<Self> {
        let mut v = Vec::with_capacity(N);
        for _ in 0..N { v.push(T::lit(l)?); }
        v.try_into().ok()
    }
}

impl Paquet for () {
    fn met(&self, _s: &mut Vec<u8>) {}
    fn lit(_l: &mut Lu) -> Option<Self> { Some(()) }
}

macro_rules! tuples { ($(($($t:ident $i:tt),+)),*) => { $(impl<$($t: Paquet),+> Paquet for ($($t,)+) {
    fn met(&self, s: &mut Vec<u8>) { $(self.$i.met(s);)+ }
    fn lit(l: &mut Lu) -> Option<Self> { Some(($($t::lit(l)?,)+)) }
})* } }
tuples!((A 0, B 1), (A 0, B 1, C 2), (A 0, B 1, C 2, D 3), (A 0, B 1, C 2, D 3, E 4), (A 0, B 1, C 2, D 3, E 4, F 5),
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6), (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7));

/// Une structure, champ par champ.
macro_rules! champs { ($t:ty { $($c:ident),+ $(,)? }) => { impl Paquet for $t {
    fn met(&self, s: &mut Vec<u8>) { $(self.$c.met(s);)+ }
    fn lit(l: &mut Lu) -> Option<Self> { Some(Self { $($c: Paquet::lit(l)?),+ }) }
} } }

/// Une enumeration sans charge, par son rang dans la liste.
macro_rules! rangs { ($t:ty { $($c:ident),+ $(,)? }) => { impl Paquet for $t {
    fn met(&self, s: &mut Vec<u8>) {
        const TOUS: &[$t] = &[$(<$t>::$c),+];
        // Une variante oubliee ici ne compile pas : elle partait en silence.
        match self { $(<$t>::$c => {})+ }
        s.push(TOUS.iter().position(|v| v == self).unwrap_or(255) as u8);
    }
    fn lit(l: &mut Lu) -> Option<Self> {
        const TOUS: &[$t] = &[$(<$t>::$c),+];
        TOUS.get(u8::lit(l)? as usize).copied()
    }
} } }

pub(crate) use {champs, rangs};
