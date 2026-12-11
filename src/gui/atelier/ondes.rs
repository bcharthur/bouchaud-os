//! « Ondes » : le fond procedural d'Atelier 2, PUR
//! (BOUCHAUD_ATELIER2_FOND_PROCEDURAL_V1).
//!
//! Ni framebuffer ni noyau : alloc, vibe-gfx et `toile`. Le cache, la recopie
//! sous la decoupe et le journal sont dans `fond`. Voir l'en-tete de `fond`
//! pour les trois etapes du rendu.

extern crate alloc;

use alloc::vec::Vec;
use super::theme::Apparence;
use super::toile::{couleur, floute, gfx, sinus_tour};

/// Le fond de l'apparence `apparence` a `largeur` x `hauteur`, en
/// `0x00RRGGBB`, et le nom de sa variante.
pub fn genere(largeur: usize, hauteur: usize, apparence: Apparence) -> (Vec<u32>, &'static str) {
    let s = scene(apparence);
    (rend(largeur, hauteur, s), s.nom)
}

// ─── La scene, en coordonnees normalisees (0..1) ──────────────────────────

/// Un halo : centre, rayon (en fraction de la hauteur), couleur, opacite.
#[derive(Clone, Copy)]
struct Halo {
    x: f32,
    y: f32,
    r: f32,
    rgb: u32,
    a: u8,
}

/// Un ruban : deux ondes (haut et bas) autour d'une ligne mediane.
#[derive(Clone, Copy)]
struct Ruban {
    /// Ordonnee mediane, en fraction de la hauteur.
    centre: f32,
    /// Epaisseur au repos, en fraction de la hauteur.
    epaisseur: f32,
    /// Amplitude et frequence (ondes par largeur) du bord haut.
    amplitude: f32,
    frequence: f32,
    phase: f32,
    /// Le bord bas ondule autrement : le ruban se tord.
    torsion: f32,
    /// Montee de gauche a droite, en fraction de la hauteur (negatif : monte).
    pente: f32,
    rgb: u32,
    a: u8,
    /// Filet de lumiere le long du bord haut (opacite 0 : aucun).
    filet: u8,
}

#[derive(Clone, Copy)]
struct Scene {
    nom: &'static str,
    /// Degrade vertical : (position, couleur).
    degrade: [(f32, u32); 4],
    halos: [Halo; 4],
    rubans: [Ruban; 4],
    lumiere: u32,
}

const AUBE: Scene = Scene {
    nom: "ondes-aube",
    degrade: [(0.0, 0x3442a8), (0.40, 0x7a68dc), (0.76, 0xe09ad0), (1.0, 0xffc8aa)],
    halos: [
        Halo { x: 0.88, y: 0.08, r: 0.60, rgb: 0x5cc4ff, a: 0xd0 },
        Halo { x: 0.06, y: 0.98, r: 0.62, rgb: 0xffc28a, a: 0xe0 },
        Halo { x: 0.55, y: 0.45, r: 0.40, rgb: 0xf2e4ff, a: 0x70 },
        Halo { x: 0.14, y: 0.10, r: 0.45, rgb: 0x2b2a8c, a: 0x90 },
    ],
    rubans: [
        Ruban { centre: 0.62, epaisseur: 0.18, amplitude: 0.070, frequence: 0.80, phase: 0.10,
            torsion: 0.35, pente: -0.20, rgb: 0xffffff, a: 0x30, filet: 0x96 },
        Ruban { centre: 0.71, epaisseur: 0.10, amplitude: 0.080, frequence: 1.10, phase: 0.42,
            torsion: 0.22, pente: -0.16, rgb: 0xffd9ec, a: 0x40, filet: 0x78 },
        Ruban { centre: 0.86, epaisseur: 0.22, amplitude: 0.050, frequence: 0.70, phase: 0.63,
            torsion: 0.50, pente: -0.10, rgb: 0x3a2f96, a: 0x2c, filet: 0x00 },
        Ruban { centre: 0.52, epaisseur: 0.05, amplitude: 0.100, frequence: 0.55, phase: 0.85,
            torsion: 0.10, pente: -0.24, rgb: 0xffffff, a: 0x16, filet: 0x50 },
    ],
    lumiere: 0xffffff,
};

