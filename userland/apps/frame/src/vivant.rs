// SPDX-License-Identifier: GPL-3.0-only
//! De ce que `voit` reconnait a ce que `vivant.wgsl` anime. ENTREE : l'image a
//! l'ecran. SORTIE : deux masques au quart de l'ecran, aux contours de l'image,
//! l'horizon de l'eau et le soleil s'il y en a un.

use crate::voit::{self, Vision};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};

/// Taille des masques.
pub const ML: usize = 480;
pub const MH: usize = 270;
const POIDS: &str = "/usr/lib/frame/vision.bin";

#[derive(Clone)]
pub struct Regard {
    /// eau, chute, ciel, feuillage.
    pub lieux: Vec<u8>,
    /// sol, objets, proximite, 0.
    pub relief: Vec<u8>,
    pub horizon: f32,
    pub soleil: [f32; 2],
    pub eclat: f32,
    /// Couleur moyenne du ciel, ou du haut de l'image.
    pub ciel: [f32; 3],
}

/// Regarde l'image (`bgrx`, `l` x `h`) dans un fil a part : le fond n'attend pas.
pub fn regarde(bgrx: Vec<u8>, l: usize, h: usize) -> Receiver<Result<Regard, String>> {
    static VISION: OnceLock<Result<Vision, String>> = OnceLock::new();
    let (envoie, recoit) = channel();
    std::thread::spawn(move || {
        let vision = VISION.get_or_init(|| Vision::lit(std::env::var_os("BO_FOND_VISION").unwrap_or_else(|| POIDS.into()).as_ref()));
        let _ = envoie.send(vision.as_ref().map(|v| comprend(v, &bgrx, l, h)).map_err(Clone::clone));
    });
    recoit
}

/// Moyenne des pixels couverts, en RGB.
fn reduit(o: &[u8], l: usize, h: usize, vl: usize, vh: usize) -> Vec<u8> {
    let mut r = Vec::with_capacity(vl * vh * 3);
    for y in 0..vh {
        let (y0, y1) = (y * h / vh, ((y + 1) * h).div_ceil(vh).min(h));
        for x in 0..vl {
            let (x0, x1) = (x * l / vl, ((x + 1) * l).div_ceil(vl).min(l));
            let mut s = [0u32; 3];
            for v in y0..y1 { for p in o[(v * l + x0) * 4..(v * l + x1) * 4].as_chunks::<4>().0 { for c in 0..3 { s[c] += u32::from(p[2 - c]); } } }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            r.extend(s.map(|v| (v / n) as u8));
        }
    }
    r
}

/// Moyenne sur un carre de rayon `r`, en temps constant.
fn moyenne(v: &[f32], r: usize) -> Vec<f32> {
    let (l, h) = (ML, MH);
    let mut a = vec![0.0f32; l * h];
    for (v, a) in v.chunks_exact(l).zip(a.chunks_exact_mut(l)) {
        let mut s: f32 = v[..r].iter().sum();
        for x in 0..l {
            if x + r < l { s += v[x + r]; }
            if x > r { s -= v[x - r - 1]; }
            a[x] = s / ((x + r).min(l - 1) + 1 - x.saturating_sub(r)) as f32;
        }
    }
    let mut b = vec![0.0f32; l * h];
    let mut s = vec![0.0f32; l];
    for y in 0..r { for x in 0..l { s[x] += a[y * l + x]; } }
    for y in 0..h {
        for x in 0..l {
            if y + r < h { s[x] += a[(y + r) * l + x]; }
            if y > r { s[x] -= a[(y - r - 1) * l + x]; }
            b[y * l + x] = s[x] / ((y + r).min(h - 1) + 1 - y.saturating_sub(r)) as f32;
        }
    }
    b
}

