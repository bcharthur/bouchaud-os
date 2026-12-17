//! Versions : segments numeriques separes par des points (`2026.1.2`).
use alloc::vec::Vec;
use core::cmp::Ordering;

#[derive(Clone, Debug, Eq)]
pub struct Version(Vec<u64>);

impl Version {
    /// 1 a 6 segments decimaux sans zero de tete (sauf `0`), chacun < 10^9.
    pub fn analyse(t: &str) -> Option<Version> {
        let mut segs = Vec::new();
        for s in t.split('.') {
            if s.is_empty() || s.len() > 9 || (s.len() > 1 && s.starts_with('0')) {
                return None;
            }
            if !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            segs.push(s.parse::<u64>().ok()?);
        }
        if segs.is_empty() || segs.len() > 6 { None } else { Some(Version(segs)) }
    }
}

impl Ord for Version {
    /// `1.2` == `1.2.0` : les segments absents valent zero.
    fn cmp(&self, o: &Self) -> Ordering {
        for i in 0..self.0.len().max(o.0.len()) {
            let (a, b) = (self.0.get(i).copied().unwrap_or(0), o.0.get(i).copied().unwrap_or(0));
            if a != b {
                return a.cmp(&b);
            }
        }
        Ordering::Equal
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.cmp(o)) }
}

/// Coherent avec `Ord` : `1.2` == `1.2.0`.
impl PartialEq for Version {
    fn eq(&self, o: &Self) -> bool { self.cmp(o) == Ordering::Equal }
}
