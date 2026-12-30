//! La couleur du fond d'ecran devient celle du bureau, PUR (BOUCHAUD_ACCENT_DU_FOND_V1).
//!
//! Porte de Smooth, `crates/shapes/src/color.rs` (Smooth contributors, MIT OR
//! Apache-2.0) : la teinte dominante, ramenee dans la plage ou elle se lit, puis
//! les palettes sombre et claire qui en decoulent. Voir
//! `third_party/smooth/PROVENANCE.md`.

use super::ressort::puissance;
use super::theme::{Apparence, Palette, CLAIRE, SOMBRE};

/// Pixels lus dans le fond, au plus : le noyau calcule ses flottants en logiciel.
pub const ECHANTILLONS: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Couleur { pub r: f32, pub v: f32, pub b: f32 }

const fn absolu(x: f32) -> f32 { if x < 0.0 { -x } else { x } }

impl Couleur {
    pub const BLANC: Couleur = Couleur::de(0xffffff);
    pub const NOIR: Couleur = Couleur::de(0);

    pub const fn de(c: u32) -> Self {
        Self { r: ((c >> 16) & 255) as f32 / 255.0, v: ((c >> 8) & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0 }
    }

    pub fn code(self) -> u32 {
        let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        q(self.r) << 16 | q(self.v) << 8 | q(self.b)
    }

    pub fn mele(self, o: Couleur, t: f32) -> Couleur {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Couleur { r: m(self.r, o.r), v: m(self.v, o.v), b: m(self.b, o.b) }
    }

    pub fn luminance(self) -> f32 {
        let f = |c: f32| if c <= 0.04045 { c / 12.92 } else { puissance((c + 0.055) / 1.055, 2.4) };
        0.2126 * f(self.r) + 0.7152 * f(self.v) + 0.0722 * f(self.b)
    }

    pub fn contraste(self, o: Couleur) -> f32 {
        let (a, b) = (self.luminance(), o.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Teinte (degres), saturation, clarte.
    pub fn tsl(self) -> (f32, f32, f32) {
        let (haut, bas) = (self.r.max(self.v).max(self.b), self.r.min(self.v).min(self.b));
        let (l, d) = ((haut + bas) / 2.0, haut - bas);
        if d < 1e-5 { return (0.0, 0.0, l); }
        let s = d / (1.0 - absolu(2.0 * l - 1.0)).max(1e-5);
        let t = if haut == self.r {
            let t = (self.v - self.b) / d;
            if t < 0.0 { t + 6.0 } else { t }
        } else if haut == self.v {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.v) / d + 4.0
        };
        (t * 60.0, s.min(1.0), l)
    }

    /// `t` dans 0..=360.
    pub fn de_tsl(t: f32, s: f32, l: f32) -> Couleur {
        let c = (1.0 - absolu(2.0 * l - 1.0)) * s;
        let h = (if t >= 360.0 { t - 360.0 } else { t }) / 60.0;
        let x = c * (1.0 - absolu(h - (h as i32 / 2 * 2) as f32 - 1.0));
        let (r, v, b) = match h as i32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Couleur { r: r + m, v: v + m, b: b + m }
    }
}

/// La teinte qui couvre le plus l'image, en favorisant les couleurs franches.
/// `None` pour une image grise.
pub fn accent(pixels: impl Iterator<Item = u32>) -> Option<Couleur> {
    let mut poids = [0f32; 36];
    let mut somme = [(0f32, 0f32, 0f32); 36];
    let mut n = 0f32;
    for p in pixels {
        let c = Couleur::de(p);
        let (t, s, l) = c.tsl();
        n += 1.0;
        let k = s * puissance(1.0 - absolu(2.0 * l - 1.0), 0.7);
        if k < 0.06 { continue; }
        let i = (t / 10.0) as usize % 36;
        poids[i] += k;
        somme[i].0 += c.r * k;
        somme[i].1 += c.v * k;
        somme[i].2 += c.b * k;
    }
    let lisse = |i: usize| poids[i] + 0.6 * (poids[(i + 1) % 36] + poids[(i + 35) % 36]);
    let i = (0..36).max_by(|&a, &b| lisse(a).total_cmp(&lisse(b)))?;
    let w = poids[i];
    if w < n * 0.004 || w == 0.0 { return None; }
    Some(vive(Couleur { r: somme[i].0 / w, v: somme[i].1 / w, b: somme[i].2 / w }))
}

/// Meme teinte, dans la plage ou elle sert d'accent sur un verre sombre ou clair.
pub fn vive(c: Couleur) -> Couleur {
    let (t, s, l) = c.tsl();
    let mut c = Couleur::de_tsl(t, s.clamp(0.55, 0.85), l.clamp(0.58, 0.68));
    // Bleus et violets paraissent plus sombres que leur clarte ne le dit.
    for _ in 0..16 {
        if c.contraste(Couleur::de(0x131318)) >= 5.0 { break; }
        c = c.mele(Couleur::BLANC, 0.08);
    }
    c
}

/// La palette du bureau pour cet accent et ce corps du verre (0.3 a 0.95).
pub fn palette(apparence: Apparence, accent: Couleur, corps: f32) -> Palette {
    let (t, _, _) = accent.tsl();
    let encre_nuit = Couleur::de(0x101014);
    let sur = |fond: Couleur, encre: Couleur, a: f32| fond.mele(encre, a).code();
    let opaque = |a: f32| (a.min(0.97) * 255.0 + 0.5) as u8;
    match apparence {
        Apparence::Sombre => {
            let verre = Couleur::de_tsl(t, 0.18, 0.065);
            let plein = Couleur::de_tsl(t, 0.10, 0.09);
            let b = Couleur::BLANC;
            Palette {
                encre: 0xf6f6f8,
                encre_douce: sur(verre, b, 0.66),
                encre_tenue: sur(verre, b, 0.48),
                verre: verre.code(),
                verre_bas: Couleur::de_tsl(t, 0.22, 0.05).code(),
                verre_barre: opaque(corps),
                verre_dock: opaque(corps),
                verre_panneau: opaque(corps + 0.08),
                carte: 0xffffff,
                carte_opacite: 0x11,
                titre_actif: sur(plein, b, 0.05),
                titre_inactif: sur(plein, b, 0.025),
                bordure_fenetre: sur(plein, b, 0.16),
                separateur: sur(plein, Couleur::NOIR, 0.35),
                contenu: plein.code(),
                lateral: sur(plein, b, 0.04),
                champ: sur(plein, b, 0.12),
                pastille: sur(plein, b, 0.17),
                survol: 0xffffff,
                survol_opacite: 0x11,
                accent: accent.code(),
                sur_accent: if accent.contraste(encre_nuit) >= accent.contraste(b) { 0x101014 } else { 0xffffff },
                danger: 0xf87171,
                infobulle_encre: 0x1c1c1e,
                ..SOMBRE
            }
        }
        Apparence::Claire => {
            // Un verre blanc demande plus de corps, sinon un fond sombre le salit.
            let force = 1.0 - (1.0 - corps) * 0.62;
            let verre = Couleur::de_tsl(t, 0.30, 0.97);
            let plein = Couleur::de_tsl(t, 0.16, 0.95);
            let n = Couleur::NOIR;
            let mut accent = accent;
            while accent.contraste(Couleur::BLANC) < 4.5 { accent = accent.mele(n, 0.06); }
            Palette {
                encre: 0x16161a,
                encre_douce: sur(verre, n, 0.68),
                encre_tenue: sur(verre, n, 0.56),
                verre: verre.code(),
                verre_bas: verre.mele(Couleur::de_tsl(t, 0.35, 0.9), 0.6).code(),
                verre_barre: opaque(force),
                verre_dock: opaque(force),
                verre_panneau: opaque(force + 0.06),
                carte: 0xffffff,
                carte_opacite: 0x75,
                titre_actif: sur(plein, n, 0.02),
                titre_inactif: sur(plein, Couleur::BLANC, 0.4),
                bordure_fenetre: sur(plein, n, 0.16),
                separateur: sur(plein, n, 0.08),
                contenu: sur(plein, Couleur::BLANC, 0.75),
                lateral: plein.code(),
                champ: 0xffffff,
                pastille: sur(plein, n, 0.14),
                survol: 0x000000,
                survol_opacite: 0x0c,
                accent: accent.code(),
                sur_accent: 0xffffff,
                danger: 0xdc2626,
                ..CLAIRE
            }
        }
    }
}
