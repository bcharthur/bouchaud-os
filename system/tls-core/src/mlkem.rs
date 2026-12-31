//! ML-KEM-768 (FIPS 203) : un secret partage qu'un ordinateur quantique ne
//! retrouve pas dans une conversation enregistree aujourd'hui.
//!
//! Jamais seul : le handshake TLS l'ajoute a X25519 (groupe X25519MLKEM768), et il
//! faut casser les deux. Aucune branche, aucun indice de table ni aucune division
//! ne depend d'un secret. Verifie contre les vecteurs du NIST et OpenSSL
//! (`tools/crypto/test_mlkem.rs`, `system/tls-core/tests/session.rs`).

use super::sha3::{sha3_256, sha3_512, Eponge};

const Q: u32 = 3329;
const K: usize = 3;
pub const EK: usize = 384 * K + 32;
pub const DK: usize = 768 * K + 96;
pub const CT: usize = 32 * (10 * K + 4);

type Poly = [u16; 256];
type Vecteur = [Poly; K];

/// `x` mod Q, pour `x` < 2^24.
const fn reduit(x: u32) -> u16 {
    let r = x - ((x as u64 * 5039) >> 24) as u32 * Q;
    let r = r.wrapping_sub(Q);
    r.wrapping_add((r >> 31).wrapping_neg() & Q) as u16
}
const fn fois(a: u16, b: u16) -> u16 { reduit(a as u32 * b as u32) }
const fn plus(a: u16, b: u16) -> u16 { reduit(a as u32 + b as u32) }
const fn moins(a: u16, b: u16) -> u16 { reduit(a as u32 + Q - b as u32) }

/// 17^BitRev7(i).
const ZETAS: [u16; 128] = {
    let mut z = [1u16; 128];
    let mut i = 0;
    while i < 128 {
        let mut n = (i as u8).reverse_bits() >> 1;
        while n > 0 { z[i] = fois(z[i], 17); n -= 1; }
        i += 1;
    }
    z
};

fn ntt(f: &mut Poly) {
    let (mut i, mut pas) = (1, 128);
    while pas >= 2 {
        for debut in (0..256).step_by(2 * pas) {
            for j in debut..debut + pas {
                let t = fois(ZETAS[i], f[j + pas]);
                f[j + pas] = moins(f[j], t);
                f[j] = plus(f[j], t);
            }
            i += 1;
        }
        pas /= 2;
    }
}

fn ntt_inverse(f: &mut Poly) {
    let (mut i, mut pas) = (127, 2);
    while pas <= 128 {
        for debut in (0..256).step_by(2 * pas) {
            for j in debut..debut + pas {
                let t = f[j];
                f[j] = plus(t, f[j + pas]);
                f[j + pas] = fois(ZETAS[i], moins(f[j + pas], t));
            }
            i -= 1;
        }
        pas *= 2;
    }
    for x in f { *x = fois(*x, 3303); }
}

/// `r += a * b`, dans le domaine transforme.
fn ajoute_produit(r: &mut Poly, a: &Poly, b: &Poly) {
    for i in 0..128 {
        let gamma = fois(fois(ZETAS[i], ZETAS[i]), 17);
        let (a0, a1, b0, b1) = (a[2 * i], a[2 * i + 1], b[2 * i], b[2 * i + 1]);
        r[2 * i] = plus(r[2 * i], plus(fois(a0, b0), fois(fois(a1, b1), gamma)));
        r[2 * i + 1] = plus(r[2 * i + 1], plus(fois(a0, b1), fois(a1, b0)));
    }
}

fn somme(r: &mut Poly, a: &Poly) { for (x, y) in r.iter_mut().zip(a) { *x = plus(*x, *y); } }

/// La case (i, j) de la matrice publique. Rien de secret : le rejet peut brancher.
fn case(rho: &[u8], i: usize, j: usize) -> Poly {
    let mut e = Eponge::shake128().absorbe(rho).absorbe(&[j as u8, i as u8]);
    let (mut p, mut n) = ([0; 256], 0);
    while n < 256 {
        let mut o = [0; 3];
        e.presse(&mut o);
        for d in [o[0] as u16 | (o[1] as u16 & 15) << 8, o[1] as u16 >> 4 | (o[2] as u16) << 4] {
            if (d as u32) < Q && n < 256 { p[n] = d; n += 1; }
        }
    }
    p
}

/// Un petit polynome secret (loi binomiale, eta = 2).
fn petit(graine: &[u8], n: usize) -> Poly {
    let o: [u8; 128] = Eponge::shake256().absorbe(graine).absorbe(&[n as u8]).rend();
    core::array::from_fn(|i| {
        let q = (o[i / 2] >> (4 * (i % 2))) as u16;
        moins((q & 1) + (q >> 1 & 1), (q >> 2 & 1) + (q >> 3 & 1))
    })
}

fn range(p: &Poly, bits: usize, sortie: &mut [u8]) {
    sortie.fill(0);
    for (i, &x) in p.iter().enumerate() {
        for b in 0..bits { sortie[(i * bits + b) / 8] |= ((x >> b & 1) as u8) << ((i * bits + b) % 8); }
    }
}
fn lit(o: &[u8], bits: usize) -> Poly {
    core::array::from_fn(|i| (0..bits).map(|b| ((o[(i * bits + b) / 8] >> ((i * bits + b) % 8) & 1) as u16) << b).sum())
}

