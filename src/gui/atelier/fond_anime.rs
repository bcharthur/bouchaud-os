//! Fond vivant (BOUCHAUD_FOND_VIVANT_V1) : la soie ondule et suit la souris.
//!
//! ENTREE : l'image du fond, le temps, la position du pointeur.
//! SORTIE : les memes pixels, deplaces verticalement de quelques points.
//!
//! Un CHAMP de deplacement est calcule sur une grille de 32 points, puis
//! interpole. Chaque point de l'ecran lit l'image un peu plus haut ou plus bas.
//! Il porte une HOULE : une surface simulee, que le passage de la souris creuse
//! et que les clics font rayonner. Les plis de `soie` la partagent ; quand une
//! seule image est disponible (GPU, memoire courte), deux vagues lentes s'y
//! ajoutent et elle se deforme d'un bloc. Tout est en entiers, sans allocation
//! par trame. Le deplacement est nul sous la barre du haut et sous le dock :
//! leur verre n'a pas a etre recalcule.

extern crate alloc;
use alloc::vec::Vec;

/// Cote d'une maille de la grille.
pub const MAILLE: usize = 32;
/// Largeur d'un segment de `soie` : une demi-maille.
pub const PAS: usize = 16;
/// Bandes immobiles, en haut et en bas.
pub const MARGE_HAUT: usize = 48;
pub const MARGE_BAS: usize = 104;
/// Hauteur sur laquelle le mouvement monte de zero a son plein.
const FONDU: i32 = 260;
/// Rayon d'influence du pointeur.
const RAYON: i64 = 520;
/// Une trame toutes les 33 ms au repos, 16 ms quand la souris bouge.
pub const PERIODE_CALME_NS: u64 = 33_000_000;
pub const PERIODE_VIVE_NS: u64 = 16_000_000;
/// Au-dessus, un canal multiplie par `GAIN_MAX` deborderait de seize bits.
pub const CANAL_MAX: u32 = 210;
pub const GAIN_NEUTRE: i32 = 256;
const GAIN_MAX: i32 = 312;
const GAIN_MIN: i32 = 190;
/// L'eclairage loin du pointeur, et ce que le pointeur ajoute sous lui.
const GAIN_LOIN: i32 = 246;
const GAIN_PROCHE: i32 = 52;

/// Sinus en Q8 ; `angle` : 65536 par tour. Approximation de Bhaskara.
pub fn sinus(angle: i64) -> i32 {
    let a = angle.rem_euclid(65536);
    let (t, signe) = if a < 32768 { (a, 1) } else { (a - 32768, -1) };
    let p = t * (32768 - t);
    (signe * (256 * 4 * p / (5 * 32768 * 32768 / 4 - p))) as i32
}

