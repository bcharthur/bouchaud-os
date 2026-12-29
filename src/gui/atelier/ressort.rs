//! Les ressorts du bureau, PURS (BOUCHAUD_RESSORTS_V1).
//!
//! Porte de Smooth, `crates/motion/src/lib.rs` et `crates/compose/src/play.rs`
//! (Smooth contributors, MIT OR Apache-2.0) : les memes ressorts, les memes
//! valeurs. Voir `third_party/smooth/PROVENANCE.md`.
//!
//! Une valeur portee par un ressort s'interrompt a tout instant : elle repart de
//! sa position ET de sa vitesse, sans saut.

/// `e^x`, pour un noyau sans bibliotheque mathematique.
pub fn exp(x: f32) -> f32 {
    if x < -87.0 { return 0.0; }
    let x = if x > 88.0 { 88.0 } else { x };
    let k = (x * core::f32::consts::LOG2_E + if x < 0.0 { -0.5 } else { 0.5 }) as i32;
    let r = x - k as f32 * core::f32::consts::LN_2;
    let p = 1.0 + r * (1.0 + r / 2.0 * (1.0 + r / 3.0 * (1.0 + r / 4.0 * (1.0 + r / 5.0 * (1.0 + r / 6.0)))));
    p * f32::from_bits(((k + 127) as u32) << 23)
}

/// Logarithme naturel d'un nombre strictement positif.
pub fn ln(x: f32) -> f32 {
    if x <= f32::MIN_POSITIVE { return -87.3; }
    let b = x.to_bits();
    let mut e = ((b >> 23) as i32) - 127;
    let mut m = f32::from_bits((b & 0x007f_ffff) | 0x3f80_0000);
    if m > core::f32::consts::SQRT_2 { m /= 2.0; e += 1; }
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    2.0 * t * (1.0 + t2 * (1.0 / 3.0 + t2 * (0.2 + t2 / 7.0))) + e as f32 * core::f32::consts::LN_2
}

pub fn puissance(x: f32, y: f32) -> f32 { if x <= 0.0 { 0.0 } else { exp(y * ln(x)) } }
pub fn racine(x: f32) -> f32 { puissance(x, 0.5) }

/// `(sin x, cos x)`.
pub fn sin_cos(x: f32) -> (f32, f32) {
    let q = (x * core::f32::consts::FRAC_2_PI + if x < 0.0 { -0.5 } else { 0.5 }) as i32;
    let r = x - q as f32 * core::f32::consts::FRAC_PI_2;
    let r2 = r * r;
    let s = r * (1.0 - r2 / 6.0 * (1.0 - r2 / 20.0 * (1.0 - r2 / 42.0)));
    let c = 1.0 - r2 / 2.0 * (1.0 - r2 / 12.0 * (1.0 - r2 / 30.0 * (1.0 - r2 / 56.0)));
    match q & 3 { 0 => (s, c), 1 => (c, -s), 2 => (-s, -c), _ => (-c, s) }
}

/// Un ressort de masse 1 : pulsation propre (rad/s) et amortissement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ressort { pub omega: f32, pub zeta: f32 }

/// Un ilot qui devient un panneau.
pub const PANNEAU: Ressort = Ressort { omega: 15.0, zeta: 0.78 };
/// Le retour ne depasse jamais : un rebond en partant se lit comme un defaut.
pub const RETRAIT: Ressort = Ressort { omega: 19.0, zeta: 1.0 };
/// Ce qui suit le pointeur : agrandissement des icones, selection.
pub const SUIVI: Ressort = Ressort { omega: 22.0, zeta: 0.82 };
/// La barre qui revient a l'ecran, et qui s'en va.
pub const EMERGE: Ressort = Ressort { omega: 25.0, zeta: 0.66 };
pub const PLONGE: Ressort = Ressort { omega: 18.0, zeta: 1.0 };

/// Apparition et disparition du contenu d'un panneau, en millisecondes.
pub const CONTENU_ENTRE_MS: u32 = 150;
pub const CONTENU_SORT_MS: u32 = 80;
/// Un bond d'icone, du sol au sol.
pub const BOND_MS: u32 = 520;

impl Ressort {
    /// Position et vitesse `t` secondes apres un depart en `x0` a la vitesse
    /// `v0`, vers `but`. Amortissement au plus critique.
    pub fn echantillon(&self, x0: f32, v0: f32, but: f32, t: f32) -> (f32, f32) {
        let (w, z, d) = (self.omega, self.zeta, x0 - but);
        if t <= 0.0 { return (x0, v0); }
        if z > 0.999 {
            let c = v0 + w * d;
            let e = exp(-w * t);
            return (but + (d + c * t) * e, (c - w * (d + c * t)) * e);
        }
        let wd = w * racine(1.0 - z * z);
        let e = exp(-z * w * t);
        let b = (v0 + z * w * d) / wd;
        let (s, c) = sin_cos(wd * t);
        let x = e * (d * c + b * s);
        (but + x, -z * w * x + e * wd * (b * c - d * s))
    }

    /// Avancement en milliemes, `ms` apres un depart arrete ; peut depasser 1000.
    pub fn avance(&self, ms: u64) -> u32 {
        (self.echantillon(0.0, 0.0, 1.0, ms as f32 / 1000.0).0 * 1000.0 + 0.5).max(0.0) as u32
    }

    /// Duree au bout de laquelle l'ecart est sous `eps` fois le chemin.
    pub fn pose_ms(&self, eps: f32) -> u32 {
        // Au critique, l'enveloppe porte un facteur (1 + wt) ; en deca, elle
        // part de 1 / racine(1 - z²).
        let marge = if self.zeta > 0.999 { 2.2 } else { -0.5 * ln(1.0 - self.zeta * self.zeta) };
        ((marge - ln(eps)) / (self.zeta * self.omega) * 1000.0) as u32
    }
}

/// `cubic-bezier(x1, y1, x2, y2)` de CSS, en `t` dans 0..=1.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let point = |a: f32, b: f32, u: f32| {
        let v = 1.0 - u;
        3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
    };
    let (mut bas, mut haut) = (0.0f32, 1.0f32);
    for _ in 0..12 {
        let m = (bas + haut) / 2.0;
        if point(x1, x2, m) < t { bas = m } else { haut = m }
    }
    point(y1, y2, (bas + haut) / 2.0)
}

/// Hauteur d'un bond, en part de sa hauteur maximale, au temps `t` (0..=1) :
/// elan, montee, chute, petit rebond.
pub fn bond(t: f32) -> f32 {
    const CLES: [(f32, f32, bool); 5] =
        [(0.08, 0.0, false), (0.36, 1.0, true), (0.64, 0.0, false), (0.80, 0.16, true), (1.0, 0.0, false)];
    let (mut t0, mut h0) = (0.0, 0.0);
    for (t1, h1, monte) in CLES {
        if t <= t1 {
            let u = (t - t0) / (t1 - t0);
            let k = if monte { bezier(0.2, 0.75, 0.45, 1.0, u) } else { bezier(0.55, 0.0, 0.8, 0.25, u) };
            return h0 + (h1 - h0) * k;
        }
        (t0, h0) = (t1, h1);
    }
    0.0
}
