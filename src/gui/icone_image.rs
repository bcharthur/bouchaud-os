//! Images d'icones : mise a l'echelle de qualite, cadrage sans deformation,
//! formes, HiDPI et cache borne. Module PUR (ni materiel, ni compositeur) :
//! `tools/gui/test_icone_image.rs` l'inclut tel quel.
//!
//! # Pourquoi
//!
//! `assets.rs` sait ouvrir une image, mais le bureau ne savait que la REDUIRE
//! (moyenne de blocs, depuis la plus grande taille) et seulement vers un carre.
//! Une icone tierce -- celle d'un paquet, fournie par son editeur -- arrive a
//! une taille et une forme que nous ne choisissons pas : 128 px, 256 px, un
//! rectangle, un disque. Trois regles :
//!
//!   * JAMAIS de deformation : l'image est cadree (`cadre`) dans la cellule,
//!     centree, rapport d'aspect conserve ;
//!   * l'echelle se fait sur l'alpha PREMULTIPLIE, sinon une icone a bord
//!     transparent grise ou sale son contour ; reduction par surface couverte,
//!     agrandissement bilineaire ;
//!   * une image decodee est gardee, mais dans un budget : un paquet hostile ne
//!     doit pas pouvoir remplir la memoire du bureau avec des icones.
//!
//! Les pixels sont du `0xAARRGGBB` non premultiplie, comme `assets::Image`.

use alloc::vec;
use alloc::vec::Vec;

/// Forme d'une icone, telle que le dock et le lanceur doivent la traiter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Forme {
    Carree,
    Rectangulaire,
    Circulaire,
}

impl Forme {
    fn code(self) -> u8 {
        match self {
            Forme::Carree => 0,
            Forme::Rectangulaire => 1,
            Forme::Circulaire => 2,
        }
    }
}

/// Cote en pixels PHYSIQUES d'une icone de `logique` pixels a l'echelle
/// `echelle_pct` (100 = 1x, 150 = 1,5x, 200 = 2x). Jamais nul.
pub fn physique(logique: usize, echelle_pct: u32) -> usize {
    ((logique * echelle_pct.max(1) as usize + 50) / 100).max(1)
}

/// La taille fabriquee a partir de laquelle reduire : la plus petite qui couvre
/// `voulue` (reduire une grande image est net, agrandir une petite ne l'est
/// pas), sinon la plus grande. `tailles` n'a pas besoin d'etre triee.
pub fn source_proche(tailles: &[usize], voulue: usize) -> Option<usize> {
    let mut couvrante: Option<usize> = None;
    let mut max: Option<usize> = None;
    for &t in tailles {
        if t >= voulue && couvrante.map_or(true, |c| t < c) {
            couvrante = Some(t);
        }
        if max.map_or(true, |m| t > m) {
            max = Some(t);
        }
    }
    couvrante.or(max)
}

/// Cadre `(x, y, l, h)` de l'image `sl x sh` dans une cellule `cl x ch` :
/// contenue entierement, centree, rapport d'aspect conserve.
pub fn cadre(sl: usize, sh: usize, cl: usize, ch: usize) -> (usize, usize, usize, usize) {
    if sl == 0 || sh == 0 || cl == 0 || ch == 0 {
        return (0, 0, 0, 0);
    }
    let (l, h) = if sl * ch >= sh * cl {
        (cl, (sh * cl / sl).max(1))
    } else {
        ((sl * ch / sh).max(1), ch)
    };
    ((cl - l.min(cl)) / 2, (ch - h.min(ch)) / 2, l.min(cl), h.min(ch))
}

/// Poids de reechantillonnage d'un axe : pour chaque pixel d'arrivee, les
/// pixels source concernes et leur poids (entiers ; la somme sert de diviseur).
fn poids(sn: usize, dn: usize) -> Vec<Vec<(usize, u64)>> {
    let mut sortie = Vec::with_capacity(dn);
    for d in 0..dn {
        let mut liste = Vec::new();
        if dn >= sn {
            // Agrandissement : bilineaire, centres de pixels alignes.
            let p2 = ((2 * d + 1) * sn) as i64 - dn as i64; // unites de 1/(2 dn)
            let pas = (2 * dn) as i64;
            let i0 = p2.div_euclid(pas);
            let frac = p2.rem_euclid(pas) as u64;
            let bas = i0.clamp(0, sn as i64 - 1) as usize;
            let haut = (i0 + 1).clamp(0, sn as i64 - 1) as usize;
            liste.push((bas, 2 * dn as u64 - frac));
            liste.push((haut, frac));
        } else {
            // Reduction : surface couverte, en unites de 1/dn de pixel source.
            let (debut, fin) = (d * sn, (d + 1) * sn);
            let premier = debut / dn;
            let dernier = ((fin + dn - 1) / dn).min(sn);
            for i in premier..dernier {
                let (a, b) = (i * dn, (i + 1) * dn);
                let recouvre = fin.min(b).saturating_sub(debut.max(a));
                if recouvre > 0 {
                    liste.push((i, recouvre as u64));
                }
            }
        }
        sortie.push(liste);
    }
    sortie
}