/// Palier doux de 0 a 256.
pub fn palier(v: i32, largeur: i32) -> i32 {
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

/// La surface que la souris agite : hauteurs et vitesses (points, Q12) sur la
/// grille du champ. Equation des ondes amortie, un pas toutes les 10 ms.
struct Houle { l: usize, h: usize, z: Vec<i32>, v: Vec<i32>, reste_ms: u64 }

impl Houle {
    const PAS_MS: u64 = 10;
    fn neuve(l: usize, h: usize) -> Self {
        Houle { l, h, z: alloc::vec![0; l * h], v: alloc::vec![0; l * h], reste_ms: 0 }
    }

    /// Pousse la surface de `force` (Q12 par pas) autour de `(x, y)`, en points.
    fn pousse(&mut self, x: i64, y: i64, rayon: i64, force: i64) {
        let m = MAILLE as i64;
        for j in ((y - rayon) / m).max(0)..=((y + rayon) / m + 2).min(self.h as i64 - 1) {
            for i in ((x - rayon) / m).max(0)..=((x + rayon) / m + 1).min(self.l as i64 - 1) {
                let (dx, dy) = (i * m - x, (j - 1) * m - y);
                let r2 = dx * dx + dy * dy;
                if r2 >= rayon * rayon { continue; }
                let p = 256 - r2 * 256 / (rayon * rayon);
                self.v[j as usize * self.l + i as usize] += (force * (p * p / 256) / 256) as i32;
            }
        }
    }

    fn avance(&mut self, ms: u64) {
        self.reste_ms += ms;
        while self.reste_ms >= Self::PAS_MS {
            self.reste_ms -= Self::PAS_MS;
            self.pas();
        }
    }

    fn pas(&mut self) {
        let l = self.l;
        for j in 1..self.h - 1 {
            for i in 0..l {
                // Les bords gauche et droit renvoient l'onde, les autres l'avalent.
                let (g, d) = (i.max(1) - 1, (i + 1).min(l - 1));
                let r = j * l;
                let z = &self.z;
                let croix = z[r + g] + z[r + d] + z[r - l + i] + z[r + l + i];
                let coins = z[r - l + g] + z[r - l + d] + z[r + l + g] + z[r + l + d];
                let rappel = (4 * croix + coins - 20 * z[r + i]) / 6;
                let v = self.v[r + i] + rappel * 26 / 1024 - z[r + i] / 512;
                self.v[r + i] = v - v / 56;
            }
        }
        for (z, v) in self.z.iter_mut().zip(&self.v) {
            // Au-dela, l'etoffe se replierait sur elle-meme.
            *z = (*z + v).clamp(-52 << 12, 52 << 12);
        }
    }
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
    /// Pointeur brut de la trame precedente, et son elan : points (Q8) par
    /// 10 ms. `None` avant la premiere trame.
    avant: Option<(i64, i64)>,
    elan: (i64, i64),
    pas_ms: u64,
    houle: Houle,
    /// Des clics a faire rayonner.
    clics: u32,
    goutte_ms: u64,
    /// L'image se deforme d'un bloc : le champ y ajoute ses propres vagues.
    pub seule: bool,
    /// Huit points a la fois. A n'armer que si le processeur ET le noyau
    /// gerent AVX2 ; les pixels sont les memes, au bit pres.
    pub avx2: bool,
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
            avant: None, elan: (0, 0), pas_ms: 0,
            houle: Houle::neuve(colonnes, lignes),
            clics: 0, goutte_ms: 3_000, seule: true,
            avx2: false,
        }
    }

    pub fn est_pour(&self, largeur: usize, hauteur: usize) -> bool {
        self.largeur == largeur && self.hauteur == hauteur
    }

    pub fn prochaine_ns(&self) -> u64 { self.prochaine_ns }
    pub fn temps_ms(&self) -> u64 { self.temps_ms }
    pub fn pas_ms(&self) -> u64 { self.pas_ms }
    pub fn pointeur(&self) -> (i64, i64) { (self.px >> 8, self.py >> 8) }
    pub fn elan(&self) -> (i64, i64) { self.elan }
    /// Un clic : l'onde partira du pointeur a la prochaine trame.
    pub fn clique(&mut self) { self.clics = (self.clics + 1).min(3); }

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
        self.px += (cx - self.px) * pas / (pas + 110);
        self.py += (cy - self.py) * pas / (pas + 110);
        self.pas_ms = ecoule;
        self.agite(cx, cy, ecoule);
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

    /// La souris creuse un sillage la ou elle passe ; un clic frappe la surface.
    fn agite(&mut self, cx: i64, cy: i64, ecoule: u64) {
        let (ax, ay) = self.avant.replace((cx, cy)).unwrap_or((cx, cy));
        let (dx, dy) = (cx - ax, cy - ay);
        self.elan = if ecoule == 0 { (0, 0) } else { (dx * 10 / ecoule as i64, dy * 10 / ecoule as i64) };
        let long = dx.abs().max(dy.abs()) >> 8;
        if long > 0 {
            // Le long du trajet : un geste rapide ne saute pas de maille.
            let coups = (long / 24 + 1).min(24);
            let force = long.min(420) * 60 / coups;
            for k in 1..=coups {
                self.houle.pousse((ax + dx * k / coups) >> 8, (ay + dy * k / coups) >> 8, 130, force);
            }
        }
        for _ in 0..core::mem::take(&mut self.clics) {
            self.houle.pousse(cx >> 8, cy >> 8, 180, -30_000);
        }
        // Sans personne, une goutte tombe de temps en temps.
        if self.temps_ms >= self.goutte_ms {
            let h = self.temps_ms.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let ou = |s: u32, n: usize| ((h >> s & 0xffff) as usize * n >> 16) as i64;
            self.houle.pousse(ou(16, self.largeur), ou(32, self.hauteur), 160, -12_000);
            self.goutte_ms = self.temps_ms + 2_600 + (h >> 48) / 20;
        }
        self.houle.avance(ecoule);
    }

    /// Le champ commun (deplacement, gain) resserre a des colonnes de 16
    /// points, `n` par rangee : une courbe, et non des cordes de 32 points.
    pub fn resserre(&self, n: usize, sortie: &mut Vec<(i32, i32)>) {
        sortie.clear();
        for rangee in self.noeuds.chunks_exact(self.colonnes) {
            let en = |i: i32| rangee[i.clamp(0, self.colonnes as i32 - 1) as usize];
            sortie.extend((0..n as i32).map(|c| {
                let i = c / 2;
                if c % 2 == 0 { return (en(i).d, en(i).g); }
                let (a, b, e, f) = (en(i - 1), en(i), en(i + 1), en(i + 2));
                ((9 * (b.d + e.d) - a.d - f.d) / 16, (9 * (b.g + e.g) - a.g - f.g) / 16)
            }));
        }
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
            let (dx, dy) = (x - px, y - py);
            let r2 = dx * dx + dy * dy;
            let proche = if r2 < RAYON * RAYON {
                let p = 256 - r2 * 256 / (RAYON * RAYON);
                (p * p / 256) as i32
            } else { 0 };
            let bord = palier(y as i32 - MARGE_HAUT as i32 - 2 * MAILLE as i32, FONDU)
                * palier(self.hauteur as i32 - MARGE_BAS as i32 - 2 * MAILLE as i32 - y as i32, FONDU) / 256;
            let z = &self.houle.z;
            // Une bosse sous le pointeur, puis la houle (Q12 -> Q8), adoucie :
            // plus elle est haute, moins elle monte.
            let creux = z[i] as i64;
            let houle = (creux * (80 << 12) / ((80 << 12) + creux.abs()) / 16) as i32;
            // D'un seul bloc, l'image supporte moins : ses plis s'etirent.
            let (bosse, eclat, rabais) = if self.seule { (12, 14, 2) } else { (30, GAIN_PROCHE, 1) };
            let mut brut = proche * bosse + houle / rabais;
            if self.seule {
                let a = sinus(x * 62000 / l + y * 21000 / h + t * 65536 / 17_000 + derive);
                let b = sinus(x * 127_000 / l - y * 48000 / h - t * 65536 / 11_000 + derive * 2);
                brut += a * 11 + b * 6;
            }
            noeud.d = brut * bord / 256;
            // La lumiere : autour du pointeur, sur le flanc des ondes, et un
            // reflet qui traverse l'etoffe en biais.
            let c = i % self.colonnes;
            let pente = z[i + (c + 1 < self.colonnes) as usize] - z[i - (c > 0) as usize]
                + z[i.saturating_sub(self.colonnes)] - z[(i + self.colonnes).min(z.len() - 1)];
            let reflet = sinus(x * 70_000 / l + y * 30_000 / h - t * 65536 / 12_000);
            let flanc = pente as i64 * 64 / (56_000 + pente.unsigned_abs() as i64);
            let ambiance = if self.seule { 0 } else { GAIN_LOIN - GAIN_NEUTRE + reflet * 9 / 256 };
            let g = ambiance + eclat * proche / 256 + flanc as i32 / rabais;
            noeud.g = (GAIN_NEUTRE + g * bord / 256).clamp(GAIN_MIN, GAIN_MAX - 4);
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

    /// Colonnes de la grille.
    pub fn colonnes(&self) -> usize { self.colonnes }

    /// Ce que `ligne` lit, pour un autre calculateur : les poids des 32 rangs
    /// d'une maille, puis `(deplacement, gain)` de chaque noeud.
    pub fn table(&self) -> impl Iterator<Item = i32> + '_ {
        (0..MAILLE as i32).flat_map(catmull_rom).chain(self.noeuds.iter().flat_map(|n| [n.d, n.g]))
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
            let sortie_segment = &mut sortie[fait..fait + fin - x];
            if (d0, d1) == (0, 0) && g0 == GAIN_NEUTRE * m && g1 == g0 {
                P::copie(&image[y * l + x..y * l + fin], sortie_segment);
            } else {
                let fx = (x % MAILLE) as i32;
                // Q8 * 32 * 32 : les pas d'une colonne a l'autre sont exacts.
                let d = d0 * (m - fx) + d1 * fx;
                let g = g0 * (m - fx) + g1 * fx;
                segment(image, l, h, x, y, d, d1 - d0, g, g1 - g0, self.avx2, sortie_segment);
            }
            fait += fin - x;
        }
    }
}

