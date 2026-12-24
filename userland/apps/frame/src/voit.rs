// SPDX-License-Identifier: GPL-3.0-only
//! Ce que montre une image : eau, ciel, sol, feuillage... EfficientViT-Seg B1
//! (Apache-2.0), 150 classes d'ADE20K, calcule ici meme ; rien ne sort de la
//! machine. ENTREE : des pixels RGB de `LARGEUR` x `HAUTEUR`. SORTIE : la
//! probabilite de chaque famille, au huitieme. `vision/exporte.py` range les poids.

use std::path::Path;

pub const LARGEUR: usize = 768;
pub const HAUTEUR: usize = 448;
pub const L: usize = LARGEUR / 8;
pub const H: usize = HAUTEUR / 8;
const FILS: usize = 4;

/// Les familles qui bougent, chacune par ses classes d'ADE20K.
pub const FAMILLES: [&[usize]; 6] = [
    &[21, 26, 60, 109, 128], // eau, mer, riviere, piscine, lac
    &[113, 104],             // chute, fontaine
    &[2],                    // ciel
    &[4, 9, 17, 66, 72],     // arbre, herbe, plante, fleur, palmier
    &[6, 11, 52, 3, 54],     // route, trottoir, chemin, sol, piste
    &[12, 20, 83, 80, 76, 103, 127], // personne, voiture, camion, bus, bateaux, velo
];

struct Couche { sortie: usize, entree: usize, k: usize, w: Vec<f32>, b: Vec<f32> }
struct Carte { c: usize, h: usize, l: usize, v: Vec<f32> }

pub struct Vision { couches: Vec<Couche> }

/// Les couches, dans l'ordre du fichier.
struct Suite<'a>(std::slice::Iter<'a, Couche>);

impl Vision {
    pub fn lit(chemin: &Path) -> Result<Self, String> {
        let o = std::fs::read(chemin).map_err(|e| e.to_string())?;
        let mut r = o.strip_prefix(b"BOVISION1\0\0\0").ok_or("poids inconnus")?;
        let mut couches = Vec::new();
        fn prend<'a>(r: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> { let (a, b) = r.split_at_checked(n).ok_or("poids tronques")?; *r = b; Ok(a) }
        let mots = |o: &[u8]| -> Vec<f32> { o.as_chunks::<4>().0.iter().map(|q| f32::from_le_bytes(*q)).collect() };
        while !r.is_empty() {
            let e: Vec<usize> = prend(&mut r, 12)?.as_chunks::<4>().0.iter().map(|q| u32::from_le_bytes(*q) as usize).collect();
            let (sortie, entree, k) = (e[0], e[1], e[2]);
            if sortie > 4096 || entree > 4096 || k > 7 || sortie * entree * k == 0 { return Err("poids invalides".into()); }
            let (pas, b) = (mots(prend(&mut r, sortie * 4)?), mots(prend(&mut r, sortie * 4)?));
            let t = entree * k * k;
            let w = prend(&mut r, sortie * t)?.iter().enumerate().map(|(i, v)| f32::from(*v as i8) * pas[i / t]).collect();
            couches.push(Couche { sortie, entree, k, w, b });
        }
        if couches.len() != 86 { return Err(format!("{} couches", couches.len())); }
        Ok(Self { couches })
    }

    /// Les scores des 150 classes.
    fn scores(&self, rgb: &[u8]) -> Carte {
        let mut s = Suite(self.couches.iter());
        let n = LARGEUR * HAUTEUR;
        let mut x = Carte { c: 3, h: HAUTEUR, l: LARGEUR, v: vec![0.0; 3 * n] };
        for (i, p) in rgb.as_chunks::<3>().0.iter().enumerate() {
            for (c, (m, e)) in [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)].into_iter().enumerate() { x.v[c * n + i] = (f32::from(p[c]) / 255.0 - m) / e; }
        }
        x = s.conv(&x, 2, true);
        let y = s.conv(&x, 1, true);
        x = ajoute(x, &s.conv(&y, 1, false));
        let mut etages = Vec::new();
        for (e, d) in [2, 3, 4, 5].into_iter().enumerate() {
            x = s.mobile(&x, 2);
            for _ in 1..d {
                if e > 1 { let y = s.attention(&x); x = ajoute(x, &y); }
                let y = s.mobile(&x, 1); x = ajoute(x, &y);
            }
            etages.push(x);
            x = Carte { c: 0, h: 0, l: 0, v: Vec::new() };
            if e < 3 { let f = &etages[e]; x = Carte { c: f.c, h: f.h, l: f.l, v: f.v.clone() }; }
        }
        let a = agrandit(&s.conv(&etages[3], 1, false), 4);
        let b = agrandit(&s.conv(&etages[2], 1, false), 2);
        x = ajoute(ajoute(a, &b), &s.conv(&etages[1], 1, false));
        for _ in 0..3 { let y = s.mobile(&x, 1); x = ajoute(x, &y); }
        s.conv(&x, 1, false)
    }

    /// Une carte `L` x `H` par famille, entre 0 et 1.
    pub fn regarde(&self, rgb: &[u8]) -> [Vec<f32>; 6] {
        assert_eq!(rgb.len(), LARGEUR * HAUTEUR * 3);
        let s = self.scores(rgb);
        let n = L * H;
        let mut familles = [const { Vec::new() }; 6];
        for f in &mut familles { *f = vec![0.0; n]; }
        for i in 0..n {
            let haut = (0..s.c).map(|c| s.v[c * n + i]).fold(f32::MIN, f32::max);
            let p: Vec<f32> = (0..s.c).map(|c| (s.v[c * n + i] - haut).exp()).collect();
            let t: f32 = p.iter().sum();
            for (f, ids) in familles.iter_mut().zip(FAMILLES) { f[i] = ids.iter().map(|&c| p[c]).sum::<f32>() / t; }
        }
        familles
    }
}