/// BOUCHAUD_ATELIER3_CREPUSCULE_V1 : soleil couchant sur la mer -- ciel bleu
/// profond, horizon orange, puis trois reliefs sombres au premier plan.
const NUIT: Scene = Scene {
    nom: "ondes-crepuscule",
    degrade: [(0.0, 0x1d2c52), (0.42, 0x8a6478), (0.68, 0xe8924c), (1.0, 0x1a1422)],
    halos: [
        Halo { x: 0.20, y: 0.62, r: 0.55, rgb: 0xffb347, a: 0xd8 },
        Halo { x: 0.86, y: 0.06, r: 0.62, rgb: 0x20407a, a: 0xb0 },
        Halo { x: 0.22, y: 0.60, r: 0.14, rgb: 0xffe9b0, a: 0xe8 },
        Halo { x: 0.72, y: 0.58, r: 0.40, rgb: 0xc0586a, a: 0x68 },
    ],
    rubans: [
        Ruban { centre: 0.76, epaisseur: 0.15, amplitude: 0.035, frequence: 1.30, phase: 0.18,
            torsion: 0.30, pente: -0.04, rgb: 0x5a2a30, a: 0xb0, filet: 0x60 },
        Ruban { centre: 0.87, epaisseur: 0.17, amplitude: 0.045, frequence: 0.95, phase: 0.55,
            torsion: 0.28, pente: -0.08, rgb: 0x2c1826, a: 0xd0, filet: 0x40 },
        Ruban { centre: 0.98, epaisseur: 0.22, amplitude: 0.040, frequence: 0.75, phase: 0.80,
            torsion: 0.40, pente: -0.06, rgb: 0x0c0a14, a: 0xe0, filet: 0x00 },
        Ruban { centre: 0.40, epaisseur: 0.04, amplitude: 0.060, frequence: 0.60, phase: 0.85,
            torsion: 0.10, pente: -0.14, rgb: 0xffd0a8, a: 0x20, filet: 0x38 },
    ],
    lumiere: 0xffd9a8,
};

const fn scene(apparence: Apparence) -> &'static Scene {
    match apparence {
        Apparence::Claire => &AUBE,
        Apparence::Sombre => &NUIT,
    }
}

// ─── Rendu ────────────────────────────────────────────────────────────────

fn rend(largeur: usize, hauteur: usize, s: &Scene) -> Vec<u32> {
    // 1. Champ de couleur basse resolution.
    let (bl, bh) = ((largeur / 16).max(16), (hauteur / 16).max(9));
    let mut champ = alloc::vec![0u32; bl * bh];
    if let Some(mut c) = gfx::Canvas::new(&mut champ, bl as i32, bh as i32, bl) {
        let bornes = gfx::Rect::new(0, 0, bl as i32, bh as i32);
        let arrets = s.degrade.map(|(t, rgb)| gfx::GradientStop::new(t, couleur(rgb, 255)));
        c.fill_gradient(bornes, &gfx::LinearGradient::vertical(bornes, &arrets));
        let hf = bh as f32;
        // Un halo est une pile d'ellipses concentriques de plus en plus
        // petites : l'opacite cumulee decroit du centre vers le bord, et le
        // flou n'a plus qu'a lisser les marches.
        const ANNEAUX: u32 = 8;
        for h in &s.halos {
            let a = (h.a as u32 / ANNEAUX).max(1) as u8;
            for k in 0..ANNEAUX {
                let f = 1.0 - k as f32 / ANNEAUX as f32;
                c.fill_ellipse(h.x * bl as f32, h.y * hf, h.r * hf * f * 1.25, h.r * hf * f,
                    couleur(h.rgb, a));
            }
        }
    }
    let rayon = (bh / 6).max(1);
    floute(&mut champ, bl, bh, rayon, 3);

    // 2. Demi-resolution : champ agrandi, puis rubans.
    let (dl, dh) = (largeur.div_ceil(2).max(1), hauteur.div_ceil(2).max(1));
    let mut demi = alloc::vec![0u32; dl * dh];
    {
        let Some(vue) = gfx::View::new(&champ, bl as i32, bh as i32, bl) else { return repli(largeur, hauteur) };
        let Some(mut c) = gfx::Canvas::new(&mut demi, dl as i32, dh as i32, dl) else { return repli(largeur, hauteur) };
        c.blit_scaled(&vue, vue.bounds(), gfx::Rect::new(0, 0, dl as i32, dh as i32), gfx::Filter::Bilinear);
        let mut r = gfx::Rasterizer::new();
        for ruban in &s.rubans {
            trace_ruban(&mut c, &mut r, ruban, dl as f32, dh as f32, s.lumiere);
        }
    }
    drop(champ);

    // 3. Pleine resolution, grain, alpha retire.
    let mut plein = alloc::vec![0u32; largeur * hauteur];
    {
        let Some(vue) = gfx::View::new(&demi, dl as i32, dh as i32, dl) else { return repli(largeur, hauteur) };
        let Some(mut c) = gfx::Canvas::new(&mut plein, largeur as i32, hauteur as i32, largeur) else { return repli(largeur, hauteur) };
        c.blit_scaled(&vue, vue.bounds(), gfx::Rect::new(0, 0, largeur as i32, hauteur as i32),
            gfx::Filter::Bilinear);
    }
    drop(demi);
    for y in 0..hauteur {
        let ligne = &mut plein[y * largeur..(y + 1) * largeur];
        for (x, p) in ligne.iter_mut().enumerate() {
            *p = grain(*p & 0x00ff_ffff, x as u32, y as u32);
        }
    }
    plein
}