/// Un segment droit d'une ligne : `d` (Q18) est le deplacement vertical du
/// premier point et `g` (Q10 x 256) son gain ; les pas valent d'un point au
/// suivant.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn segment<P: Pixel>(image: &[P], l: usize, h: usize, x: usize, y: usize,
                         d: i32, pas_d: i32, g: i32, pas_g: i32, avx2: bool, sortie: &mut [u32]) {
    assert!(image.len() >= l * h && x + sortie.len() <= l && y < h);
    if sortie.is_empty() { return; }
    // Borner les deux pixels extremes du segment affine, y compris pour un
    // clip qui commence au milieu d'une maille.
    let dernier = d + pas_d * (sortie.len() as i32 - 1);
    let faits = match P::compact(image) {
        // Le bloc serre lit une rangee de plus que le chemin scalaire.
        Some(i) if avx2 && lignes_valides(y, h - 1, d, dernier) => {
            let faits = sortie.len() & !7;
            // SAFETY : AVX2 atteste par l'appelant ; rangees prouvees.
            unsafe {
                if pas_d.unsigned_abs() < (1 << 18) / 8 {
                    segment_avx2(i, l, x, y, d, pas_d, g, pas_g, &mut sortie[..faits]);
                } else {
                    segment_raide_avx2(i, l, x, y, d, pas_d, g, pas_g, &mut sortie[..faits]);
                }
            }
            faits
        }
        _ => 0,
    };
    let (x, sortie) = (x + faits, &mut sortie[faits..]);
    let (mut d, mut g) = (d + pas_d * faits as i32, g + pas_g * faits as i32);
    if sortie.is_empty() {
    } else if lignes_valides(y, h, d, dernier) {
        // SAFETY : les deux rangees de chaque pixel sont dans l'image ;
        // `x + k < l` puisque le segment est dans la ligne.
        unsafe { segment_borne(image, l, x, y, d, pas_d, g, pas_g, sortie) };
    } else {
        for (k, p) in sortie.iter_mut().enumerate() {
            let pos = ((y as i32) << 8) + (d >> 10);
            let r = (pos >> 8).clamp(0, h as i32 - 2) as usize;
            let i = r * l + x + k;
            *p = P::compose(image[i], image[i + l], (pos & 255) as u32, (g >> 10) as u32);
            d += pas_d;
            g += pas_g;
        }
    }
}

