// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_QUESTION_SCELLEE_V1, la part PURE : les points d'un panneau du noyau, et
//! comment une ligne de l'ecran les prend. `tools/gui/test_sceau.rs`.

use alloc::vec::Vec;

/// La fleche dessinee par-dessus quand aucun plan materiel ne porte le pointeur.
pub const COTE_CURSEUR: usize = 64;
/// Lignes et colonnes que la fleche occupe dans son image.
const FLECHE: usize = 18;

pub struct Curseur<'a> { pub x: usize, pub y: usize, pub image: &'a [u32] }

pub struct Image { pub x: usize, pub y: usize, pub l: usize, pub h: usize, pub rayon: usize, pub pixels: Vec<u32> }

fn racine(n: usize) -> usize { (0..=n).take_while(|r| r * r <= n).last().unwrap_or(0) }

impl Image {
    /// Prend le rectangle dans une image de `largeur` points de large.
    pub fn prise(source: &[u32], largeur: usize, (x, y, l, h): (usize, usize, usize, usize), rayon: usize) -> Option<Self> {
        if l == 0 || h == 0 || 2 * rayon > l.min(h) || x + l > largeur { return None; }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(l * h).ok()?;
        for ligne in y..y + h { pixels.extend_from_slice(source.get(ligne * largeur + x..ligne * largeur + x + l)?); }
        Some(Self { x, y, l, h, rayon, pixels })
    }

    /// Les colonnes du panneau sur cette ligne de l'ecran. Un coin arrondi laisse voir
    /// ce qu'il y a derriere : il n'est pas au panneau.
    pub fn colonnes(&self, y: usize) -> Option<(usize, usize)> {
        let dy = y.checked_sub(self.y).filter(|d| *d < self.h)?;
        let bord = dy.min(self.h - 1 - dy);
        let r = self.rayon;
        let retrait = if bord >= r { 0 } else { r - racine(r * r - (r - bord) * (r - bord)) + 1 }.min(r);
        (2 * retrait < self.l).then(|| (self.x + retrait, self.x + self.l - retrait))
    }

    pub fn couverte(&self, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> bool {
        x0 <= self.x && y0 <= self.y && x1 >= self.x + self.l && y1 >= self.y + self.h
    }

    /// Donne les points `x0..x1` de la ligne `y` : ceux du panneau la ou il est, ceux de
    /// `dessous` ailleurs. `dessous` n'est jamais lu sous le panneau.
    pub fn ligne(&self, y: usize, x0: usize, x1: usize, dessous: &[u32], curseur: Option<&Curseur>, mut ecrit: impl FnMut(usize, &[u32])) {
        let Some((a, b)) = self.colonnes(y).map(|(a, b)| (a.max(x0), b.min(x1))).filter(|(a, b)| a < b) else {
            return ecrit(x0, &dessous[x0..x1]);
        };
        if x0 < a { ecrit(x0, &dessous[x0..a]); }
        let debut = (y - self.y) * self.l;
        let nous = &self.pixels[debut + a - self.x..debut + b - self.x];
        match curseur.filter(|c| y >= c.y && y < c.y + FLECHE && c.x < b && c.x + FLECHE > a) {
            None => ecrit(a, nous),
            Some(c) => {
                let mut v = nous.to_vec();
                for i in 0..FLECHE {
                    let (x, p) = (c.x + i, c.image[(y - c.y) * COTE_CURSEUR + i]);
                    if p >> 24 != 0 && x >= a && x < b { v[x - a] = p & 0x00ff_ffff; }
                }
                ecrit(a, &v);
            }
        }
        if b < x1 { ecrit(b, &dessous[b..x1]); }
    }
}