/// Bruit ordonne d'un niveau (-1, 0, +1) par canal : invisible, mais il casse
/// les bandes qu'un degrade 8 bits dessine sur un grand ecran.
#[inline]
fn grain(rgb: u32, x: u32, y: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    let d = (h % 3) as i32 - 1;
    let c = |s: u32| (((rgb >> s) & 0xff) as i32 + d).clamp(0, 255) as u32;
    (c(16) << 16) | (c(8) << 8) | c(0)
}

/// Le bord haut d'un ruban a l'abscisse normalisee `t`.
fn bord_haut(r: &Ruban, t: f32) -> f32 {
    r.centre + r.pente * (t - 0.5) - r.epaisseur / 2.0 + r.amplitude * sinus_tour(r.frequence * t + r.phase)
}

/// Le bord bas : meme onde, dephasee par la torsion, amplitude reduite.
fn bord_bas(r: &Ruban, t: f32) -> f32 {
    r.centre + r.pente * (t - 0.5) + r.epaisseur / 2.0
        + r.amplitude * 0.7 * sinus_tour(r.frequence * t + r.phase + r.torsion)
}

fn trace_ruban(c: &mut gfx::Canvas<'_>, ras: &mut gfx::Rasterizer, r: &Ruban, l: f32, h: f32, lumiere: u32) {
    const PAS: usize = 64;
    let x = |i: usize| -l * 0.02 + l * 1.04 * i as f32 / PAS as f32;
    let t = |i: usize| i as f32 / PAS as f32;
    let mut corps = gfx::Path::new();
    corps.move_to(x(0), bord_haut(r, 0.0) * h);
    for i in 1..=PAS {
        corps.line_to(x(i), bord_haut(r, t(i)) * h);
    }
    for i in (0..=PAS).rev() {
        corps.line_to(x(i), bord_bas(r, t(i)) * h);
    }
    corps.close();
    ras.fill_path(c, &corps, &gfx::Transform::IDENTITY, couleur(r.rgb, r.a));
    if r.filet != 0 {
        let mut filet = gfx::Path::new();
        filet.move_to(x(0), bord_haut(r, 0.0) * h);
        for i in 1..=PAS {
            filet.line_to(x(i), bord_haut(r, t(i)) * h);
        }
        ras.stroke_path(c, &filet, &gfx::Transform::IDENTITY, 0.9, couleur(lumiere, r.filet));
    }
}

/// Repli si une surface ne peut pas etre construite : degrade d'une couleur par
/// ligne, aucun calcul par pixel.
fn repli(largeur: usize, hauteur: usize) -> Vec<u32> {
    let mut p = alloc::vec![0u32; largeur * hauteur];
    for y in 0..hauteur {
        let t = (y * 256 / hauteur.max(1)) as u32;
        let c = melange(0x2c3487, 0xd08cc6, t);
        p[y * largeur..(y + 1) * largeur].fill(c);
    }
    p
}

fn melange(a: u32, b: u32, t: u32) -> u32 {
    let u = 256 - t.min(256);
    let c = |s: u32| ((((a >> s) & 0xff) * u + ((b >> s) & 0xff) * (256 - u)) >> 8) << s;
    c(16) | c(8) | c(0)
}
