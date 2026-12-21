//! Fond vivant (BOUCHAUD_FOND_VIVANT_V1) : la soie ondule et suit la souris.
//!
//! ENTREE : l'image du fond, le temps, la position du pointeur.
//! SORTIE : les memes pixels, deplaces verticalement de quelques points.
//!
//! Un CHAMP de deplacement est calcule sur une grille de 32 points (deux vagues
//! lentes, plus un soulevement sous le pointeur), puis interpole. Chaque point
//! de l'ecran lit l'image un peu plus haut ou plus bas : couleurs, plis et
//! ombres restent ceux de l'original. Tout est en entiers, sans allocation par
//! trame. Le deplacement est nul sous la barre du haut et sous le dock : leur
//! verre n'a pas a etre recalcule.

extern crate alloc;
use alloc::vec::Vec;

/// Cote d'une maille de la grille.
pub const MAILLE: usize = 32;
/// Bandes immobiles, en haut et en bas.
pub const MARGE_HAUT: usize = 48;
pub const MARGE_BAS: usize = 104;
/// Hauteur sur laquelle le mouvement monte de zero a son plein.
const FONDU: i32 = 180;
/// Rayon d'influence du pointeur.
const RAYON: i64 = 430;
/// Une trame toutes les 33 ms au repos, 16 ms quand la souris bouge.
pub const PERIODE_CALME_NS: u64 = 33_000_000;
pub const PERIODE_VIVE_NS: u64 = 16_000_000;
/// Au-dessus, un canal multiplie par `GAIN_MAX` deborderait de seize bits.
pub const CANAL_MAX: u32 = 242;
const GAIN_NEUTRE: i32 = 256;
const GAIN_MAX: i32 = 270;

/// Sinus en Q8 ; `angle` : 65536 par tour. Approximation de Bhaskara.
pub fn sinus(angle: i64) -> i32 {
    let a = angle.rem_euclid(65536);
    let (t, signe) = if a < 32768 { (a, 1) } else { (a - 32768, -1) };
    let p = t * (32768 - t);
    (signe * (256 * 4 * p / (5 * 32768 * 32768 / 4 - p))) as i32
}