/// Filtre guide : la carte grossiere prend les contours de l'image.
fn epouse(carte: &[f32], guide: &[f32], mg: &[f32], vg: &[f32]) -> Vec<f32> {
    const R: usize = 9;
    let large: Vec<f32> = (0..ML * MH).map(|i| {
        let (x, y) = ((((i % ML) as f32 + 0.5) * voit::L as f32 / ML as f32 - 0.5).clamp(0.0, (voit::L - 1) as f32),
            (((i / ML) as f32 + 0.5) * voit::H as f32 / MH as f32 - 0.5).clamp(0.0, (voit::H - 1) as f32));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1, fx, fy) = ((x0 + 1).min(voit::L - 1), (y0 + 1).min(voit::H - 1), x.fract(), y.fract());
        let v = |x: usize, y: usize| carte[y * voit::L + x];
        (v(x0, y0) * (1.0 - fx) + v(x1, y0) * fx) * (1.0 - fy) + (v(x0, y1) * (1.0 - fx) + v(x1, y1) * fx) * fy
    }).collect();
    let mp = moyenne(&large, R);
    let produit: Vec<f32> = guide.iter().zip(&large).map(|(g, p)| g * p).collect();
    let mgp = moyenne(&produit, R);
    let a: Vec<f32> = (0..ML * MH).map(|i| (mgp[i] - mg[i] * mp[i]) / (vg[i] + 0.0008)).collect();
    let b: Vec<f32> = (0..ML * MH).map(|i| mp[i] - a[i] * mg[i]).collect();
    let (a, b) = (moyenne(&a, R), moyenne(&b, R));
    (0..ML * MH).map(|i| { let v = ((a[i] * guide[i] + b[i] - 0.30) / 0.45).clamp(0.0, 1.0); v * v * (3.0 - 2.0 * v) }).collect()
}

/// Extremum sur un carre de rayon `r` : `f` est `f32::max` ou `f32::min`.
fn extremum(v: &[f32], r: usize, f: fn(f32, f32) -> f32) -> Vec<f32> {
    let passe = |v: &[f32], pas: usize, place: fn(usize) -> usize, bord: usize| -> Vec<f32> {
        (0..v.len()).map(|i| {
            let p = place(i);
            (i - p.min(r) * pas..=i + r.min(bord - 1 - p) * pas).step_by(pas).map(|j| v[j]).fold(v[i], f)
        }).collect()
    };
    passe(&passe(v, 1, |i| i % ML, ML), ML, |i| i / ML, MH)
}

/// Le ciel qui peut glisser : il ralentit jusqu'a s'arreter en approchant de ce qui
/// n'est pas lui, sinon les arbres et les mats se dedoublent. Le modele voit trop
/// gros pour un mat : on le reconnait a ce qu'il est sombre, net et etroit.
fn glisse(ciel: &[f32], guide: &[f32], creux: &[f32]) -> Vec<f32> {
    // Un quart de plus que la course de `vivant.wgsl` (0,017 de la largeur).
    const COURSE: f32 = 11.0;
    let ferme = extremum(&extremum(guide, 7, f32::max), 7, f32::min);
    let mut loin: Vec<f32> = (0..ML * MH).map(|i| if ciel[i] < 0.5 || (ferme[i] - creux[i]) > 0.20 * ferme[i] + 0.02 { 0.0 } else { COURSE }).collect();
    for i in 0..ML * MH {
        if i % ML > 0 { loin[i] = loin[i].min(loin[i - 1] + 1.0); }
        if i >= ML { loin[i] = loin[i].min(loin[i - ML] + 1.0); }
    }
    for i in (0..ML * MH).rev() {
        if i % ML + 1 < ML { loin[i] = loin[i].min(loin[i + 1] + 1.0); }
        if i + ML < ML * MH { loin[i] = loin[i].min(loin[i + ML] + 1.0); }
    }
    loin.iter().zip(ciel).map(|(d, c)| { let v = ((d - 1.0) / (COURSE - 1.0)).clamp(0.0, 1.0); c * v * v * (3.0 - 2.0 * v) }).collect()
}