/// round(x * 2^bits / Q) mod 2^bits, sans division : elle prendrait un temps qui
/// depend du secret.
fn serre(x: u16, bits: usize) -> u16 {
    ((((x as u64) << bits) + Q as u64 / 2) * ((1 << 36) / Q as u64 + 1) >> 36) as u16 & ((1 << bits) - 1)
}
fn desserre(x: u16, bits: usize) -> u16 { ((x as u32 * Q + (1 << (bits - 1))) >> bits) as u16 }

fn par_case(f: impl FnMut(usize) -> Poly) -> Vecteur { core::array::from_fn(f) }

/// La paire de cles tiree de (d, z) : cle a envoyer, cle a garder.
pub fn cles(d: &[u8; 32], z: &[u8; 32]) -> ([u8; EK], [u8; DK]) {
    let mut graine = [K as u8; 33];
    graine[..32].copy_from_slice(d);
    let g = sha3_512(&graine);
    let (rho, sigma) = g.split_at(32);
    let s = par_case(|i| { let mut p = petit(sigma, i); ntt(&mut p); p });
    let (mut ek, mut dk) = ([0; EK], [0; DK]);
    for i in 0..K {
        let mut t = petit(sigma, K + i);
        ntt(&mut t);
        for j in 0..K { ajoute_produit(&mut t, &case(rho, i, j), &s[j]); }
        range(&t, 12, &mut ek[384 * i..384 * (i + 1)]);
        range(&s[i], 12, &mut dk[384 * i..384 * (i + 1)]);
    }
    ek[384 * K..].copy_from_slice(rho);
    dk[384 * K..384 * K + EK].copy_from_slice(&ek);
    dk[DK - 64..DK - 32].copy_from_slice(&sha3_256(&ek));
    dk[DK - 32..].copy_from_slice(z);
    (ek, dk)
}

fn chiffre(ek: &[u8], m: &[u8], alea: &[u8]) -> [u8; CT] {
    let rho = &ek[384 * K..];
    let y = par_case(|i| { let mut p = petit(alea, i); ntt(&mut p); p });
    let mut c = [0; CT];
    for i in 0..K {
        let mut u = [0; 256];
        for j in 0..K { ajoute_produit(&mut u, &case(rho, j, i), &y[j]); }
        ntt_inverse(&mut u);
        somme(&mut u, &petit(alea, K + i));
        range(&u.map(|x| serre(x, 10)), 10, &mut c[320 * i..320 * (i + 1)]);
    }
    let mut v = [0; 256];
    for i in 0..K { ajoute_produit(&mut v, &lit(&ek[384 * i..], 12).map(|x| reduit(x as u32)), &y[i]); }
    ntt_inverse(&mut v);
    somme(&mut v, &petit(alea, 2 * K));
    somme(&mut v, &lit(m, 1).map(|x| desserre(x, 1)));
    range(&v.map(|x| serre(x, 4)), 4, &mut c[320 * K..]);
    c
}

/// Cote serveur : (secret, ce qui le porte). `None` : cle mal formee.
pub fn enferme(ek: &[u8; EK], m: &[u8; 32]) -> Option<([u8; 32], [u8; CT])> {
    if (0..K).any(|i| lit(&ek[384 * i..], 12).iter().any(|&x| x as u32 >= Q)) { return None; }
    let g: [u8; 64] = { let mut o = [0; 64]; o[..32].copy_from_slice(m); o[32..].copy_from_slice(&sha3_256(ek)); sha3_512(&o) };
    Some((core::array::from_fn(|i| g[i]), chiffre(ek, m, &g[32..])))
}

/// Le secret que `c` porte. Un `c` truque donne un secret sans rapport, sans le
/// dire : la suite de la conversation echoue.
pub fn ouvre(dk: &[u8; DK], c: &[u8; CT]) -> [u8; 32] {
    let (ek, h, z) = (&dk[384 * K..384 * K + EK], &dk[DK - 64..DK - 32], &dk[DK - 32..]);
    let mut w = [0; 256];
    for i in 0..K {
        let mut u = lit(&c[320 * i..], 10).map(|x| desserre(x, 10));
        ntt(&mut u);
        ajoute_produit(&mut w, &lit(&dk[384 * i..], 12), &u);
    }
    ntt_inverse(&mut w);
    let v = lit(&c[320 * K..], 4).map(|x| desserre(x, 4));
    let mut m = [0; 64];
    range(&core::array::from_fn(|i| serre(moins(v[i], w[i]), 1)), 1, &mut m[..32]);
    m[32..].copy_from_slice(h);
    let g = sha3_512(&m);
    let refait = chiffre(ek, &m[..32], &g[32..]);
    let secours: [u8; 32] = Eponge::shake256().absorbe(z).absorbe(c).rend();
    let ecart = refait.iter().zip(c).fold(0u8, |e, (a, b)| e | (a ^ b));
    // 0xff si egal, 0 sinon, sans brancher.
    let egal = core::hint::black_box(((ecart as u16).wrapping_sub(1) >> 8) as u8);
    core::array::from_fn(|i| (g[i] & egal) | (secours[i] & !egal))
}

pub fn selftest() -> Result<(), &'static str> {
    let (ek, dk) = cles(&[1; 32], &[2; 32]);
    let (secret, mut c) = enferme(&ek, &[3; 32]).ok_or("ML-KEM : sa propre cle refusee")?;
    if ouvre(&dk, &c) != secret { return Err("ML-KEM : secrets differents"); }
    c[0] ^= 1;
    if ouvre(&dk, &c) == secret { return Err("ML-KEM : message truque accepte"); }
    Ok(())
}
