// SPDX-License-Identifier: MIT OR Apache-2.0
//! Codeur SBC (BOUCHAUD_BT_SBC_V1), le codec que toute enceinte A2DP accepte.
//! Reference : A2DP 1.3, annexe B. Une seule forme : 48 kHz, stereo jointe,
//! 16 blocs, 8 sous-bandes, allocation « loudness ». Virgule fixe. PUR.

extern crate alloc;
use alloc::vec::Vec;

pub const BLOCS: usize = 16;
pub const BANDES: usize = 8;
/// Trames stereo consommees par trame SBC.
pub const TRAMES: usize = BLOCS * BANDES;

/// Premiere moitie du filtre prototype (symetrique autour de 40), x 1e10.
const PROTO: [i64; 41] = [
    0, 1565754, 3432564, 5546202, 8239195, 11399251, 14764017, 17837173, 20118254, 21037199, 19945455, 16165628, 9021545,
    -1788054, -16497310, -34971745, -56594947, -80294116, -104584443, -127472335, -146525263, -159045603, -162208471,
    -153184106, -129371806, -88575754, -29240844, 49157802, 146404076, 261098752, 390751381, 531873032, 679989431,
    829847578, 975753918, 1111966890, 1232645480, 1332644150, 1407535050, 1453898470, 1469550680,
];

/// cos(n * pi / 16), n de 0 a 8, x 2^20.
const COS: [i64; 9] = [1048576, 1028428, 968758, 871859, 741455, 582558, 401273, 204567, 0];

/// Bits de fraction gardes dans les sous-bandes.
const FRACTION: u32 = 8;
const DECALAGE_48K: [i32; BANDES] = [-4, 0, 0, 0, 0, 0, 1, 2];

fn cosinus(n: i32) -> i64 {
    let n = n.rem_euclid(32) as usize;
    let n = if n > 16 { 32 - n } else { n };
    if n <= 8 { COS[n] } else { -COS[16 - n] }
}

pub fn longueur(bitpool: u8) -> usize { 12 + (BANDES + BLOCS * bitpool as usize).div_ceil(8) }

pub struct Codeur {
    bitpool: u8,
    fenetre: [i64; 80],
    matrice: [[i64; 16]; BANDES],
    passe: [[i32; 80]; 2],
}

struct Bits { octets: Vec<u8>, libres: u32 }

impl Bits {
    fn pose(&mut self, valeur: u32, n: u32) {
        for i in (0..n).rev() {
            if self.libres == 0 { self.octets.push(0); self.libres = 8; }
            self.libres -= 1;
            if let Some(d) = self.octets.last_mut() { *d |= (((valeur >> i) & 1) as u8) << self.libres; }
        }
    }
}

fn crc(entete: [u8; 2], suite: &[u8]) -> u8 {
    entete.iter().chain(suite).fold(0x0F, |mut c: u8, o| {
        c ^= o;
        for _ in 0..8 { c = if c & 0x80 != 0 { (c << 1) ^ 0x1D } else { c << 1 }; }
        c
    })
}

/// Le plus petit facteur `f` tel que toute valeur soit sous 2^(f+1).
fn facteur(valeurs: impl Iterator<Item = i32>) -> u32 {
    let max = valeurs.map(|v| v.unsigned_abs()).max().unwrap_or(0) >> FRACTION;
    (32 - max.leading_zeros()).saturating_sub(1).min(15)
}

/// Repartition des bits entre les sous-bandes des deux voies (B.4.2, B.4.3).
fn repartit(facteurs: &[[u32; BANDES]; 2], bitpool: i32) -> [[i32; BANDES]; 2] {
    let besoin = facteurs.map(|v| {
        let mut b = [0i32; BANDES];
        for s in 0..BANDES {
            let l = v[s] as i32 - DECALAGE_48K[s];
            b[s] = if v[s] == 0 { -5 } else if l > 0 { l / 2 } else { l };
        }
        b
    });
    let mut tranche = besoin.iter().flatten().copied().max().unwrap_or(0) + 1;
    let (mut compte, mut ajout) = (0, 0);
    loop {
        tranche -= 1;
        compte += ajout;
        ajout = besoin.iter().flatten().map(|&b| {
            if b > tranche + 1 && b < tranche + 16 { 1 } else if b == tranche + 1 { 2 } else { 0 }
        }).sum();
        if compte + ajout >= bitpool { break; }
    }
    if compte + ajout == bitpool { compte += ajout; tranche -= 1; }
    let mut bits = besoin.map(|v| v.map(|b| if b < tranche + 2 { 0 } else { (b - tranche).min(16) }));
    let ordre = (0..BANDES).flat_map(|s| [(0, s), (1, s)]);
    for (v, s) in ordre.clone() {
        if compte >= bitpool { break; }
        if (2..16).contains(&bits[v][s]) {
            bits[v][s] += 1;
            compte += 1;
        } else if besoin[v][s] == tranche + 1 && bitpool > compte + 1 {
            bits[v][s] = 2;
            compte += 2;
        }
    }
    for (v, s) in ordre {
        if compte >= bitpool { break; }
        if bits[v][s] < 16 { bits[v][s] += 1; compte += 1; }
    }
    bits
}