/// Palier doux de 0 a 256.
fn palier(v: i32, largeur: i32) -> i32 {
    let t = (v.clamp(0, largeur) * 256 / largeur) as i64;
    ((t * t * (768 - 2 * t)) >> 16) as i32
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Noeud {
    /// Deplacement vertical, en 1/256 de point.
    d: i32,
    /// Luminosite, 256 = neutre.
    g: i32,
}

pub struct Champ {
    largeur: usize,
    hauteur: usize,
    colonnes: usize,
    noeuds: Vec<Noeud>,
    temps_ms: u64,
    dernier_ns: u64,
    prochaine_ns: u64,
    /// Pointeur lisse, en 1/256 de point.
    px: i64,
    py: i64,
}

impl Champ {
    pub fn neuf(largeur: usize, hauteur: usize) -> Self {
        let colonnes = largeur / MAILLE + 2;
        // Une rangee de plus au-dessus et en dessous : l'interpolation
        // cubique lit quatre rangees.
        let lignes = hauteur / MAILLE + 4;
        let repos = Noeud { d: 0, g: GAIN_NEUTRE };
        Champ {
            largeur, hauteur, colonnes,
            noeuds: alloc::vec![repos; colonnes * lignes],
            temps_ms: 0, dernier_ns: 0, prochaine_ns: 0,
            px: (largeur as i64 / 2) << 8,
            py: (hauteur as i64 / 2) << 8,
        }
    }

    pub fn est_pour(&self, largeur: usize, hauteur: usize) -> bool {
        self.largeur == largeur && self.hauteur == hauteur
    }

    pub fn prochaine_ns(&self) -> u64 { self.prochaine_ns }

    /// Avance le champ si sa trame est due. `cout_ns` : prix de la derniere
    /// trame de fond ; le fond ne prend jamais plus d'un cinquieme de coeur au
    /// repos, d'un tiers quand la souris bouge.
    pub fn avance(&mut self, maintenant_ns: u64, souris: (usize, usize), cout_ns: u64) -> bool {
        self.avance_sur_grille(maintenant_ns, souris, cout_ns, None)
    }

    // Sur DCN, la grille du compositeur donne déjà les échéances. Ne pas
    // réarmer une seconde horloge relative qui dérive à chaque réveil tardif.
    pub fn avance_sur_grille(&mut self, maintenant_ns:u64, souris:(usize,usize), cout_ns:u64, grille:Option<u64>)->bool {
        if maintenant_ns < self.prochaine_ns {
            return false;
        }
        // Une pause ne fait pas sauter la vague : elle reprend ou elle etait.
        let ecoule = maintenant_ns.saturating_sub(self.dernier_ns).min(60_000_000) / 1_000_000;
        self.dernier_ns = maintenant_ns;
        self.temps_ms += ecoule;
        let (cx, cy) = ((souris.0 as i64) << 8, (souris.1 as i64) << 8);
        let pas = ecoule as i64;
        self.px += (cx - self.px) * pas / (pas + 280);
        self.py += (cy - self.py) * pas / (pas + 280);
        let vif = (cx - self.px).abs() + (cy - self.py).abs() > 4 << 8;
        let periode = if grille.is_some_and(|p| p>0 && cout_ns < p) {
            0 // Le prochain créneau reste imposé par Cadence::due.
        } else if vif {
            PERIODE_VIVE_NS.max(cout_ns.saturating_mul(3))
        } else {
            PERIODE_CALME_NS.max(cout_ns.saturating_mul(5))
        };
        self.prochaine_ns = maintenant_ns.saturating_add(periode);
        self.calcule();
        true
    }

    fn calcule(&mut self) {
        let t = self.temps_ms as i64;
        let (l, h) = (self.largeur as i64, self.hauteur as i64);
        let (px, py) = (self.px >> 8, self.py >> 8);
        // Parallaxe : le pointeur decale lentement les deux vagues.
        let derive = (px - l / 2) * 5000 / l.max(1);
        for (i, noeud) in self.noeuds.iter_mut().enumerate() {
            let x = (i % self.colonnes * MAILLE) as i64;
            let y = (i / self.colonnes) as i64 * MAILLE as i64 - MAILLE as i64;
            let a = sinus(x * 62000 / l + y * 21000 / h + t * 65536 / 17_000 + derive);
            let b = sinus(x * 127_000 / l - y * 48000 / h - t * 65536 / 11_000 + derive * 2);
            let (dx, dy) = (x - px, y - py);
            let r2 = dx * dx + dy * dy;
            let proche = if r2 < RAYON * RAYON {
                let p = 256 - r2 * 256 / (RAYON * RAYON);
                (p * p / 256) as i32
            } else { 0 };
            let bord = palier(y as i32 - MARGE_HAUT as i32 - 2 * MAILLE as i32, FONDU)
                * palier(self.hauteur as i32 - MARGE_BAS as i32 - 2 * MAILLE as i32 - y as i32, FONDU) / 256;
            let brut = a * 11 + b * 6 + proche * 12;
            noeud.d = brut * bord / 256;
            noeud.g = GAIN_NEUTRE + (GAIN_MAX - GAIN_NEUTRE) * proche * bord / 65536;
        }
    }

    /// Deplacement (1/256 de point, fois 32) et gain de la colonne de grille
    /// `c` a la ligne `y`.
    fn noeud(&self, y: usize, c: usize) -> (i32, i32) {
        let rang = y / MAILLE * self.colonnes;
        // Catmull-Rom vertical : l'etirement de l'image reste continu d'une
        // maille a l'autre. En lineaire, il sautait a chaque rangee de la
        // grille et dessinait une couture horizontale sur les degrades.
        let poids = catmull_rom((y % MAILLE) as i32);
        let (mut d, mut g) = (0i32, 0i32);
        for (k, w) in poids.iter().enumerate() {
            let n = self.noeuds[rang + k * self.colonnes + c];
            d += n.d * w;
            g += n.g * w;
        }
        // Poids en 1/1024 ; le reste du code attend du 1/32.
        (d / 32, g / 32)
    }

    /// Le deplacement vertical au point `(x, y)`, en 1/1024 de point.
    pub fn deplacement(&self, x: usize, y: usize) -> i32 {
        let m = MAILLE as i32;
        let (c, fx) = (x / MAILLE, (x % MAILLE) as i32);
        (self.noeud(y, c).0 * (m - fx) + self.noeud(y, c + 1).0 * fx) / 256
    }

    /// Peint la ligne `y`, a partir de la colonne `x0`.
    pub fn ligne<P: Pixel>(&self, image: &[P], x0: usize, y: usize, sortie: &mut [u32]) {
        let (l, h) = (self.largeur, self.hauteur);
        let n = sortie.len().min(l.saturating_sub(x0));
        if y >= h || h < 2 || n == 0 || image.len() < l * h {
            return;
        }
        let m = MAILLE as i32;
        let noeud = |c: usize| self.noeud(y, c);
        let mut gauche = noeud(x0 / MAILLE);
        let mut fait = 0;
        while fait < n {
            let x = x0 + fait;
            let c = x / MAILLE;
            let fin = ((c + 1) * MAILLE).min(x0 + n);
            let (d0,g0) = gauche;
            gauche = noeud(c+1);
            let (d1,g1) = gauche;
            let segment = &mut sortie[fait..fait + fin - x];
            if (d0, d1) == (0, 0) && g0 == GAIN_NEUTRE * m && g1 == g0 {
                P::copie(&image[y * l + x..y * l + fin], segment);
            } else {
                let fx = (x % MAILLE) as i32;
                // Q8 * 32 * 32 : les pas d'une colonne a l'autre sont exacts.
                let d = d0 * (m - fx) + d1 * fx;
                let g = g0 * (m - fx) + g1 * fx;
                // d0 et d1 sont en Q8 multiplie par MAILLE. Le deplacement
                // effectivement lu est en Q8 multiplie par MAILLE au carre.
                // Borner les deux pixels extremes du segment affine, y compris
                // pour un clip qui commence au milieu d'une maille.
                let dernier = d + (d1 - d0) * (segment.len() as i32 - 1);
                if lignes_valides(y, h, d, dernier) {
                    // SAFETY : les deux rangees de chaque pixel sont dans
                    // l'image ; `x + k < l` puisque le segment est dans la ligne.
                    unsafe { segment_borne(image, l, x, y, d, d1 - d0, g, g1 - g0, segment) };
                } else {
                    let (mut d, mut g) = (d, g);
                    for (k, p) in segment.iter_mut().enumerate() {
                        let pos = ((y as i32) << 8) + (d >> 10);
                        let r = (pos >> 8).clamp(0, h as i32 - 2) as usize;
                        let i = r * l + x + k;
                        *p = P::compose(image[i], image[i + l], (pos & 255) as u32, (g >> 10) as u32);
                        d += d1 - d0;
                        g += g1 - g0;
                    }
                }
            }
            fait += fin - x;
        }
    }
}

/// Poids Catmull-Rom des rangees -1, 0, 1, 2 pour `f`/32, en 1/1024.
pub fn catmull_rom_pub(f: i32) -> [i32; 4] { catmull_rom(f) }

fn catmull_rom(f: i32) -> [i32; 4] {
    let t = f as i64;
    let (t2, t3) = (t * t, t * t * t);
    // 0,5 * (-t^3 + 2t^2 - t), (3t^3 - 5t^2 + 2), (-3t^3 + 4t^2 + t), (t^3 - t^2)
    // avec t en 1/32 : on ramene a 1/1024 en divisant par 32.
    let a = (-t3 + 64 * t2 - 1024 * t) / 64;
    let b = (3 * t3 - 160 * t2 + 65536) / 64;
    let c = (-3 * t3 + 128 * t2 + 1024 * t) / 64;
    let d = 1024 - a - b - c;
    [a as i32, b as i32, c as i32, d as i32]
}

/// Deux points voisins verticalement, `f`/256 du second, puis le gain.
#[inline(always)]
fn melange(a: u32, b: u32, f: u32, gain: u32) -> u32 {
    let wb = gain * f >> 8;
    let wa = gain - wb;
    let rb = ((a & 0xff00ff) * wa + (b & 0xff00ff) * wb) >> 8 & 0xff00ff;
    let v = ((a & 0x00ff00) * wa + (b & 0x00ff00) * wb) >> 8 & 0x00ff00;
    rb | v
}

pub trait Pixel: Copy {
    fn copie(src: &[Self], dst: &mut [u32]);
    fn compose(a: Self, b: Self, f: u32, gain: u32) -> u32;
    fn neutre(u: Self, v: Self, f: u32) -> u32;
}

impl Pixel for u32 {
    fn copie(src: &[Self], dst: &mut [u32]) { dst.copy_from_slice(src); }
    #[inline(always)]
    fn compose(a: Self, b: Self, f: u32, gain: u32) -> u32 { melange(a,b,f,gain) }
    #[inline(always)]
    fn neutre(u: Self, v: Self, f: u32) -> u32 {
        let interp = |m:u32| {
            let x = u & m;
            ((x << 8).wrapping_add(((v & m).wrapping_sub(x)).wrapping_mul(f)) >> 8) & m
        };
        interp(0xff00ffu32) | interp(0x00ff00u32)
    }
}

// Trois voies de 16 bits. Le plafonnement garantit 242 * 270 < 65536.
// Les bits du rouge et du bleu restent en place, le vert monte de 24 bits.
#[derive(Clone, Copy)]
pub struct Canaux(u64);
impl Canaux {
    pub fn de(v: u32) -> Self {
        Self((v as u64 & 0xff00ff) | ((v as u64 & 0xff00) << 24))
    }
    #[inline(always)]
    fn compacte(v: u64) -> u32 {
        (v as u32 & 0xff00ff) | ((v >> 24) as u32 & 0xff00)
    }
}
impl Pixel for Canaux {
    fn copie(src: &[Self], dst: &mut [u32]) {
        for (p, v) in dst.iter_mut().zip(src) { *p = Self::compacte(v.0); }
    }
    #[inline(always)]
    fn compose(a: Self, b: Self, f: u32, gain: u32) -> u32 {
        let wb = gain * f >> 8;
        Self::compacte((a.0 * (gain - wb) as u64 + b.0 * wb as u64) >> 8)
    }
    #[inline(always)]
    fn neutre(u: Self, v: Self, f: u32) -> u32 {
        let delta = v.0.wrapping_sub(u.0).wrapping_mul(f as u64);
        Self::compacte((u.0 << 8).wrapping_add(delta) >> 8)
    }
}

#[inline]
fn lignes_valides(y: usize, h: usize, premier: i32, dernier: i32) -> bool {
    let bas = y as i64 + (premier.min(dernier) >> 18) as i64;
    let haut = y as i64 + (premier.max(dernier) >> 18) as i64;
    bas >= 0 && haut + 1 < h as i64
}

#[cfg(test)]
#[test]
fn bornes_interpolation_verticale() {
    let pixel = 1 << 18;
    assert!(lignes_valides(2, 6, -2 * pixel, 3 * pixel - 1));
    assert!(!lignes_valides(2, 6, 3 * pixel, 0));
    assert!(!lignes_valides(2, 6, 0, -2 * pixel - 1));
    assert!(!lignes_valides(0, 6, -1, 0));
    assert!(!lignes_valides(5, 6, 0, 0));
}

/// Le segment courant, sans controle de bornes : l'appelant les a prouvees.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
unsafe fn segment_borne<P: Pixel>(image: &[P], l: usize, x: usize, y: usize,
                        mut d: i32, pas_d: i32, mut g: i32, pas_g: i32, sortie: &mut [u32]) {
    let source = image.as_ptr().add(x);
    let ligne = (y as i32) << 8;
    // Hors du halo du pointeur le gain vaut 256. Interpoler les differences
    // modulo 2^32, le resultat final tient dans les deux voies de 16 bits.
    if pas_g == 0 && g == 256 << 10 {
        // Les deux extrémités bornent le déplacement affine. Si elles
        // tombent sur la même rangée, les deux lectures sont contiguës.
        let premier = d >> 18;
        let dernier = (d + pas_d * (sortie.len() as i32 - 1)) >> 18;
        if premier == dernier {
            let a = source.add((y as i32 + premier) as usize * l);
            let b = a.add(l);
            for (k,p) in sortie.iter_mut().enumerate() {
                *p = P::neutre(*a.add(k), *b.add(k), ((d>>10)&255) as u32);
                d += pas_d;
            }
            return;
        }
        for (k,p) in sortie.iter_mut().enumerate() {
            let pos = ligne + (d >> 10);
            let a = source.add((pos >> 8) as usize * l + k);
            let (u,v) = (*a,*a.add(l));
            let f = (pos & 255) as u32;
            *p = P::neutre(u, v, f);
            d += pas_d;
        }
        return;
    }
    for (k, p) in sortie.iter_mut().enumerate() {
        let pos = ligne + (d >> 10);
        let a = source.add((pos >> 8) as usize * l + k);
        *p = P::compose(*a, *a.add(l), (pos & 255) as u32, (g >> 10) as u32);
        d += pas_d;
        g += pas_g;
    }
}

/// Plafonne chaque canal a `CANAL_MAX`.
pub fn prepare(image: &mut [u32]) {
    for p in image {
        let c = |d: u32| (*p >> d & 255).min(CANAL_MAX) << d;
        *p = c(16) | c(8) | c(0);
    }
}

/// Un rectangle `(x0, y0, x1, y1)`, bornes hautes exclues.
pub type Zone = (i32, i32, i32, i32);
pub const ZONES_MAX: usize = 24;

/// Les morceaux du fond encore visibles quand `caches` les recouvrent.
/// `None` : trop morcele, le fond attend.
pub fn visibles(zone: Zone, caches: impl Iterator<Item = Zone>) -> Option<([Zone; ZONES_MAX], usize)> {
    let mut liste = [(0, 0, 0, 0); ZONES_MAX];
    let mut n = 0;
    if zone.0 < zone.2 && zone.1 < zone.3 {
        liste[0] = zone;
        n = 1;
    }
    for c in caches {
        let avant = liste;
        let combien = n;
        n = 0;
        for z in &avant[..combien] {
            let (x0, y0) = (z.0.max(c.0), z.1.max(c.1));
            let (x1, y1) = (z.2.min(c.2), z.3.min(c.3));
            let restes = if x0 >= x1 || y0 >= y1 {
                [*z, (0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0)]
            } else {
                [(z.0, z.1, z.2, y0), (z.0, y1, z.2, z.3), (z.0, y0, x0, y1), (x1, y0, z.2, y1)]
            };
            for r in restes {
                if r.0 < r.2 && r.1 < r.3 {
                    if n == ZONES_MAX {
                        return None;
                    }
                    liste[n] = r;
                    n += 1;
                }
            }
        }
    }
    Some((liste, n))
}