/// Redimensionne `src` (`sl x sh`) en `dl x dh`, alpha premultiplie.
pub fn redimensionne(src: &[u32], sl: usize, sh: usize, dl: usize, dh: usize) -> Vec<u32> {
    if sl == 0 || sh == 0 || dl == 0 || dh == 0 || src.len() < sl * sh {
        return vec![0; dl * dh];
    }
    if sl == dl && sh == dh {
        return src[..sl * sh].to_vec();
    }
    // Passe horizontale : (sr, sg, sb, sa) = somme(poids * alpha * canal), somme(poids * alpha),
    // gardes avec le poids total de la passe.
    let px = poids(sl, dl);
    let mut inter: Vec<[u64; 4]> = vec![[0; 4]; dl * sh];
    let mut total_h = 1u64;
    for y in 0..sh {
        for (x, liste) in px.iter().enumerate() {
            let mut acc = [0u64; 4];
            let mut w_tot = 0u64;
            for &(i, w) in liste {
                let p = src[y * sl + i];
                let a = (p >> 24) as u64;
                acc[0] += w * a * ((p >> 16) & 0xff) as u64;
                acc[1] += w * a * ((p >> 8) & 0xff) as u64;
                acc[2] += w * a * (p & 0xff) as u64;
                acc[3] += w * a;
                w_tot += w;
            }
            total_h = w_tot.max(1);
            inter[y * dl + x] = acc;
        }
    }
    // Passe verticale.
    let py = poids(sh, dh);
    let mut sortie = vec![0u32; dl * dh];
    for (y, liste) in py.iter().enumerate() {
        let w_v: u64 = liste.iter().map(|&(_, w)| w).sum::<u64>().max(1);
        for x in 0..dl {
            let mut acc = [0u64; 4];
            for &(j, w) in liste {
                let v = inter[j * dl + x];
                for k in 0..4 {
                    acc[k] += w * v[k];
                }
            }
            let sa = acc[3];
            if sa == 0 {
                continue;
            }
            let a = (sa + (total_h * w_v) / 2) / (total_h * w_v);
            let c = |s: u64| ((s + sa / 2) / sa).min(255) as u32;
            sortie[y * dl + x] = ((a.min(255) as u32) << 24) | (c(acc[0]) << 16) | (c(acc[1]) << 8) | c(acc[2]);
        }
    }
    sortie
}