impl Codeur {
    pub fn new(bitpool: u8) -> Self {
        let mut fenetre = [0i64; 80];
        for (n, f) in fenetre.iter_mut().enumerate() {
            let p = PROTO[if n <= 40 { n } else { 80 - n }];
            // x 2^30, le signe alterne tous les seize coefficients.
            let p = ((p as i128 * (1i128 << 30)) / 10_000_000_000) as i64;
            *f = if (n / 16) % 2 == 0 { p } else { -p };
        }
        let mut matrice = [[0i64; 16]; BANDES];
        for (i, ligne) in matrice.iter_mut().enumerate() {
            for (k, m) in ligne.iter_mut().enumerate() { *m = cosinus((2 * i as i32 + 1) * (k as i32 - 4)); }
        }
        Codeur { bitpool, fenetre, matrice, passe: [[0; 80]; 2] }
    }

    fn analyse(&mut self, voie: usize, neufs: [i32; BANDES]) -> [i32; BANDES] {
        let x = &mut self.passe[voie];
        x.copy_within(0..80 - BANDES, BANDES);
        for (i, n) in neufs.iter().enumerate() { x[BANDES - 1 - i] = *n; }
        let mut y = [0i64; 16];
        for (n, (f, e)) in self.fenetre.iter().zip(x.iter()).enumerate() { y[n % 16] += f * *e as i64; }
        let mut s = [0i32; BANDES];
        for (s, m) in s.iter_mut().zip(&self.matrice) {
            let somme: i64 = m.iter().zip(&y).map(|(m, y)| m * (y >> 14)).sum();
            *s = (somme >> (20 + 16 - FRACTION)) as i32;
        }
        s
    }

    /// Code `TRAMES` trames stereo entrelacees (le manque est du silence) et
    /// ajoute la trame SBC a `sortie`.
    pub fn code(&mut self, pcm: &[i16], sortie: &mut Vec<u8>) {
        let mut bandes = [[[0i32; BANDES]; BLOCS]; 2];
        for b in 0..BLOCS {
            for v in 0..2 {
                let mut neufs = [0i32; BANDES];
                for (i, n) in neufs.iter_mut().enumerate() {
                    *n = pcm.get((b * BANDES + i) * 2 + v).copied().unwrap_or(0) as i32;
                }
                bandes[v][b] = self.analyse(v, neufs);
            }
        }
        let mut facteurs = [[0u32; BANDES]; 2];
        let mut jointes = 0u8;
        for s in 0..BANDES {
            let f = [0, 1].map(|v: usize| facteur(bandes[v].iter().map(|b| b[s])));
            let m = facteur((0..BLOCS).map(|b| (bandes[0][b][s] + bandes[1][b][s]) / 2));
            let c = facteur((0..BLOCS).map(|b| (bandes[0][b][s] - bandes[1][b][s]) / 2));
            if s + 1 < BANDES && (1u32 << m) + (1 << c) < (1 << f[0]) + (1 << f[1]) {
                jointes |= 0x80 >> s;
                for b in 0..BLOCS {
                    let (g, d) = (bandes[0][b][s], bandes[1][b][s]);
                    bandes[0][b][s] = (g + d) / 2;
                    bandes[1][b][s] = (g - d) / 2;
                }
                facteurs[0][s] = m;
                facteurs[1][s] = c;
            } else {
                facteurs[0][s] = f[0];
                facteurs[1][s] = f[1];
            }
        }
        let bits = repartit(&facteurs, self.bitpool as i32);
        // 48 kHz, 16 blocs, stereo jointe, loudness, 8 sous-bandes.
        let entete = [0xFD, self.bitpool];
        let mut w = Bits { octets: Vec::with_capacity(longueur(self.bitpool)), libres: 0 };
        w.pose(jointes as u32, 8);
        for f in facteurs.iter().flatten() { w.pose(*f, 4); }
        let controle = crc(entete, &w.octets);
        for b in 0..BLOCS {
            for v in 0..2 {
                for s in 0..BANDES {
                    let n = bits[v][s] as u32;
                    if n == 0 { continue; }
                    let niveaux = (1i64 << n) - 1;
                    let demi = facteurs[v][s] + 1 + FRACTION;
                    let q = ((bandes[v][b][s] as i64 + (1i64 << demi)) * niveaux) >> (demi + 1);
                    w.pose(q.clamp(0, niveaux - 1) as u32, n);
                }
            }
        }
        sortie.extend_from_slice(&[0x9C, entete[0], entete[1], controle]);
        sortie.extend_from_slice(&w.octets);
    }
}