impl Suite<'_> {
    fn conv(&mut self, x: &Carte, pas: usize, active: bool) -> Carte {
        let c = self.0.next().expect("nombre de couches verifie a la lecture");
        let (h, l) = (x.h.div_ceil(pas), x.l.div_ceil(pas));
        let mut v = vec![0.0f32; c.sortie * h * l];
        let part = c.sortie.div_ceil(FILS).next_multiple_of(4);
        std::thread::scope(|s| for (n, v) in v.chunks_mut(part * h * l).enumerate() {
            s.spawn(move || {
                let de = n * part;
                if c.k == 1 && c.entree == x.c { ponctuelle(x, c, de, v); } else { voisine(x, c, de, pas, (h, l), v); }
                if active { for a in v { *a *= (*a + 3.0).clamp(0.0, 6.0) * (1.0 / 6.0); } }
            });
        });
        Carte { c: c.sortie, h, l, v }
    }

    fn mobile(&mut self, x: &Carte, pas: usize) -> Carte {
        let y = self.conv(x, 1, true);
        let y = self.conv(&y, pas, true);
        self.conv(&y, 1, false)
    }

    /// Attention lineaire : seize dimensions par tete, deux echelles.
    fn attention(&mut self, x: &Carte) -> Carte {
        const D: usize = 16;
        let q = self.conv(x, 1, false);
        let y = self.conv(&q, 1, false);
        let mut tout = self.conv(&y, 1, false).v;
        let n = x.h * x.l;
        let tetes = q.c / (3 * D);
        let mut source = q.v;
        source.append(&mut tout);
        let mut v = vec![0.0f32; 2 * tetes * D * n];
        std::thread::scope(|s| for (de, sortie) in source.chunks((2 * tetes).div_ceil(FILS) * 3 * D * n).zip(v.chunks_mut((2 * tetes).div_ceil(FILS) * D * n)) {
            s.spawn(move || for (de, sortie) in de.chunks_exact(3 * D * n).zip(sortie.chunks_exact_mut(D * n)) {
                let plan = |g: usize, d: usize| &de[(g * D + d) * n..][..n];
                // v x k, et une ligne de uns pour normer.
                let mut m = [[0.0f32; D]; D + 1];
                for k in 0..D {
                    let cle = plan(1, k);
                    for (i, ligne) in m.iter_mut().enumerate() {
                        ligne[k] = if i < D { plan(2, i).iter().zip(cle).map(|(a, b)| a * b.max(0.0)).sum() } else { cle.iter().map(|b| b.max(0.0)).sum() };
                    }
                }
                let mut norme = vec![1e-15f32; n];
                for k in 0..D { for (a, q) in norme.iter_mut().zip(plan(0, k)) { *a += q.max(0.0) * m[D][k]; } }
                for (i, ligne) in sortie.chunks_exact_mut(n).enumerate() {
                    for k in 0..D { for (a, q) in ligne.iter_mut().zip(plan(0, k)) { *a += q.max(0.0) * m[i][k]; } }
                    for (a, d) in ligne.iter_mut().zip(&norme) { *a /= d; }
                }
            });
        });
        self.conv(&Carte { c: 2 * tetes * D, h: x.h, l: x.l, v }, 1, false)
    }
}

fn ajoute(mut a: Carte, b: &Carte) -> Carte {
    for (a, b) in a.v.iter_mut().zip(&b.v) { *a += b; }
    a
}

const BLOC: usize = 16;