/// Poids Catmull-Rom des rangees -1, 0, 1, 2 pour `f`/32, en 1/1024.
pub fn catmull_rom(f: i32) -> [i32; 4] {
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
    /// L'image en points de 32 bits, la seule forme que lit `segment_avx2`.
    fn compact(_: &[Self]) -> Option<&[u32]> { None }
    fn copie(src: &[Self], dst: &mut [u32]);
    fn compose(a: Self, b: Self, f: u32, gain: u32) -> u32;
    fn neutre(u: Self, v: Self, f: u32) -> u32;
}

impl Pixel for u32 {
    fn compact(image: &[Self]) -> Option<&[u32]> { Some(image) }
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

// Trois voies de 16 bits. Le plafonnement garantit 210 * 312 < 65536.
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

/// `segment_borne`, huit points a la fois. En assembleur : le noyau est compile
/// sans virgule flottante, donc sans registres vectoriels.
///
/// Poids : `wb = gain * f >> 8`, `wa = gain - wb`, comme `melange`. Deux facons
/// de lire les deux rangees de chaque point (`ymm6`, `ymm7`) :
/// - serree : a moins d'un huitieme de rangee par point, huit points chevauchent
///   au plus deux rangees de depart ; trois rangees contigues suffisent ;
/// - raide : chaque point va chercher la sienne.
///
/// # Safety
/// AVX2 utilisable, `sortie.len()` multiple de 8, rangees `y + (d >> 18)` a
/// `+ 2` dans l'image sur tout le segment.
macro_rules! segment_vectoriel { ($nom:ident, $($lecture:literal),+ $(,)?) => {
#[allow(clippy::too_many_arguments)]
#[inline]
unsafe fn $nom(image: &[u32], l: usize, x: usize, y: usize,
                       d: i32, pas_d: i32, g: i32, pas_g: i32, sortie: &mut [u32]) {
    static RAMPE: [i32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
    if sortie.len() < 8 {
        return;
    }
    let base = image.as_ptr().add(y * l + x);
    core::arch::asm!(
        "vmovdqu ymm15, [{rampe}]",
        "vmovd xmm0, {d:e}", "vpbroadcastd ymm0, xmm0",
        "vmovd xmm1, {pd:e}", "vpbroadcastd ymm1, xmm1",
        "vmovd xmm2, {g:e}", "vpbroadcastd ymm2, xmm2",
        "vmovd xmm3, {pg:e}", "vpbroadcastd ymm3, xmm3",
        "vpmulld ymm4, ymm1, ymm15", "vpaddd ymm0, ymm0, ymm4", // d par point
        "vpmulld ymm4, ymm3, ymm15", "vpaddd ymm2, ymm2, ymm4", // gain par point
        "vpslld ymm1, ymm1, 3", "vpslld ymm3, ymm3, 3",
        "vpcmpeqd ymm14, ymm14, ymm14", "vpsrld ymm13, ymm14, 24", // 0x000000ff
        "vpsrlw ymm14, ymm14, 8",                                  // 0x00ff00ff
        "vmovd xmm10, {l:e}", "vpbroadcastd ymm10, xmm10",
        "2:",
        $($lecture,)+
        // Poids, sur les deux moities de chaque mot de 32 bits.
        "vpsrld ymm5, ymm0, 10", "vpand ymm5, ymm5, ymm13",
        "vpsrad ymm4, ymm2, 10", "vpmaddwd ymm5, ymm5, ymm4", "vpsrld ymm5, ymm5, 8",
        "vpsubd ymm4, ymm4, ymm5",
        "vpslld ymm8, ymm5, 16", "vpor ymm5, ymm5, ymm8",
        "vpslld ymm8, ymm4, 16", "vpor ymm4, ymm4, ymm8",
        // Rouge et bleu.
        "vpand ymm8, ymm6, ymm14", "vpmullw ymm8, ymm8, ymm4",
        "vpand ymm9, ymm7, ymm14", "vpmullw ymm9, ymm9, ymm5",
        "vpaddw ymm8, ymm8, ymm9", "vpsrlw ymm8, ymm8, 8",
        // Vert ; l'octet de poids fort sort nul.
        "vpsrlw ymm6, ymm6, 8", "vpand ymm6, ymm6, ymm13", "vpmullw ymm6, ymm6, ymm4",
        "vpsrlw ymm7, ymm7, 8", "vpand ymm7, ymm7, ymm13", "vpmullw ymm7, ymm7, ymm5",
        "vpaddw ymm6, ymm6, ymm7", "vpandn ymm6, ymm14, ymm6",
        "vpor ymm8, ymm8, ymm6", "vmovdqu [{dst}], ymm8",
        "vpaddd ymm0, ymm0, ymm1", "vpaddd ymm2, ymm2, ymm3",
        "add {bas:e}, {pd8:e}", "add {src}, 32", "add {dst}, 32",
        "sub {n}, 1", "jnz 2b",
        "vzeroupper",
        rampe = in(reg) RAMPE.as_ptr(), d = in(reg) d, pd = in(reg) pas_d,
        g = in(reg) g, pg = in(reg) pas_g, pd8 = in(reg) pas_d * 8,
        bas = inout(reg) d + (pas_d * 7).min(0) => _,
        src = inout(reg) base => _, dst = inout(reg) sortie.as_mut_ptr() => _,
        pas = in(reg) l * 4, l = in(reg) l, n = inout(reg) sortie.len() / 8 => _, r = out(reg) _,
        out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _,
        out("xmm5") _, out("xmm6") _, out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _,
        out("xmm13") _, out("xmm14") _, out("xmm15") _, options(nostack));
}
} }
segment_vectoriel!(segment_avx2,
    // Premiere rangee du bloc : celle du plus petit deplacement.
    "movsxd {r}, {bas:e}", "sar {r}, 18",
    "vmovd xmm5, {r:e}", "vpbroadcastd ymm5, xmm5",
    "imul {r}, {pas}", "add {r}, {src}",
    "vmovdqu ymm6, [{r}]", "vmovdqu ymm7, [{r} + {pas}]", "vmovdqu ymm8, [{r} + 2*{pas}]",
    "vpsrad ymm4, ymm0, 18", "vpcmpgtd ymm4, ymm4, ymm5",
    "vpblendvb ymm6, ymm6, ymm7, ymm4", "vpblendvb ymm7, ymm7, ymm8, ymm4",
);
segment_vectoriel!(segment_raide_avx2,
    "lea {r}, [{src} + {pas}]",
    "vpsrad ymm4, ymm0, 18", "vpmulld ymm4, ymm4, ymm10", "vpaddd ymm4, ymm4, ymm15",
    "vpcmpeqd ymm8, ymm8, ymm8", "vpcmpeqd ymm9, ymm9, ymm9",
    "vpgatherdd ymm6, [{src} + 4*ymm4], ymm8", "vpgatherdd ymm7, [{r} + 4*ymm4], ymm9",
);

/// Des segments de `PAS` points d'affilee, d'un seul trait : `d` et `g`
/// donnent le deplacement et le gain (Q8) a chaque noeud, extremes compris.
/// Memes pixels que `segment` appele sur chacun, sans en payer l'appel.
///
/// # Safety
/// Comme `segment_avx2`, pour chaque segment ; `d.len() == g.len()`, un de
/// plus que de segments ; `sortie` les contient tous.
macro_rules! bande_vectorielle { ($nom:ident, $($lecture:literal),+ $(,)?) => {
#[allow(clippy::too_many_arguments)]
pub unsafe fn $nom(image: &[u32], l: usize, x: usize, y: usize, d: &[i32], g: &[i32], sortie: &mut [u32]) {
    static RAMPE: [i32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
    let n = d.len() - 1;
    assert!(n > 0 && g.len() == n + 1 && sortie.len() == n * PAS);
    core::arch::asm!(
        "vmovdqu ymm15, [{rampe}]", "vmovd xmm10, {l:e}", "vpbroadcastd ymm10, xmm10",
        "vpcmpeqd ymm14, ymm14, ymm14", "vpsrld ymm13, ymm14, 24", "vpsrlw ymm14, ymm14, 8",
        "2:",
        // d, puis d par point et par huit points ; de meme le gain.
        "vpbroadcastd ymm0, [{d}]", "vpbroadcastd ymm1, [{d} + 4]", "vpsubd ymm1, ymm1, ymm0",
        "vpmulld ymm4, ymm1, ymm15", "vpslld ymm0, ymm0, 10", "vpslld ymm4, ymm4, 6", "vpaddd ymm0, ymm0, ymm4", "vpslld ymm1, ymm1, 9",
        "vpbroadcastd ymm2, [{g}]", "vpbroadcastd ymm3, [{g} + 4]", "vpsubd ymm3, ymm3, ymm2",
        "vpmaddwd ymm4, ymm3, ymm15", "vpslld ymm2, ymm2, 10", "vpslld ymm4, ymm4, 6", "vpaddd ymm2, ymm2, ymm4", "vpslld ymm3, ymm3, 9",
        // La plus haute rangee des huit premiers points, en Q12.
        "mov {bas:e}, [{d}]", "mov {pd8:e}, [{d} + 4]", "sub {pd8:e}, {bas:e}",
        "imul {r:e}, {pd8:e}, 7", "mov {m:e}, {r:e}", "sar {m:e}, 31", "and {r:e}, {m:e}",
        "shl {bas:e}, 4", "add {bas:e}, {r:e}", "shl {pd8:e}, 3",
        ".rept 2",
        $($lecture,)+
        "vpsrld ymm5, ymm0, 10", "vpand ymm5, ymm5, ymm13",
        "vpsrad ymm4, ymm2, 10", "vpmaddwd ymm5, ymm5, ymm4", "vpsrld ymm5, ymm5, 8", "vpsubd ymm4, ymm4, ymm5",
        "vpslld ymm8, ymm5, 16", "vpor ymm5, ymm5, ymm8", "vpslld ymm8, ymm4, 16", "vpor ymm4, ymm4, ymm8",
        "vpand ymm8, ymm6, ymm14", "vpmullw ymm8, ymm8, ymm4", "vpand ymm9, ymm7, ymm14", "vpmullw ymm9, ymm9, ymm5",
        "vpaddw ymm8, ymm8, ymm9", "vpsrlw ymm8, ymm8, 8",
        "vpsrlw ymm6, ymm6, 8", "vpand ymm6, ymm6, ymm13", "vpmullw ymm6, ymm6, ymm4",
        "vpsrlw ymm7, ymm7, 8", "vpand ymm7, ymm7, ymm13", "vpmullw ymm7, ymm7, ymm5",
        "vpaddw ymm6, ymm6, ymm7", "vpandn ymm6, ymm14, ymm6", "vpor ymm8, ymm8, ymm6", "vmovdqu [{dst}], ymm8",
        "vpaddd ymm0, ymm0, ymm1", "vpaddd ymm2, ymm2, ymm3",
        "add {bas:e}, {pd8:e}", "add {src}, 32", "add {dst}, 32",
        ".endr",
        "add {d}, 4", "add {g}, 4", "sub {n}, 1", "jnz 2b",
        "vzeroupper",
        rampe = in(reg) RAMPE.as_ptr(), l = in(reg) l, pas = in(reg) l * 4,
        d = inout(reg) d.as_ptr() => _, g = inout(reg) g.as_ptr() => _, n = inout(reg) n => _,
        src = inout(reg) image.as_ptr().add(y * l + x) => _, dst = inout(reg) sortie.as_mut_ptr() => _,
        bas = out(reg) _, pd8 = out(reg) _, r = out(reg) _, m = out(reg) _,
        out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _, out("xmm6") _,
        out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
        options(nostack));
}
} }
bande_vectorielle!(bande_avx2,
    "movsxd {r}, {bas:e}", "sar {r}, 12",
    "vmovd xmm5, {r:e}", "vpbroadcastd ymm5, xmm5",
    "imul {r}, {pas}", "add {r}, {src}",
    "vmovdqu ymm6, [{r}]", "vmovdqu ymm7, [{r} + {pas}]", "vmovdqu ymm8, [{r} + 2*{pas}]",
    "vpsrad ymm4, ymm0, 18", "vpcmpgtd ymm4, ymm4, ymm5",
    "vpblendvb ymm6, ymm6, ymm7, ymm4", "vpblendvb ymm7, ymm7, ymm8, ymm4",
);
bande_vectorielle!(bande_raide_avx2,
    "lea {r}, [{src} + {pas}]",
    "vpsrad ymm4, ymm0, 18", "vpmulld ymm4, ymm4, ymm10", "vpaddd ymm4, ymm4, ymm15",
    "vpcmpeqd ymm8, ymm8, ymm8", "vpcmpeqd ymm9, ymm9, ymm9",
    "vpgatherdd ymm6, [{src} + 4*ymm4], ymm8", "vpgatherdd ymm7, [{r} + 4*ymm4], ymm9",
);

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
