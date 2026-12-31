//! Les noms : quatre lettres par etage, depuis la racine.

use alloc::vec::Vec;
use core::fmt;

pub type Seg = [u8; 4];

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Chemin(pub(crate) Vec<Seg>);

fn seg(m: &str) -> Seg {
    let mut s = [b'_'; 4];
    for (c, o) in s.iter_mut().zip(m.bytes()) { *c = o; }
    s
}

impl Chemin {
    /// `\_SB.PCI0.BAT0`, toujours depuis la racine.
    pub fn lis(t: &str) -> Self { Chemin(t.trim_start_matches('\\').split('.').filter(|m| !m.is_empty()).map(seg).collect()) }
    pub fn plus(&self, nom: &str) -> Self { self.avec(&[seg(nom)]) }
    pub(crate) fn avec(&self, s: &[Seg]) -> Self {
        let mut v = self.0.clone();
        v.extend_from_slice(s);
        Chemin(v)
    }
    pub fn parent(&self) -> Option<Self> { self.0.split_last().map(|(_, r)| Chemin(r.to_vec())) }
    pub fn finit_par(&self, nom: &str) -> bool { self.0.last() == Some(&seg(nom)) }
}

impl fmt::Display for Chemin {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("\\")?;
        for (i, s) in self.0.iter().enumerate() {
            if i > 0 { f.write_str(".")?; }
            for &o in s { write!(f, "{}", if o.is_ascii_graphic() { o as char } else { '?' })?; }
        }
        Ok(())
    }
}
impl fmt::Debug for Chemin {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { fmt::Display::fmt(self, f) }
}

/// Un nom tel qu'ecrit dans la table, avant de savoir ou il mene.
pub(crate) struct Ecrit { pub absolu: bool, pub remonte: usize, pub segs: Vec<Seg> }

impl Ecrit {
    /// Ou ce nom se cree.
    pub fn pose(&self, portee: &Chemin) -> Option<Chemin> {
        if self.absolu { return Some(Chemin(self.segs.clone())); }
        let garde = portee.0.len().checked_sub(self.remonte)?;
        Some(Chemin(portee.0[..garde].to_vec()).avec(&self.segs))
    }

    /// Ou ce nom se cherche : un seul mot remonte les etages.
    pub fn cherche(&self, portee: &Chemin, existe: impl Fn(&Chemin) -> bool) -> Option<Chemin> {
        let premier = self.pose(portee)?;
        if self.absolu || self.remonte > 0 || self.segs.len() != 1 { return existe(&premier).then_some(premier); }
        let mut ou = Some(portee.clone());
        while let Some(p) = ou {
            let c = p.avec(&self.segs);
            if existe(&c) { return Some(c); }
            ou = p.parent();
        }
        None
    }
}

pub(crate) fn commence_un_nom(o: u8) -> bool { matches!(o, b'\\' | b'^' | 0x2E | 0x2F | b'A'..=b'Z' | b'_') }