/// Convolution 1 x 1 : seize points et quatre sorties a la fois.
fn ponctuelle(x: &Carte, c: &Couche, de: usize, v: &mut [f32]) {
    let n = x.h * x.l;
    let mut lot = vec![[0.0f32; BLOC]; x.c];
    #[cfg(target_arch = "x86_64")]
    let vite = std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma");
    for p in (0..n).step_by(BLOC) {
        let m = BLOC.min(n - p);
        for (i, l) in lot.iter_mut().enumerate() { l[..m].copy_from_slice(&x.v[i * n + p..][..m]); }
        for (j, quatre) in v.chunks_mut(4 * n).enumerate() {
            let s = de + 4 * j;
            let combien = quatre.len() / n;
            let w = |k: usize| &c.w[(s + k.min(combien - 1)) * x.c..][..x.c];
            let w = [w(0), w(1), w(2), w(3)];
            let mut a = [[0.0f32; BLOC]; 4];
            #[cfg(target_arch = "x86_64")]
            // SAFETY : AVX2 et FMA verifies ci-dessus.
            if vite { unsafe { cumule_avx2(&lot, w, &mut a) } } else { cumule(&lot, w, &mut a) }
            #[cfg(not(target_arch = "x86_64"))]
            cumule(&lot, w, &mut a);
            for (k, a) in a.iter().enumerate().take(combien) {
                for (r, a) in quatre[k * n + p..][..m].iter_mut().zip(a) { *r = a + c.b[s + k]; }
            }
        }
    }
}

#[inline(always)]
fn cumule(lot: &[[f32; BLOC]], w: [&[f32]; 4], a: &mut [[f32; BLOC]; 4]) {
    for (i, l) in lot.iter().enumerate() {
        for (a, w) in a.iter_mut().zip(w) { let w = w[i]; for (a, l) in a.iter_mut().zip(l) { *a = l.mul_add(w, *a); } }
    }
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn cumule_avx2(lot: &[[f32; BLOC]], w: [&[f32]; 4], a: &mut [[f32; BLOC]; 4]) { cumule(lot, w, a); }

/// Convolution a voisinage ou par groupes, bords a zero.
fn voisine(x: &Carte, c: &Couche, de: usize, pas: usize, (h, l): (usize, usize), v: &mut [f32]) {
    let b = c.k / 2;
    let (hb, lb) = (x.h + 2 * b, x.l + 2 * b);
    let par_groupe = c.sortie / (x.c / c.entree);
    let mut borde = vec![0.0f32; hb * lb];
    for (j, plan) in v.chunks_exact_mut(h * l).enumerate() {
        let s = de + j;
        plan.fill(c.b[s]);
        for e in 0..c.entree {
            let source = &x.v[(s / par_groupe * c.entree + e) * x.h * x.l..][..x.h * x.l];
            for (y, r) in source.chunks_exact(x.l).enumerate() { borde[(y + b) * lb + b..][..x.l].copy_from_slice(r); }
            for ky in 0..c.k { for kx in 0..c.k {
                let w = c.w[((s * c.entree + e) * c.k + ky) * c.k + kx];
                for (y, r) in plan.chunks_exact_mut(l).enumerate() {
                    let d = &borde[(y * pas + ky) * lb + kx..][..(l - 1) * pas + 1];
                    if pas == 1 { for (r, d) in r.iter_mut().zip(d) { *r += d * w; } }
                    else { for (r, d) in r.iter_mut().zip(d.iter().step_by(pas)) { *r += d * w; } }
                }
            } }
        }
    }
}

/// Bicubique, comme celui de l'apprentissage.
fn agrandit(x: &Carte, f: usize) -> Carte {
    let poids = |n: usize| -> Vec<([usize; 4], [f32; 4])> {
        (0..n * f).map(|i| {
            let p = (i as f32 + 0.5) / f as f32 - 0.5;
            let (b, t) = (p.floor(), p - p.floor());
            let g = |d: f32| { let d = d.abs(); if d <= 1.0 { (1.25 * d - 2.25) * d * d + 1.0 } else { ((-0.75 * d + 3.75) * d - 6.0) * d + 3.0 } };
            (std::array::from_fn(|k| (b as isize + k as isize - 1).clamp(0, n as isize - 1) as usize), std::array::from_fn(|k| g(t + 1.0 - k as f32)))
        }).collect()
    };
    let (px, py) = (poids(x.l), poids(x.h));
    let (h, l) = (x.h * f, x.l * f);
    let mut v = Vec::with_capacity(x.c * h * l);
    for plan in x.v.chunks_exact(x.h * x.l) {
        let large: Vec<f32> = plan.chunks_exact(x.l).flat_map(|r| px.iter().map(|(i, w)| (0..4).map(|k| r[i[k]] * w[k]).sum())).collect();
        for (i, w) in &py { v.extend((0..l).map(|c| (0..4).map(|k| large[i[k] * l + c] * w[k]).sum::<f32>())); }
    }
    Carte { c: x.c, h, l, v }
}
