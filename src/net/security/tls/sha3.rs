//! SHA-3 et SHAKE (FIPS 202) : ce dont ML-KEM et ML-DSA derivent tout.

const RONDES: [u64; 24] = [
    0x0000000000000001, 0x0000000000008082, 0x800000000000808a, 0x8000000080008000, 0x000000000000808b, 0x0000000080000001,
    0x8000000080008081, 0x8000000000008009, 0x000000000000008a, 0x0000000000000088, 0x0000000080008009, 0x000000008000000a,
    0x000000008000808b, 0x800000000000008b, 0x8000000000008089, 0x8000000000008003, 0x8000000000008002, 0x8000000000000080,
    0x000000000000800a, 0x800000008000000a, 0x8000000080008081, 0x8000000000008080, 0x0000000080000001, 0x8000000080008008,
];
const TOURNE: [u32; 24] = [1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 2, 14, 27, 41, 56, 8, 25, 43, 62, 18, 39, 61, 20, 44];
const PLACE: [usize; 24] = [10, 7, 11, 17, 18, 3, 5, 16, 8, 21, 24, 4, 15, 23, 19, 13, 12, 2, 20, 14, 22, 9, 6, 1];

fn melange(a: &mut [u64; 25]) {
    for ronde in RONDES {
        let mut c = [0u64; 5];
        for x in 0..5 { c[x] = a[x] ^ a[x + 5] ^ a[x + 10] ^ a[x + 15] ^ a[x + 20]; }
        for x in 0..5 {
            let d = c[(x + 4) % 5] ^ c[(x + 1) % 5].rotate_left(1);
            for y in 0..5 { a[x + 5 * y] ^= d; }
        }
        let mut t = a[1];
        for i in 0..24 { t = core::mem::replace(&mut a[PLACE[i]], t.rotate_left(TOURNE[i])); }
        for y in 0..5 {
            let l = [a[5 * y], a[5 * y + 1], a[5 * y + 2], a[5 * y + 3], a[5 * y + 4]];
            for x in 0..5 { a[5 * y + x] = l[x] ^ (!l[(x + 1) % 5] & l[(x + 2) % 5]); }
        }
        a[0] ^= ronde;
    }
}

/// Une eponge : on absorbe, puis on presse autant d'octets qu'on veut.
pub struct Eponge { etat: [u64; 25], debit: usize, ou: usize, fin: u8, presse: bool }

impl Eponge {
    const fn neuve(debit: usize, fin: u8) -> Self { Eponge { etat: [0; 25], debit, ou: 0, fin, presse: false } }
    pub const fn shake128() -> Self { Self::neuve(168, 0x1f) }
    pub const fn shake256() -> Self { Self::neuve(136, 0x1f) }

    pub fn absorbe(mut self, octets: &[u8]) -> Self {
        for &o in octets {
            self.etat[self.ou / 8] ^= (o as u64) << (8 * (self.ou % 8));
            self.ou += 1;
            if self.ou == self.debit { melange(&mut self.etat); self.ou = 0; }
        }
        self
    }

    pub fn presse(&mut self, sortie: &mut [u8]) {
        if !self.presse {
            self.etat[self.ou / 8] ^= (self.fin as u64) << (8 * (self.ou % 8));
            self.etat[(self.debit - 1) / 8] ^= 0x80 << 56;
            (self.presse, self.ou) = (true, self.debit);
        }
        for o in sortie {
            if self.ou == self.debit { melange(&mut self.etat); self.ou = 0; }
            *o = (self.etat[self.ou / 8] >> (8 * (self.ou % 8))) as u8;
            self.ou += 1;
        }
    }

    pub fn rend<const N: usize>(mut self) -> [u8; N] {
        let mut s = [0; N];
        self.presse(&mut s);
        s
    }
}

pub fn sha3_256(m: &[u8]) -> [u8; 32] { Eponge::neuve(136, 0x06).absorbe(m).rend() }
pub fn sha3_512(m: &[u8]) -> [u8; 64] { Eponge::neuve(72, 0x06).absorbe(m).rend() }

pub fn selftest() -> Result<(), &'static str> {
    let vide = [0xa7, 0xff, 0xc6, 0xf8, 0xbf, 0x1e, 0xd7, 0x66, 0x51, 0xc1, 0x47, 0x56, 0xa0, 0x61, 0xd6, 0x62,
        0xf5, 0x80, 0xff, 0x4d, 0xe4, 0x3b, 0x49, 0xfa, 0x82, 0xd8, 0x0a, 0x4b, 0x80, 0xf8, 0x43, 0x4a];
    if sha3_256(b"") == vide { Ok(()) } else { Err("SHA3-256 du vide") }
}