/// Forme probable d'une image : rectangle si le rapport d'aspect s'ecarte de
/// plus de 5 %, disque si la surface opaque remplit ~pi/4 de sa boite et que
/// les coins sont vides, carre sinon.
pub fn detecte(src: &[u32], sl: usize, sh: usize) -> Forme {
    if sl == 0 || sh == 0 || src.len() < sl * sh {
        return Forme::Carree;
    }
    if sl.abs_diff(sh) * 20 > sl.max(sh) {
        return Forme::Rectangulaire;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (sl, sh, 0usize, 0usize);
    let mut opaques = 0usize;
    for y in 0..sh {
        for x in 0..sl {
            if src[y * sl + x] >> 24 >= 128 {
                opaques += 1;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if opaques == 0 || x1 <= x0 || y1 <= y0 {
        return Forme::Carree;
    }
    let (bl, bh) = (x1 - x0, y1 - y0);
    if bl.abs_diff(bh) * 20 > bl.max(bh) {
        return Forme::Rectangulaire;
    }
    let coins_vides = [(x0, y0), (x1 - 1, y0), (x0, y1 - 1), (x1 - 1, y1 - 1)]
        .iter()
        .all(|&(x, y)| src[y * sl + x] >> 24 < 128);
    // Rapport surface opaque / boite, en pour-mille : pi/4 = 785.
    let remplissage = opaques * 1000 / (bl * bh);
    if coins_vides && (700..=860).contains(&remplissage) {
        Forme::Circulaire
    } else {
        Forme::Carree
    }
}

/// Multiplie l'alpha par la couverture d'un disque inscrit (bord lisse sur ~1 px).
pub fn masque_circulaire(pixels: &mut [u32], cote: usize) {
    if cote == 0 || pixels.len() < cote * cote {
        return;
    }
    // Coordonnees en demi-pixels : centre = cote, rayon = cote.
    let r2 = (cote * cote) as i64;
    for y in 0..cote {
        for x in 0..cote {
            let (dx, dy) = ((2 * x + 1) as i64 - cote as i64, (2 * y + 1) as i64 - cote as i64);
            let d2 = dx * dx + dy * dy;
            // Couverture lineaire sur la bande [r-1, r] en pixels (= [r-2, r] en demi-pixels).
            let couverture = if d2 <= (cote as i64 - 2).max(0).pow(2) {
                255
            } else if d2 >= r2 {
                0
            } else {
                // Pres du bord, r - d ~ (r2 - d2) / (2 r) demi-pixels ; bande de 2.
                let reste = (r2 - d2) as u64;
                (reste * 255 / (4 * cote as u64).max(1)).min(255) as u32
            };
            let p = &mut pixels[y * cote + x];
            let a = (*p >> 24) * couverture / 255;
            *p = (*p & 0x00ff_ffff) | (a << 24);
        }
    }
}

/// Prepare une icone `cote x cote` (pixels physiques) : image cadree sans
/// deformation, centree, bord transparent ; masque rond si la forme l'est.
/// `forme` : celle que l'appelant impose, sinon la forme detectee.
pub fn rend(src: &[u32], sl: usize, sh: usize, cote: usize, forme: Option<Forme>) -> Vec<u32> {
    let mut sortie = vec![0u32; cote * cote];
    let (x, y, l, h) = cadre(sl, sh, cote, cote);
    if l == 0 || h == 0 {
        return sortie;
    }
    let petite = redimensionne(src, sl, sh, l, h);
    for ligne in 0..h {
        let d = (y + ligne) * cote + x;
        sortie[d..d + l].copy_from_slice(&petite[ligne * l..(ligne + 1) * l]);
    }
    if forme.unwrap_or_else(|| detecte(src, sl, sh)) == Forme::Circulaire {
        masque_circulaire(&mut sortie, cote);
    }
    sortie
}

/// Empreinte FNV-1a 64 bits : identite d'une source dans le cache.
pub fn empreinte(octets: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &o in octets {
        h ^= o as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Cle d'une icone preparee.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cle {
    pub source: u64,
    pub cote: u16,
    pub forme: u8,
}

impl Cle {
    pub fn neuve(source: u64, cote: usize, forme: Option<Forme>) -> Cle {
        // 255 = forme detectee.
        Cle { source, cote: cote.min(u16::MAX as usize) as u16, forme: forme.map_or(255, Forme::code) }
    }
}

/// Cache d'icones preparees, borne en nombre de pixels, vide par anciennete.
pub struct Cache {
    entrees: Vec<(Cle, u64, Vec<u32>)>,
    budget: usize,
    utilise: usize,
    horloge: u64,
}

impl Cache {
    pub const fn neuf(budget_pixels: usize) -> Cache {
        Cache { entrees: Vec::new(), budget: budget_pixels, utilise: 0, horloge: 0 }
    }

    pub fn len(&self) -> usize {
        self.entrees.len()
    }

    pub fn pixels_utilises(&self) -> usize {
        self.utilise
    }

    /// L'icone `cle`, calculee par `fabrique` au premier appel. `None` si la
    /// fabrique echoue (retenu : une icone illisible n'est decodee qu'une fois,
    /// pas a chaque image affichee) ou si l'icone depasse a elle seule le budget (elle est
    /// alors refusee plutot que de vider tout le cache pour rien).
    pub fn obtient(&mut self, cle: Cle, fabrique: impl FnOnce() -> Option<Vec<u32>>) -> Option<&[u32]> {
        self.horloge += 1;
        let tick = self.horloge;
        if let Some(i) = self.entrees.iter().position(|e| e.0 == cle) {
            self.entrees[i].1 = tick;
            return Some(self.entrees[i].2.as_slice()).filter(|p| !p.is_empty());
        }
        let pixels = fabrique().unwrap_or_default();
        if pixels.len() > self.budget {
            return None;
        }
        while self.utilise + pixels.len() > self.budget {
            let ancien = self.entrees.iter().enumerate().min_by_key(|(_, e)| e.1).map(|(i, _)| i)?;
            self.utilise -= self.entrees.swap_remove(ancien).2.len();
        }
        self.utilise += pixels.len();
        self.entrees.push((cle, tick, pixels));
        self.entrees.last().map(|e| e.2.as_slice()).filter(|p| !p.is_empty())
    }
}
