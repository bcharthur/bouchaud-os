//! Dessiner dans une fenetre. Les formes sont celles d'Atelier : angles
//! arrondis anticreneles, texte de l'atlas du bureau, masques teintes.
//! Tout est decoupe aux bords : aucune coordonnee ne fait ecrire dehors.

use crate::png::Image;
use crate::police::{Corps, Glyphe, Police, Polices};
use crate::theme::Palette;

/// Un rectangle, dans le repere de la fenetre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Boite {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Boite {
    pub const fn neuve(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub const fn contient(&self, x: i32, y: i32) -> bool {
        self.w > 0 && self.h > 0 && x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

pub struct Toile<'a> {
    pub(crate) px: &'a mut [u32],
    pub l: i32,
    pub h: i32,
    pub polices: &'a Polices,
    /// La palette du bureau, claire ou sombre.
    pub palette: Palette,
}

/// Le melange du bureau, au bit pres (`pixels::melange`).
fn melange(dst: u32, rgb: u32, a: u32) -> u32 {
    let inv = 255 - a;
    let rb = (dst & 0xff00ff) * inv + (rgb & 0xff00ff) * a;
    let v = ((dst >> 8) & 0xff) * inv + ((rgb >> 8) & 0xff) * a;
    let rb = ((rb + 0x10001 + ((rb >> 8) & 0xff00ff)) >> 8) & 0xff00ff;
    rb | (((v + 1 + (v >> 8)) >> 8) << 8)
}

/// Couverture (0..=255) du pixel `(i, j)` d'un rectangle arrondi `l x h`.
fn couverture(i: i32, j: i32, l: i32, h: i32, r: i32) -> u32 {
    if i < 0 || j < 0 || i >= l || j >= h {
        return 0;
    }
    let ecart = |p: i32, n: i32| {
        if p < r { 2 * (r - p) - 1 } else if p >= n - r { 2 * (p - (n - r)) + 1 } else { 0 }
    };
    let (dx, dy) = (ecart(i, l), ecart(j, h));
    if dx == 0 || dy == 0 {
        return 255;
    }
    let distance = (((dx * dx + dy * dy) as u32) << 14).isqrt() as i32;
    (r * 256 + 128 - distance).clamp(0, 255) as u32
}

impl Toile<'_> {
    /// Les pixels `0xAARRGGBB`, `l` par ligne : pour qui dessine lui-meme.
    pub fn pixels(&mut self) -> &mut [u32] { self.px }
    fn point(&mut self, x: i32, y: i32, rgb: u32, a: u32) {
        if x < 0 || y < 0 || x >= self.l || y >= self.h || a == 0 {
            return;
        }
        let p = &mut self.px[(y * self.l + x) as usize];
        *p = if a >= 255 { rgb } else { melange(*p, rgb, a) };
    }

    /// Rectangle plein, opaque.
    pub fn bande(&mut self, b: Boite, rgb: u32) {
        let (x0, x1) = (b.x.clamp(0, self.l), (b.x + b.w).clamp(0, self.l));
        for y in b.y.max(0)..(b.y + b.h).min(self.h) {
            let ligne = (y * self.l) as usize;
            if x1 > x0 {
                self.px[ligne + x0 as usize..ligne + x1 as usize].fill(rgb);
            }
        }
    }

    /// Rectangle arrondi, a l'opacite `a`.
    pub fn pave(&mut self, b: Boite, rayon: i32, rgb: u32, a: u8) {
        let r = rayon.min(b.w / 2).min(b.h / 2);
        for j in 0..b.h {
            for i in 0..b.w {
                self.point(b.x + i, b.y + j, rgb, couverture(i, j, b.w, b.h, r) * a as u32 / 255);
            }
        }
    }

    /// Contour d'un pixel.
    pub fn filet(&mut self, b: Boite, rayon: i32, rgb: u32, a: u8) {
        let r = rayon.min(b.w / 2).min(b.h / 2);
        for j in 0..b.h {
            for i in 0..b.w {
                let dehors = couverture(i, j, b.w, b.h, r);
                let dedans = couverture(i - 1, j - 1, b.w - 2, b.h - 2, (r - 1).max(0));
                self.point(b.x + i, b.y + j, rgb, dehors.saturating_sub(dedans) * a as u32 / 255);
            }
        }
    }

    /// Ombre douce autour d'un element flottant (menu).
    pub fn ombre(&mut self, b: Boite, rayon: i32, etendue: i32, a: u8) {
        for e in 1..=etendue {
            let reste = etendue + 1 - e;
            let opacite = a as i32 * reste * reste / ((etendue + 1) * (etendue + 1));
            let anneau = Boite { x: b.x - e, y: b.y - e, w: b.w + 2 * e, h: b.h + 2 * e };
            self.filet(anneau, rayon + e, self.palette.ombre, opacite as u8);
        }
    }

    /// Une image, alpha compris.
    pub fn image(&mut self, im: &Image, x: i32, y: i32) {
        self.pose(im, x, y, |p| (p & 0xffffff, p >> 24));
    }

    /// Un symbole : son alpha est une couverture, teintee de `rgb`.
    pub fn masque(&mut self, im: &Image, x: i32, y: i32, rgb: u32, a: u8) {
        self.pose(im, x, y, |p| (rgb, (p >> 24) * a as u32 / 255));
    }

    fn pose(&mut self, im: &Image, x: i32, y: i32, couleur: impl Fn(u32) -> (u32, u32)) {
        if im.largeur == 0 {
            return;
        }
        for (j, ligne) in im.pixels.chunks_exact(im.largeur).enumerate() {
            for (i, &p) in ligne.iter().enumerate() {
                let (rgb, a) = couleur(p);
                self.point(x + i as i32, y + j as i32, rgb, a);
            }
        }
    }

    /// `(x, y)` : coin haut gauche du texte.
    pub fn texte(&mut self, x: i32, y: i32, s: &str, rgb: u32, corps: Corps, gras: bool) {
        let polices = self.polices;
        let p = polices.police(corps);
        let mut x = x;
        for g in s.chars().filter_map(|c| p.glyphe(c)) {
            self.glyphe(p, g, x, y, rgb, gras);
            x += g.avance;
        }
    }

    fn glyphe(&mut self, p: &Police, g: &Glyphe, x: i32, y: i32, rgb: u32, gras: bool) {
        for (n, &a) in p.couverture(g).iter().enumerate() {
            let px = x + g.gauche + (n % g.largeur) as i32;
            let py = y + p.ascendante - g.haut + (n / g.largeur) as i32;
            for k in 0..=gras as i32 {
                self.point(px + k, py, rgb, a as u32);
            }
        }
    }

    /// Un caractere a chasse fixe (13 px), sommet en `y` : la case d'une console.
    pub fn case(&mut self, x: i32, y: i32, c: char, rgb: u32, gras: bool) {
        if let (p, Some(g)) = self.polices.mono(c) { self.glyphe(p, g, x, y, rgb, gras) }
    }

    /// Texte C16 agrandi `facteur` fois : un grand chiffre. Le bord des lettres
    /// est retendu apres l'agrandissement ; il reste net.
    pub fn texte_grand(&mut self, x: i32, y: i32, s: &str, rgb: u32, facteur: i32) {
        let f = facteur.clamp(1, 16);
        let polices = self.polices;
        let p = polices.police(Corps::C16);
        let mut x = x;
        for g in s.chars().filter_map(|c| p.glyphe(c)) {
            let (l, h, vu) = (g.largeur as i32, g.hauteur as i32, p.couverture(g));
            let en = |i: i32, j: i32| if i < 0 || j < 0 || i >= l || j >= h { 0 } else { vu[(j * l + i) as usize] as i32 };
            for j in -f / 2..h * f + f / 2 {
                for i in -f / 2..l * f + f / 2 {
                    // Le centre du pixel dessine, en 256es de pixel d'origine.
                    let (u, v) = ((2 * i + 1) * 128 / f - 128, (2 * j + 1) * 128 / f - 128);
                    let (a, b, du, dv) = (u >> 8, v >> 8, u & 255, v & 255);
                    let haut = en(a, b) * (256 - du) + en(a + 1, b) * du;
                    let bas = en(a, b + 1) * (256 - du) + en(a + 1, b + 1) * du;
                    let c = (haut * (256 - dv) + bas * dv) >> 16;
                    self.point(x + g.gauche * f + i, y + (p.ascendante - g.haut) * f + j, rgb, ((c - 112) * f + 128).clamp(0, 255) as u32);
                }
            }
            x += g.avance * f;
        }
    }

    /// Texte qui finit en `x`.
    pub fn texte_droite(&mut self, x: i32, y: i32, s: &str, rgb: u32, corps: Corps, gras: bool) {
        self.texte(x - self.polices.largeur(s, corps, gras), y, s, rgb, corps, gras);
    }

    /// Texte centre dans `[x, x + w]`.
    pub fn texte_centre(&mut self, x: i32, w: i32, y: i32, s: &str, rgb: u32, corps: Corps, gras: bool) {
        self.texte(x + (w - self.polices.largeur(s, corps, gras)) / 2, y, s, rgb, corps, gras);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::CLAIRE;

    #[test]
    fn rien_ne_s_ecrit_hors_de_la_toile() {
        let polices = crate::police::tests::polices();
        let mut px = vec![0u32; 20 * 10];
        let mut t = Toile { px: &mut px, l: 20, h: 10, polices: &polices, palette: CLAIRE };
        for (x, y) in [(-15, -15), (15, 5), (-100, 0), (0, 100), (i32::MIN / 4, i32::MIN / 4)] {
            let b = Boite::neuve(x, y, 30, 30);
            t.bande(b, 1);
            t.pave(b, 8, 2, 128);
            t.filet(b, 8, 3, 255);
            t.ombre(b, 8, 6, 40);
            t.texte(x, y, "Texte", 4, Corps::C13, true);
            t.texte_grand(x, y, "Texte", 4, 5);
        }
    }

    #[test]
    fn les_angles_sont_arrondis_et_le_centre_plein() {
        assert_eq!(couverture(0, 0, 20, 20, 8), 0);
        assert_eq!(couverture(10, 10, 20, 20, 8), 255);
        assert_eq!(couverture(0, 10, 20, 20, 8), 255);
        for i in 0..20 {
            assert_eq!(couverture(i, 0, 20, 20, 8), couverture(19 - i, 19, 20, 20, 8), "symetrie {i}");
        }
        assert_eq!(melange(0x123456, 0xabcdef, 255), 0xabcdef);
        assert_eq!(melange(0x123456, 0xabcdef, 0), 0x123456);
    }
}
