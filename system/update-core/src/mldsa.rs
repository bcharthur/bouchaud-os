//! ML-DSA-65 (FIPS 204), verification seule : une signature qu'un ordinateur
//! quantique ne sait pas contrefaire, a cote d'Ed25519 (BOUCHAUD_POST_QUANTIQUE_V1).
//! Rien ici n'est secret. Vecteurs du NIST : `tools/crypto/test_mldsa.rs`.

use crate::sha3::Eponge;

const Q: i64 = 8_380_417;
const K: usize = 6;
const L: usize = 5;
const GAMMA1: i64 = 1 << 19;
const GAMMA2: i64 = (Q - 1) / 32;
const TAU: usize = 49;
const BETA: i64 = 4 * TAU as i64;
const OMEGA: usize = 55;
const DEFI: usize = 48;
pub const CLE: usize = 32 + 320 * K;
pub const SIGNATURE: usize = DEFI + 640 * L + OMEGA + K;

type Poly = [i32; 256];

/// 1753^BitRev8(i).
const ZETAS: [i32; 256] = {
    let mut z = [1i32; 256];
    let mut i = 0;
    while i < 256 {
        let mut n = (i as u8).reverse_bits();
        while n > 0 { z[i] = (z[i] as i64 * 1753 % Q) as i32; n -= 1; }
        i += 1;
    }
    z
};

fn mod_q(x: i64) -> i32 { x.rem_euclid(Q) as i32 }

fn ntt(w: &mut Poly) {
    let (mut k, mut pas) = (0, 128);
    while pas >= 1 {
        for debut in (0..256).step_by(2 * pas) {
            k += 1;
            for j in debut..debut + pas {
                let t = ZETAS[k] as i64 * w[j + pas] as i64 % Q;
                w[j + pas] = mod_q(w[j] as i64 - t);
                w[j] = mod_q(w[j] as i64 + t);
            }
        }
        pas /= 2;
    }
}

fn ntt_inverse(w: &mut Poly) {
    let (mut k, mut pas) = (256, 1);
    while pas < 256 {
        for debut in (0..256).step_by(2 * pas) {
            k -= 1;
            for j in debut..debut + pas {
                let t = w[j] as i64;
                w[j] = mod_q(t + w[j + pas] as i64);
                w[j + pas] = mod_q(-(ZETAS[k] as i64) * (t - w[j + pas] as i64));
            }
        }
        pas *= 2;
    }
    for x in w { *x = mod_q(*x as i64 * 8_347_681); }
}

fn case(rho: &[u8], r: usize, s: usize) -> Poly {
    let mut e = Eponge::shake128().absorbe(rho).absorbe(&[s as u8, r as u8]);
    core::array::from_fn(|_| loop {
        let mut o = [0; 3];
        e.presse(&mut o);
        let z = o[0] as i32 | (o[1] as i32) << 8 | ((o[2] & 0x7f) as i32) << 16;
        if (z as i64) < Q { break z; }
    })
}

/// `TAU` coefficients a 1 ou -1, tires du defi.
fn boule(defi: &[u8]) -> Poly {
    let mut e = Eponge::shake256().absorbe(defi);
    let mut signes = [0; 8];
    e.presse(&mut signes);
    let signes = u64::from_le_bytes(signes);
    let mut c = [0; 256];
    for i in 256 - TAU..256 {
        let j = loop {
            let mut o = [0];
            e.presse(&mut o);
            if o[0] as usize <= i { break o[0] as usize; }
        };
        c[i] = c[j];
        c[j] = if signes >> (i + TAU - 256) & 1 == 1 { mod_q(-1) } else { 1 };
    }
    c
}

fn bits(o: &[u8], n: usize, i: usize) -> i64 {
    (0..n).map(|b| ((o[(i * n + b) / 8] >> ((i * n + b) % 8) & 1) as i64) << b).sum()
}

/// Les indices, sous leur seule forme permise : sinon une signature en ferait deux.
fn indices(y: &[u8]) -> Option<[[bool; 256]; K]> {
    let (mut h, mut n) = ([[false; 256]; K], 0);
    for i in 0..K {
        let fin = y[OMEGA + i] as usize;
        if fin < n || fin > OMEGA || !y[n..fin].windows(2).all(|p| p[0] < p[1]) { return None; }
        for &j in &y[n..fin] { h[i][j as usize] = true; }
        n = fin;
    }
    y[n..OMEGA].iter().all(|&o| o == 0).then_some(h)
}

/// Les bits forts de `r`, corriges par l'indice.
fn forts(r: i32, indice: bool) -> u8 {
    let r = r as i64;
    let mut r0 = r % (2 * GAMMA2);
    if r0 > GAMMA2 { r0 -= 2 * GAMMA2; }
    let mut r1 = (r - r0) / (2 * GAMMA2);
    if r - r0 == Q - 1 { r1 = 0; r0 -= 1; }
    (if !indice { r1 } else if r0 > 0 { r1 + 1 } else { r1 - 1 }).rem_euclid(16) as u8
}

/// `contexte` : au plus 255 octets ; il separe les usages d'une meme cle.
pub fn verifie(cle: &[u8; CLE], contexte: &[u8], message: &[u8], signature: &[u8; SIGNATURE]) -> bool {
    if contexte.len() > 255 { return false; }
    let (rho, t1) = cle.split_at(32);
    let (defi, reste) = signature.split_at(DEFI);
    let Some(h) = indices(&reste[640 * L..]) else { return false };
    let mut z = [[0; 256]; L];
    for (p, o) in z.iter_mut().zip(reste.chunks(640)) {
        for i in 0..256 {
            let v = GAMMA1 - bits(o, 20, i);
            if v.abs() >= GAMMA1 - BETA { return false; }
            p[i] = mod_q(v);
        }
        ntt(p);
    }
    let tr: [u8; 64] = Eponge::shake256().absorbe(cle).rend();
    let mu: [u8; 64] = Eponge::shake256().absorbe(&tr).absorbe(&[0, contexte.len() as u8]).absorbe(contexte).absorbe(message).rend();
    let mut c = boule(defi);
    ntt(&mut c);
    let mut e = Eponge::shake256().absorbe(&mu);
    for r in 0..K {
        let mut w: Poly = core::array::from_fn(|i| (bits(&t1[320 * r..], 10, i) << 13) as i32);
        ntt(&mut w);
        for i in 0..256 { w[i] = mod_q(-(c[i] as i64) * w[i] as i64); }
        for s in 0..L {
            let a = case(rho, r, s);
            for i in 0..256 { w[i] = mod_q(w[i] as i64 + a[i] as i64 * z[s][i] as i64); }
        }
        ntt_inverse(&mut w);
        let o: [u8; 128] = core::array::from_fn(|i| forts(w[2 * i], h[r][2 * i]) | forts(w[2 * i + 1], h[r][2 * i + 1]) << 4);
        e = e.absorbe(&o);
    }
    e.rend::<DEFI>() == defi
}