fn comprend(vision: &Vision, bgrx: &[u8], l: usize, h: usize) -> Regard {
    let familles = vision.regarde(&reduit(bgrx, l, h, voit::LARGEUR, voit::HAUTEUR));
    let petite = reduit(bgrx, l, h, ML, MH);
    let guide: Vec<f32> = petite.as_chunks::<3>().0.iter().map(|p| (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.0).collect();
    let mg = moyenne(&guide, 9);
    let carres: Vec<f32> = guide.iter().map(|g| g * g).collect();
    let vg: Vec<f32> = moyenne(&carres, 9).iter().zip(&mg).map(|(a, m)| (a - m * m).max(0.0)).collect();
    let [eau, chute, ciel, feuilles, sol, objets] = familles.map(|f| epouse(&f, &guide, &mg, &vg));

    // Le plus sombre de chaque case : un mat plus fin qu'elle y reste entier.
    let creux: Vec<f32> = (0..ML * MH).map(|i| {
        let (x, y) = (i % ML, i / ML);
        let mut m = 255.0f32;
        for v in y * h / MH..((y + 1) * h / MH).max(y * h / MH + 1).min(h) {
            for p in bgrx[(v * l + x * l / ML) * 4..(v * l + ((x + 1) * l / ML).max(x * l / ML + 1).min(l)) * 4].as_chunks::<4>().0 {
                m = m.min(0.2126 * f32::from(p[2]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[0]));
            }
        }
        m / 255.0
    }).collect();
    let glisse = glisse(&ciel, &guide, &creux);

    // L'horizon : le haut de l'eau, sinon du sol, sans les quelques points egares.
    let haut = |m: &[f32]| {
        let total: f32 = m.iter().sum();
        let mut s = 0.0;
        (total > 0.004 * (ML * MH) as f32).then(|| (0..MH).find(|y| { s += m[y * ML..][..ML].iter().sum::<f32>(); s > total * 0.02 }).unwrap_or(0) as f32 / MH as f32)
    };
    let horizon = haut(&eau).or_else(|| haut(&sol)).unwrap_or(0.5);

    // Le soleil : un point du ciel nettement plus clair que l'image, et petit.
    let douce = moyenne(&guide, 5);
    let (mut ou, mut pic) = (0, 0.0);
    for (i, v) in douce.iter().enumerate() { let v = v * (0.25 + 0.75 * ciel[i]); if v > pic { (ou, pic) = (i, v); } }
    let mut tri = guide.clone();
    let milieu = *tri.select_nth_unstable_by(ML * MH / 2, f32::total_cmp).1;
    // Du ciel clair ou de la brume n'est pas un soleil : il tranche sur ce qui l'entoure.
    let tranche = ((pic - moyenne(&guide, 40)[ou] - 0.10) * 7.0).clamp(0.0, 1.0);
    let vaste = douce.iter().zip(&ciel).filter(|(v, c)| **v > pic * 0.90 && **c > 0.3).count() as f32 / (ML * MH) as f32;
    let eclat = tranche * ((pic - milieu - 0.22) * 2.6).clamp(0.0, 1.0) * ((pic - 0.70) * 5.0).clamp(0.0, 1.0) * (1.0 - vaste / 0.10).clamp(0.0, 1.0);
    let soleil = [((ou % ML) as f32 + 0.5) / ML as f32, ((ou / ML) as f32 + 0.5) / MH as f32];

    let (mut couleur, mut n) = ([0.0f32; 3], 1e-3f32);
    for (i, p) in petite.as_chunks::<3>().0.iter().enumerate() {
        let w = ciel[i] + if i < ML * MH / 5 { 0.02 } else { 0.0 };
        for c in 0..3 { couleur[c] += f32::from(p[c]) / 255.0 * w; }
        n += w;
    }

    // Le proche : le ciel au loin, puis de plus en plus pres vers le bas.
    let bas = (0..MH).rev().find(|y| ciel[y * ML..][..ML].iter().sum::<f32>() > 0.06 * ML as f32).map_or(0.0, |y| y as f32 / MH as f32);
    let brut: Vec<f32> = (0..ML * MH).map(|i| {
        let y = (i / ML) as f32 / MH as f32;
        (1.0 - ciel[i]) * (0.30 + 0.70 * ((y - bas * 0.6) / (1.0 - bas * 0.6)).clamp(0.0, 1.0))
    }).collect();
    let pres = moyenne(&moyenne(&brut, 8), 8);

    let o = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Regard {
        lieux: (0..ML * MH).flat_map(|i| [o(eau[i]), o(chute[i]), o(glisse[i]), o(feuilles[i])]).collect(),
        relief: (0..ML * MH).flat_map(|i| [o(sol[i]), o(objets[i]), o(pres[i]), 0]).collect(),
        horizon, soleil, eclat, ciel: couleur.map(|c| c / n),
    }
}
