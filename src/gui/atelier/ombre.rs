//! L'ombre du verre flottant (BOUCHAUD_ILOTS_V1), pure : ni framebuffer ni
//! reglage. Le peintre est `matiere::ombre_verre`.
//!
//! Forme et force reprises de Smooth (`crates/compose/src/glass.rs`) : une
//! chute large et douce, une ombre de contact serree, le tout tombe de six
//! pixels. Smooth l'etend a 34 px ; passe vingt, elle vaut moins de deux
//! centiemes et n'est pas peinte.

extern crate alloc;

use alloc::vec::Vec;

const PORTEE: f32 = 34.0;
/// L'ombre tombe de ce nombre de pixels.
pub const CHUTE: i32 = 6;
/// Largeur peinte autour de la forme tombee.
pub const PEINTE: i32 = 20;
/// Ce que l'ombre deborde du verre : en bas, et en haut.
pub const DEBORD: i32 = PEINTE + CHUTE;
pub const DEBORD_HAUT: i32 = PEINTE - CHUTE;
pub const RAYON_MAX: i32 = 64;

/// Force (0.0..=1.0) a `d` pixels de la forme tombee.
fn force(d: f32) -> f32 {
    let large = 1.0 - (d / PORTEE + 0.12).clamp(0.0, 1.0);
    let serree = 1.0 - (d / (PORTEE * 0.22)).clamp(0.0, 1.0);
    large * large * large * 0.62 + serree * serree * 0.30
}

fn racine(v: u32) -> u32 {
    let (mut v, mut r, mut bit) = (v, 0u32, 1u32 << 30);
    while bit > v { bit >>= 2; }
    while bit != 0 {
        if v >= r + bit { v -= r + bit; r = (r >> 1) + bit } else { r >>= 1 }
        bit >>= 2;
    }
    r
}

/// Le coin gauche de l'ombre d'une plaque de rayon `rayon` : les lignes du
/// haut, puis celles du bas. Le coin droit est son miroir ; la derniere colonne
/// vaut pour tout le milieu, la derniere ligne du haut pour tous les cotes.
pub struct Coin {
    pub rayon: i32,
    /// Largeur d'une ligne : `PEINTE + rayon`.
    pub cote: usize,
    haut: Vec<u8>,
    bas: Vec<u8>,
}

impl Coin {
    /// `pour_cent` : 100 est l'ombre de Smooth en apparence sombre.
    pub fn neuf(rayon: i32, pour_cent: u32) -> Coin {
        let r = rayon.clamp(1, RAYON_MAX);
        // Distances en seiziemes de pixel.
        let bord = force(PEINTE as f32);
        let table: Vec<u8> = (0..PEINTE * 16).map(|d| {
            ((force(d as f32 / 16.0) - bord).max(0.0) * 2.55 * pour_cent as f32 + 0.5) as u8
        }).collect();
        let ligne = |vers: &mut Vec<u8>, dy_verre: i32, dy_ombre: i32| for x in -PEINTE..r {
            let dx = 16 * (r - x) - 8;
            let ecart = |dy: i32| racine((dx * dx + dy.max(0) * dy.max(0)) as u32) as i32 - 16 * r;
            // Rien sous le verre ; un pixel de bord n'en prend que sa part.
            let dehors = (ecart(dy_verre) + 8).clamp(0, 16) as u32;
            let a = table.get(ecart(dy_ombre).max(0) as usize).copied().unwrap_or(0);
            vers.push((a as u32 * dehors / 16) as u8);
        };
        let (mut haut, mut bas) = (Vec::new(), Vec::new());
        for y in -DEBORD_HAUT..r + CHUTE {
            ligne(&mut haut, 16 * (r - y) - 8, 16 * (r - y + CHUTE) - 8);
        }
        // `y` part du bas de la plaque.
        for y in -r..DEBORD {
            ligne(&mut bas, 16 * (r + y) + 8, 16 * (r + y - CHUTE) + 8);
        }
        Coin { rayon: r, cote: (PEINTE + r) as usize, haut, bas }
    }

    /// La ligne `y` (0 : le haut de la plaque) d'une plaque de `hauteur`.
    pub fn ligne(&self, y: i32, hauteur: i32) -> &[u8] {
        let n = self.cote;
        let de = |t: &[u8], i: i32| (i >= 0 && (i as usize + 1) * n <= t.len()).then(|| i as usize * n);
        if y >= hauteur / 2 {
            if let Some(i) = de(&self.bas, y - hauteur + self.rayon) { return &self.bas[i..i + n]; }
            if y >= hauteur { return &[]; }
        } else if let Some(i) = de(&self.haut, y + DEBORD_HAUT) {
            return &self.haut[i..i + n];
        }
        &self.haut[self.haut.len() - n..]
    }
}
