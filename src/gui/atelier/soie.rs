//! « Soie » vivante (BOUCHAUD_FOND_SOIE_V2) : le fond est une pile de plis
//! calcules a partir d'une graine, jamais deux fois la meme a l'allumage.
//!
//! ENTREE : une graine, la taille de l'ecran, le champ du moment (`fond_anime`).
//! SORTIE : des lignes de pixels.
//!
//! Un pli est une texture lisse (sa couleur selon la profondeur sous l'arete),
//! une arete au repos, et un profil d'arete : ombre portee, fondu, fil de
//! lumiere. Deplacer un pli, c'est lire sa texture plus haut ou plus bas pour
//! que l'arete tombe la ou elle doit etre maintenant : chaque pli glisse,
//! ondule et suit la souris pour son compte, et recouvre ceux de derriere.
//! Presque partout un seul pli est visible : le cout reste celui d'une image.
//!
//! La preparation est en flottants pour la geometrie (quelques milliers de
//! points) et en entiers par pixel ; une trame est entierement en entiers.

extern crate alloc;
use alloc::vec::Vec;
use super::fond_anime::{bande_avx2, bande_raide_avx2, catmull_rom, segment, PAS, sinus, Champ, CANAL_MAX, GAIN_NEUTRE, MAILLE, MARGE_BAS, MARGE_HAUT};

/// Hauteur d'un bloc : la place des plis y est droite d'une ligne a l'autre.
const BLOC: usize = 8;
/// Le deplacement le plus grand possible, en lignes : au-dela de cette marge du
/// haut et du bas de l'ecran, aucune lecture ne peut sortir d'une texture.
const PORTEE: usize = 260;
/// Ce que l'arete garde de connu de chaque cote de l'ecran, pour glisser.
const DEBORD: usize = 480;
/// Profil d'une arete : quarts de point, de -48 a +48.
const PROFIL: usize = 384;
const PROFIL_CENTRE: i32 = 192;
/// Les deplacements propres d'un pli montent de zero a leur plein sur cette
/// hauteur, au bord des bandes immobiles.
const FONDU: i32 = 300;
/// Le plus loin qu'un pli aille de lui-meme (Q8).
const PROPRE_MAX: i64 = 112 * 256;
const POUSSIERES: usize = 44;

// ─── Hasard et petites fonctions ──────────────────────────────────────────

struct Des(u64);
impl Des {
    fn brut(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn entre(&mut self, a: f32, b: f32) -> f32 { a + (b - a) * ((self.brut() >> 48) as f32 / 65536.0) }
    fn parmi(&mut self, n: u64) -> u64 { (self.brut() >> 32) % n }
}

/// Sinus de `t` tours.
fn sin(t: f32) -> f32 {
    let t = t - t as i32 as f32;
    let t = if t < 0.0 { t + 1.0 } else { t };
    let (x, s) = if t < 0.5 { (t * 2.0, 1.0) } else { (t * 2.0 - 1.0, -1.0) };
    let p = x * (1.0 - x);
    s * 16.0 * p / (5.0 - 4.0 * p)
}

fn racine(v: f32) -> f32 {
    if v <= 0.0 { return 0.0; }
    let mut r = f32::from_bits((v.to_bits() >> 1) + 0x1fbd_1df5);
    for _ in 0..3 { r = 0.5 * (r + v / r); }
    r
}

/// Une bosse douce, proche de `exp(-x*x)`.
fn bosse(x: f32) -> f32 {
    let q = 1.0 / (1.0 + x * x * 0.25);
    let q = q * q;
    q * q
}

/// Clarte, saturation et teinte (en tours) perceptives (OKLCH) vers sRGB.
/// Tourner la teinte garde la clarte : la meme soie, une autre couleur.
fn teinte(l: f32, c: f32, h: f32) -> [f32; 3] {
    let (co, si) = (sin(h + 0.25), sin(h));
    let mut c = c;
    for _ in 0..40 {
        let (a, b) = (c * co, c * si);
        let cube = |v: f32| v * v * v;
        let u = cube(l + 0.396_337_78 * a + 0.215_803_76 * b);
        let v = cube(l - 0.105_561_346 * a - 0.063_854_17 * b);
        let w = cube(l - 0.089_484_18 * a - 1.291_485_5 * b);
        let rgb = [4.076_741_7 * u - 3.307_711_6 * v + 0.230_969_94 * w,
            -1.268_438 * u + 2.609_757_4 * v - 0.341_319_4 * w,
            -0.004_196_086 * u - 0.703_418_6 * v + 1.707_614_7 * w];
        if c < 0.004 || rgb.iter().all(|x| (-0.0015..=1.002).contains(x)) {
            return rgb.map(|x| {
                let x = x.clamp(0.0, 1.0);
                let (s1, s2) = (racine(x), racine(racine(x)));
                (255.0 * (0.662_002_7 * s1 + 0.684_122_06 * s2 - 0.323_583_6 * racine(s2) - 0.022_541_147 * x)).clamp(0.0, 255.0)
            });
        }
        c *= 0.95;
    }
    [0.0; 3]
}

fn vers_u32(c: [f32; 3]) -> u32 {
    (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
}

// ─── Description d'une soie ───────────────────────────────────────────────

/// (position, clarte, saturation, teinte en tours).
type Arret = (f32, f32, f32, f32);

#[derive(Clone, Copy)]
enum Forme {
    /// Monte d'un bord a l'autre : depart, montee, courbure, ondulation, phase.
    Diagonale(f32, f32, f32, f32, f32),
    /// Une colline : base, pente, hauteur, centre, largeur.
    Colline(f32, f32, f32, f32, f32),
    /// Deux vagues : milieu, pente, amplitude, frequence, phase.
    Vague(f32, f32, f32, f32, f32),
}
impl Forme {
    /// Ordonnee de l'arete (fraction de la hauteur) a l'abscisse `u`.
    fn en(self, u: f32) -> f32 {
        match self {
            Forme::Diagonale(y, m, k, a, p) => y - m * u + k * u * u + a * sin(u * 1.1 + p),
            Forme::Colline(y, m, h, c, l) => y + m * u - h * bosse((u - c) / l),
            Forme::Vague(y, m, a, f, p) => y + m * (u - 0.5) + a * sin(u * f + p) + a * 0.35 * sin(u * f * 1.9 + p * 2.3),
        }
    }
}

struct Pli {
    forme: Forme,
    miroir: bool,
    /// Couleur selon la profondeur, sur `epaisseur` (fraction de la hauteur).
    ombrage: Vec<Arret>,
    epaisseur: f32,
    /// Demi-largeur du fondu de l'arete, en points a 1080 lignes.
    fondu: f32,
    fil: Arret,
    force_fil: f32,
    /// Ou le fil brille, et sur quelle largeur.
    fil_centre: f32,
    /// Une tache de lumiere sur l'etoffe : x, y, rayon, force.
    reflet: (f32, f32, f32, f32),
    /// Part des ondes de la souris qu'il prend, en 1/256.
    souplesse: i32,
}

/// Une soie entiere, decidee par la graine.
struct Dessin { ciel: Vec<Arret>, angle: f32, halos: Vec<(f32, f32, f32, f32, Arret)>, plis: Vec<Pli> }

fn dessine(graine: u64) -> Dessin {
    let mut d = Des(graine);
    // La teinte des plis, puis celle du ciel, toujours voisine : bleu et
    // violet a l'origine. Les couleurs d'origine reviennent une fois sur trois.
    let plis_h = match d.parmi(9) {
        0..=2 => d.entre(0.715, 0.750),
        3 => d.entre(0.60, 0.68),
        4 => d.entre(0.53, 0.58),
        5 => d.entre(0.79, 0.84),
        6 => d.entre(0.90, 0.97),
        7 => d.entre(0.02, 0.09),
        _ => d.entre(0.42, 0.48),
    };
    let sens = if d.parmi(4) == 0 { -1.0 } else { 1.0 };
    let ecart = sens * d.entre(0.045, 0.13);
    let vif = d.entre(0.88, 1.05);
    let h = |x: f32| plis_h + (x - 263.0) / 360.0;
    let hc = |x: f32| plis_h + ecart + (x - 278.0) / 360.0;
    let ciel = [(0.0, 0.405, 0.215 * vif, hc(278.0)), (0.35, 0.451, 0.233 * vif, hc(280.0)),
        (0.7, 0.336, 0.175 * vif, hc(268.0)), (1.0, 0.186, 0.095, h(268.0))].to_vec();
    let miroir = d.parmi(2) == 1;
    let cote = |u: f32| if miroir { 1.0 - u } else { u };
    let halos = [
        (cote(d.entre(0.12, 0.34)), d.entre(0.25, 0.58), d.entre(0.24, 0.36), 0.75, (0.0, 0.636, 0.141, hc(293.0))),
        (cote(d.entre(0.45, 0.80)), d.entre(-0.05, 0.20), d.entre(0.20, 0.38), 0.45, (0.0, 0.52, 0.20, hc(300.0) + ecart * 0.5)),
    ].to_vec();

    let grand = |d: &mut Des| Pli {
        forme: Forme::Diagonale(d.entre(0.94, 1.12), d.entre(1.25, 1.70), d.entre(0.25, 0.60), d.entre(0.02, 0.05), d.entre(0.0, 1.0)),
        miroir,
        ombrage: [(0.0, 0.506, 0.177, h(263.0)), (0.10, 0.352, 0.171, h(264.0)), (d.entre(0.24, 0.34), 0.211, 0.120, h(265.0)),
            (d.entre(0.50, 0.62), 0.393, 0.188, h(263.0)), (1.0, 0.294, 0.164, h(264.0))].to_vec(),
        epaisseur: 0.85, fondu: 1.3, fil: (0.0, 0.912, 0.043, h(255.0)), force_fil: 0.95,
        fil_centre: d.entre(0.30, 0.62), reflet: (0.0, 0.0, 0.0, 0.0), souplesse: 170,
    };
    let voile = |d: &mut Des| Pli {
        forme: Forme::Vague(d.entre(0.42, 0.56), d.entre(-0.34, 0.34), d.entre(0.08, 0.15), d.entre(0.7, 1.15), d.entre(0.0, 1.0)),
        miroir,
        ombrage: [(0.0, 0.53, 0.180, h(270.0) + ecart * 0.4), (0.12, 0.38, 0.185, h(268.0) + ecart * 0.3), (0.36, 0.235, 0.130, h(265.0)),
            (0.60, 0.37, 0.185, h(264.0)), (1.0, 0.27, 0.150, h(264.0))].to_vec(),
        epaisseur: 0.80, fondu: 1.6, fil: (0.0, 0.88, 0.060, h(268.0)), force_fil: 0.80,
        fil_centre: d.entre(0.25, 0.75), reflet: (0.0, 0.0, 0.0, 0.0), souplesse: 170,
    };
    let colline = |d: &mut Des| {
        let c = cote(d.entre(0.56, 0.76));
        Pli {
            forme: Forme::Colline(d.entre(0.80, 0.90), d.entre(-0.04, 0.10), d.entre(0.36, 0.54), c, d.entre(0.18, 0.27)),
            miroir: false,
            ombrage: [(0.0, 0.640, 0.122, h(259.0)), (0.14, 0.517, 0.163, h(260.0)), (0.42, 0.416, 0.174, h(261.0)), (1.0, 0.320, 0.176, h(264.0))].to_vec(),
            epaisseur: 0.60, fondu: d.entre(5.0, 16.0), fil: (0.0, 0.810, 0.077, h(254.0)), force_fil: 0.22,
            fil_centre: c, reflet: (cote(d.entre(0.90, 1.0)), d.entre(0.74, 0.90), 0.15, 0.75), souplesse: 230,
        }
    };
    let devant = |d: &mut Des, y: f32| Pli {
        forme: Forme::Vague(y + d.entre(0.10, 0.16), d.entre(0.20, 0.42), d.entre(0.05, 0.09), d.entre(0.55, 0.85), d.entre(0.35, 0.75)),
        miroir,
        ombrage: [(0.0, 0.557, 0.172, h(260.0)), (0.12, 0.417, 0.184, h(263.0)), (0.45, 0.291, 0.162, h(264.0)), (1.0, 0.199, 0.110, h(264.0))].to_vec(),
        epaisseur: 0.42, fondu: 2.0, fil: (0.0, 0.80, 0.105, h(257.0)), force_fil: 0.60,
        fil_centre: d.entre(0.2, 0.6), reflet: (0.0, 0.0, 0.0, 0.0), souplesse: 300,
    };
    let mut plis = Vec::new();
    match d.parmi(5) {
        0 | 1 => { plis.push(grand(&mut d)); plis.push(colline(&mut d)); plis.push(devant(&mut d, 0.72)); }
        2 => { plis.push(voile(&mut d)); plis.push(colline(&mut d)); plis.push(devant(&mut d, 0.74)); }
        3 => { plis.push(grand(&mut d)); plis.push(voile(&mut d)); plis.push(devant(&mut d, 0.72)); }
        _ => { plis.push(voile(&mut d)); plis.push(grand(&mut d)); plis.push(colline(&mut d)); plis.push(devant(&mut d, 0.76)); }
    }
    // Celui de devant croise les autres : il descend quand ils montent.
    if let (Some(p), true) = (plis.last_mut(), d.parmi(3) == 0) { p.miroir = !p.miroir; }
    Dessin { ciel, angle: d.entre(0.25, 0.50), halos, plis }
}

/// La couleur d'un degrade a la position `t`.
fn degrade(arrets: &[([f32; 3], f32)], t: f32) -> [f32; 3] {
    let mut avant = arrets[0];
    for &a in arrets {
        if t < a.1 {
            let f = if a.1 > avant.1 { ((t - avant.1) / (a.1 - avant.1)).clamp(0.0, 1.0) } else { 1.0 };
            let f = f * f * (3.0 - 2.0 * f) * 0.5 + f * 0.5;
            return core::array::from_fn(|k| avant.0[k] + (a.0[k] - avant.0[k]) * f);
        }
        avant = a;
    }
    avant.0
}
fn arrets(a: &[Arret]) -> Vec<([f32; 3], f32)> {
    a.iter().map(|&(t, l, c, h)| (teinte(l, c, h), t)).collect()
}

/// Bruit d'un niveau, avant l'arrondi : sans lui, un degrade de huit bits se
/// decoupe en bandes sur un grand ecran.
#[inline]
fn bruit(x: usize, y: usize) -> i32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    (h >> 24) as i32
}

/// Une carte de couleurs au seizieme, agrandie ligne a ligne.
struct Carte { l: usize, points: Vec<[i32; 4]> }
impl Carte {
    fn neuve(largeur: usize, hauteur: usize, f: impl Fn(f32, f32) -> ([f32; 3], f32)) -> Self {
        let (l, h) = (largeur / 16 + 2, hauteur / 16 + 2);
        let points = (0..l * h).map(|i| {
            let (c, a) = f((i % l * 16) as f32 / largeur as f32, (i / l * 16) as f32 / hauteur as f32);
            [(c[0] * 64.0) as i32, (c[1] * 64.0) as i32, (c[2] * 64.0) as i32, (a * 256.0) as i32]
        }).collect();
        Carte { l, points }
    }
    /// La ligne `y`, en 1/64 de niveau : un point tous les seize.
    fn ligne(&self, y: usize, sortie: &mut Vec<[i32; 4]>) {
        let (j, f) = (y / 16 * self.l, (y % 16) as i32);
        sortie.clear();
        sortie.extend((0..self.l).map(|i| {
            let (a, b) = (self.points[j + i], self.points[j + self.l + i]);
            core::array::from_fn(|k| (a[k] * (16 - f) + b[k] * f) / 16)
        }));
    }
}

// ─── La pile prete a peindre ──────────────────────────────────────────────

struct Couche {
    texture: Vec<u32>,
    flou: Vec<u32>,
    /// Arete au repos (Q8), tous les `PAS` points, de `-DEBORD` a `largeur +
    /// DEBORD`. Vide : la couche du fond, sans arete.
    arete: Vec<i32>,
    /// 1/pente locale (Q8) : l'epaisseur du fil ne depend pas de l'inclinaison.
    aplomb: Vec<i32>,
    /// Vivacite du fil (Q8), par noeud.
    vie: Vec<i32>,
    fil: u32,
    /// Selon la profondeur : poids du dessous, du pli (<< 10), du fil (<< 20).
    profil: Vec<u32>,
    profil_flou: Vec<u32>,
    /// Hors de ces profondeurs (quarts de point), le pli est absent ou plein.
    arete_utile: (i32, i32),
    arete_floue: (i32, i32),
    souplesse: i32,
    /// Glissement (points), periode (ms), ondes : amplitude Q8, longueur, periode, phase.
    glisse: i32,
    periode: i64,
    ondes: [(i32, i64, i64, i64); 2],
    parallaxe: (i32, i32),
    /// Le deplacement propre du moment (Q8), par noeud.
    propre: Vec<i32>,
}

#[derive(Clone, Copy, Default)]
struct Poussiere { x: i32, y: i32, vx: i32, vy: i32, eclat: i32, phase: i64, taille: i32 }

pub struct Pile {
    l: usize,
    h: usize,
    /// Noeuds horizontaux a l'ecran.
    n: usize,
    couches: Vec<Couche>,
    /// Attenuation (Q8) des deplacements propres, par ligne.
    bord: Vec<i32>,
    /// Le champ commun, resserre a `PAS` points : (deplacement, gain).
    commun: Vec<(i32, i32)>,
    poussieres: Vec<Poussiere>,
    lueur: u32,
    bloc: Bloc,
}

/// Ou sont les plis sur huit lignes voisines. Prepare une fois, il sert aux
/// huit : juger chaque pli a chaque segment coutait plus que de le peindre.
#[derive(Default)]
struct Bloc {
    /// Rang du bloc (`usize::MAX` : perime) et profil dont il tient compte.
    rang: usize,
    verre: bool,
    /// Deplacements (Q8) en haut et en bas du bloc, `n` noeuds par couche ;
    /// la derniere rangee est celle des gains.
    haut: Vec<i32>,
    bas: Vec<i32>,
    /// Par segment : le pli de fond (bit 7 : pente raide), et les plis dont
    /// l'arete le traverse.
    base: Vec<u8>,
    traverse: Vec<u8>,
    /// Les memes deplacements, a la ligne peinte.
    ligne: Vec<i32>,
}

impl Pile {
    /// `None` si la memoire manque ou si l'ecran est minuscule. `mobile` :
    /// prepare aussi ce que le verre des widgets montre d'un pli qui bouge.
    pub fn neuve(l: usize, h: usize, graine: u64, mobile: bool) -> Option<Self> {
        if l < 64 || h < 240 { return None; }
        let dessin = dessine(graine);
        let mut d = Des(graine ^ 0x5075_6c73);
        let (lf, hf) = (l as f32, h as f32);
        let echelle = hf / 1080.0;
        let n = l / PAS + 2;
        let mut couches = Vec::new();

        // Le ciel : un degrade en biais et ses halos.
        let ciel = arrets(&dessin.ciel);
        let halos: Vec<_> = dessin.halos.iter().map(|&(x, y, r, f, c)| (x, y, r, f, teinte(c.1, c.2, c.3))).collect();
        let retourne = dessin.plis[0].miroir;
        let carte = Carte::neuve(l, h, |u, v| {
            let w = if retourne { 1.0 - u } else { u };
            let mut c = degrade(&ciel, w * (1.0 - dessin.angle) + v * dessin.angle);
            for (x, y, r, f, t) in &halos {
                let (dx, dy) = ((u - x) / r, (v - y) / (r * 0.8));
                let a = bosse(racine(dx * dx + dy * dy)) * f;
                for k in 0..3 { c[k] += (t[k] - c[k]) * a; }
            }
            (c, 1.0)
        });
        let texture = tisse(l, h, None, &carte)?;
        couches.push(Couche::neuve(texture, l, h, n, &mut d, 150, mobile)?);

        for p in &dessin.plis {
            let en = |x: f32| {
                let u = x / lf;
                p.forme.en(if p.miroir { 1.0 - u } else { u }) * hf
            };
            let m = (l + 2 * DEBORD) / PAS + 2;
            let arete: Vec<i32> = (0..m).map(|i| (en((i * PAS) as f32 - DEBORD as f32) * 256.0) as i32).collect();
            let aplomb: Vec<i32> = (0..m).map(|i| {
                let i = i.clamp(1, m - 2);
                let pente = (arete[i + 1] - arete[i - 1]) as f32 / (2.0 * PAS as f32 * 256.0);
                (256.0 / racine(1.0 + pente * pente)) as i32
            }).collect();
            // Couleur par quart de point de profondeur.
            let ombrage = arrets(&p.ombrage);
            let fil = teinte(p.fil.1, p.fil.2, p.fil.3);
            let rampe: Vec<[i32; 3]> = (0..h * 5).map(|i| {
                let prof = i as f32 / 4.0 / hf;
                let c = degrade(&ombrage, prof / p.epaisseur);
                // La lueur du fil, large, est deja dans l'etoffe.
                let a = bosse((prof - 0.010) / 0.016) * p.force_fil * 0.20;
                core::array::from_fn(|k| ((c[k] + (fil[k] - c[k]) * a) * 64.0) as i32)
            }).collect();
            let (rx, ry, rr, rf) = p.reflet;
            let clair = teinte(0.79, 0.075, p.fil.3);
            let lustre = (d.entre(0.15, 0.85), d.entre(0.18, 0.34), d.entre(0.05, 0.13));
            let carte = Carte::neuve(l, h, |u, v| {
                let r = if rf > 0.0 {
                    let (dx, dy) = ((u - rx) / rr, (v - ry + (u - rx) * if rx > 0.5 { 0.9 } else { -0.9 }) / (rr * 0.62));
                    bosse(racine(dx * dx + dy * dy)) * rf
                } else { 0.0 };
                (clair, (r + bosse((u - lustre.0 + v * 0.25) / lustre.1) * lustre.2).min(0.9))
            });
            let texture = tisse(l, h, Some((&arete, &rampe)), &carte)?;
            let mut c = Couche::neuve(texture, l, h, n, &mut d, p.souplesse, mobile)?;
            // Glisser d'un pas ne doit jamais deplacer l'arete de plus de 62
            // points : c'est ce que la bande de fondu peut absorber sans pli.
            let raide = arete.windows(2).map(|w| (w[1] - w[0]).unsigned_abs()).max().unwrap_or(0).max(1) as i32;
            c.glisse = (62 * 256 * PAS as i32 / raide).clamp(30, 210);
            c.parallaxe = ((c.glisse / 2).min(p.souplesse / 3), p.souplesse / 12);
            c.vie = (0..n).map(|i| {
                let u = (i * PAS) as f32 / lf;
                (256.0 * (0.25 + 0.75 * bosse((u - p.fil_centre) / 0.36))) as i32
            }).collect();
            c.fil = vers_u32(fil);
            let fondu = p.fondu * echelle;
            let profil: Vec<[u16; 3]> = (0..PROFIL as i32).map(|i| {
                let q = (i - PROFIL_CENTRE) as f32 / 4.0;
                let a = ((q / fondu + 1.0) / 2.0).clamp(0.0, 1.0);
                let a = a * a * (3.0 - 2.0 * a);
                // L'ombre portee sur ce qui est derriere, au-dessus de l'arete.
                let o = if q < fondu { let t = ((q + 22.0 * echelle) / (22.0 * echelle)).clamp(0.0, 1.0); t * t * 0.32 } else { 0.0 };
                let f = bosse((q - 1.2) / (1.15 * echelle.max(0.8))) * p.force_fil;
                [((1.0 - a) * (1.0 - o) * 256.0) as u16, (a * 256.0) as u16, (f * 256.0) as u16]
            }).collect();
            let flou = floute_profil(&profil);
            (c.profil, c.arete_utile) = serre(&profil);
            (c.profil_flou, c.arete_floue) = serre(&flou);
            c.arete = arete;
            c.aplomb = aplomb;
            couches.push(c);
        }

        let bord = (0..h as i32).map(|y| super::fond_anime::palier(y - MARGE_HAUT as i32, FONDU)
            * super::fond_anime::palier(h as i32 - MARGE_BAS as i32 - 1 - y, FONDU) / 256).collect();
        let poussieres = (0..POUSSIERES).map(|_| Poussiere {
            x: (d.entre(0.0, lf) * 256.0) as i32, y: (d.entre(MARGE_HAUT as f32 + 20.0, hf - MARGE_BAS as f32 - 20.0) * 256.0) as i32,
            vx: 0, vy: 0, eclat: d.entre(70.0, 200.0) as i32, phase: d.entre(0.0, 65536.0) as i64,
            taille: (d.entre(1.2, 3.6) * 256.0 * echelle.max(0.7)) as i32,
        }).collect();
        let c = dessin.plis[0].fil;
        let mut pile = Pile { l, h, n, couches, bord, commun: Vec::new(), poussieres, lueur: vers_u32(teinte(c.1, c.2 * 1.4, c.3)), bloc: Bloc::default() };
        pile.repose();
        Some(pile)
    }

    /// Tous les plis a leur place d'origine.
    fn repose(&mut self) {
        let lignes = self.h / MAILLE + 4;
        self.commun = alloc::vec![(0, GAIN_NEUTRE); self.n * lignes];
        for c in &mut self.couches { c.propre = alloc::vec![0; self.n]; }
        let rangs = (self.couches.len() + 1) * self.n;
        self.bloc = Bloc { rang: usize::MAX, verre: false, haut: alloc::vec![0; rangs], bas: alloc::vec![0; rangs],
            base: alloc::vec![0; self.n], traverse: alloc::vec![0; self.n], ligne: alloc::vec![0; rangs] };
    }

    /// La pile au repos, en une image : ce que montrent les bandes immobiles,
    /// l'ecran verrouille et tout ce qui ne bouge pas.
    pub fn a_plat(&mut self) -> Option<Vec<u32>> {
        let mut image = Vec::new();
        image.try_reserve_exact(self.l * self.h).ok()?;
        image.resize(self.l * self.h, 0);
        let mut pas = Pas::neuf();
        for (y, ligne) in image.chunks_exact_mut(self.l).enumerate() {
            pas.cede();
            self.peint(0, y, ligne, false, false);
        }
        Some(image)
    }

    pub fn est_pour(&self, l: usize, h: usize) -> bool { (self.l, self.h) == (l, h) }

    /// Place chaque pli pour l'instant du champ.
    pub fn avance(&mut self, champ: &Champ) {
        let t = champ.temps_ms() as i64;
        let (px, py) = champ.pointeur();
        let (l, h) = (self.l as i64, self.h as i64);
        // Le pointeur, de -256 a 256 autour du centre.
        let (mx, my) = ((px - l / 2) * 512 / l, (py - h / 2) * 512 / h);
        self.bloc.rang = usize::MAX;
        champ.resserre(self.n, &mut self.commun);
        for c in &mut self.couches {
            let phase = c.ondes[0].3;
            let glisse = c.glisse as i64 * sinus(t * 65536 / c.periode + phase) as i64 // Q8
                + c.parallaxe.0 as i64 * mx;
            let leve = c.parallaxe.1 as i64 * my;
            for i in 0..self.n {
                let x = (i * PAS) as i64;
                let mut d = leve;
                for &(a, longueur, periode, phase) in &c.ondes {
                    d += a as i64 * sinus(x * 65536 / longueur + t * 65536 / periode + phase) as i64 / 256;
                }
                if !c.arete.is_empty() {
                    // Ou l'arete doit etre maintenant : la meme, glissee.
                    let ou = (x + DEBORD as i64) * 256 - glisse;
                    let (k, f) = ((ou >> 12) as usize, (ou & 4095) as i32);
                    let k = k.min(c.arete.len() - 2);
                    let ici = c.arete[k] + ((c.arete[k + 1] - c.arete[k]) as i64 * f as i64 / 4096) as i32;
                    d += (c.arete[i + DEBORD / PAS] - ici) as i64;
                }
                c.propre[i] = d.clamp(-PROPRE_MAX, PROPRE_MAX) as i32;
            }
        }
        // Les poussieres : l'air les porte, la souris les chasse.
        let pas = champ.pas_ms() as i32;
        let (vx, vy) = champ.elan();
        for p in &mut self.poussieres {
            let derive = sinus(t * 65536 / 9_000 + p.phase);
            let (dx, dy) = ((p.x >> 8) as i64 - px, (p.y >> 8) as i64 - py);
            let r2 = dx * dx + dy * dy;
            const R: i64 = 190;
            if r2 < R * R {
                let f = (R * R - r2) * 256 / (R * R);
                p.vx += ((dx * f / 260) as i32 + (vx * f / 900) as i32) * pas / 10;
                p.vy += ((dy * f / 260) as i32 + (vy * f / 900) as i32) * pas / 10;
            }
            // Q8 de point par 10 ms.
            let (cx, cy) = (30 + derive / 6, -26 + sinus(t * 65536 / 7_000 + p.phase * 3) / 8);
            p.vx += (cx - p.vx) * pas / 420;
            p.vy += (cy - p.vy) * pas / 420;
            p.vx = p.vx.clamp(-3000, 3000);
            p.vy = p.vy.clamp(-3000, 3000);
            p.x = (p.x + p.vx * pas / 10).rem_euclid((self.l as i32) << 8);
            let (haut, bas) = ((MARGE_HAUT as i32 + 12) << 8, (self.h as i32 - MARGE_BAS as i32 - 12) << 8);
            p.y = haut + (p.y + p.vy * pas / 10 - haut).rem_euclid(bas - haut);
        }
    }

    /// Peint la ligne `y` a partir de `x0`. `verre` : le fond floute, celui
    /// qui se voit a travers les widgets.
    pub fn ligne(&mut self, x0: usize, y: usize, sortie: &mut [u32], verre: bool, avx2: bool) {
        self.peint(x0, y, sortie, verre, avx2);
        if !verre { self.seme(x0, y, sortie); }
    }

    /// Les deplacements de chaque pli, et le gain, a la ligne `y`.
    fn rangee(&self, y: usize, sortie: &mut [i32]) {
        let n = self.n;
        let y = y.min(self.h - 1);
        let rang = y / MAILLE * n;
        let poids = catmull_rom((y % MAILLE) as i32);
        let bord = self.bord[y];
        for c in 0..n {
            let (mut d, mut g) = (0, 0);
            for (k, w) in poids.iter().enumerate() {
                let v = self.commun[rang + k * n + c];
                d += v.0 * w;
                g += v.1 * w;
            }
            for (i, q) in self.couches.iter().enumerate() {
                sortie[i * n + c] = (q.propre[c] * bord >> 8) + ((d >> 10) * q.souplesse >> 8);
            }
            sortie[self.couches.len() * n + c] = g >> 10;
        }
    }

    fn prepare_bloc(&mut self, rang: usize, verre: bool) {
        let n = self.n;
        let mut b = core::mem::take(&mut self.bloc);
        if b.rang != rang {
            if b.rang.wrapping_add(1) == rang && b.rang != usize::MAX {
                core::mem::swap(&mut b.haut, &mut b.bas);
            } else {
                self.rangee(rang * BLOC, &mut b.haut);
            }
            self.rangee((rang + 1) * BLOC, &mut b.bas);
        }
        (b.rang, b.verre) = (rang, verre);
        let (y0, y1) = ((rang * BLOC) as i32 * 256, ((rang + 1) * BLOC) as i32 * 256);
        for c in 0..n - 1 {
            b.traverse[c] = 0;
            let mut base = self.couches.len() - 1;
            while base > 0 {
                let q = &self.couches[base];
                let a = &q.arete[c + DEBORD / PAS..];
                let i = base * n + c;
                // Droite en x et en y : les extremes sont aux quatre coins.
                let coins = [y0 + b.haut[i] - a[0], y0 + b.haut[i + 1] - a[1], y1 + b.bas[i] - a[0], y1 + b.bas[i + 1] - a[1]];
                let w = q.aplomb[c + DEBORD / PAS] as i64;
                let quart = |v: i32| (v as i64 * w >> 14) as i32;
                let (vide, plein) = if verre { q.arete_floue } else { q.arete_utile };
                // Un quart de point de garde de chaque cote, pour les arrondis.
                if quart(coins.into_iter().min().unwrap_or(0)) > plein + 1 { break; }
                if quart(coins.into_iter().max().unwrap_or(0)) >= vide - 1 { b.traverse[c] |= 1 << base; }
                base -= 1;
            }
            let i = base * n + c;
            let raide = |r: &[i32]| (r[i + 1] - r[i]).abs() >= (PAS as i32) * 256 / 8 - 8;
            b.base[c] = base as u8 | ((raide(&b.haut) || raide(&b.bas)) as u8) << 7;
        }
        self.bloc = b;
    }

    fn peint(&mut self, x0: usize, y: usize, sortie: &mut [u32], verre: bool, avx2: bool) {
        let n = sortie.len().min(self.l.saturating_sub(x0));
        if y >= self.h || n == 0 { return; }
        if (self.bloc.rang, self.bloc.verre) != (y / BLOC, verre) { self.prepare_bloc(y / BLOC, verre); }
        let noeuds = self.n;
        let (c0, c1) = (x0 / PAS, (x0 + n - 1) / PAS);
        let f = (y % BLOC) as i32;
        let b = &mut self.bloc;
        let mut utiles = 1u32 << self.couches.len();
        for c in c0..=c1 { utiles |= 1 << (b.base[c] & 127) | b.traverse[c] as u32; }
        for i in (0..=self.couches.len()).filter(|i| utiles >> i & 1 == 1) {
            for k in i * noeuds + c0..=i * noeuds + c1 + 1 {
                b.ligne[k] = (b.haut[k] * (BLOC as i32 - f) + b.bas[k] * f) >> 3;
            }
        }
        let b = &self.bloc;
        let gains = &b.ligne[self.couches.len() * noeuds..];
        let texture = |q: &'_ Couche| -> *const Vec<u32> { if verre { &q.flou } else { &q.texture } };
        // Un morceau quelconque d'un seul segment.
        let trace = |i: usize, x: usize, s: &mut [u32]| {
            let (c, fx) = (x / PAS, (x % PAS) as i32);
            let d = &b.ligne[i * noeuds + c..];
            let (pas_d, pas_g) = ((d[1] - d[0]) * 64, (gains[c + 1] - gains[c]) * 64);
            // SAFETY : la texture vit aussi longtemps que la couche.
            let t = unsafe { &*texture(&self.couches[i]) };
            segment(t, self.l, self.h, x, y, d[0] * 1024 + pas_d * fx, pas_d, gains[c] * 1024 + pas_g * fx, pas_g, avx2, s);
        };
        // 1. Le pli de fond de chaque segment, par bandes de meme nature.
        let mut c = c0;
        while c <= c1 {
            let nature = b.base[c];
            let mut fin = c + 1;
            while fin <= c1 && b.base[fin] == nature { fin += 1; }
            let i = (nature & 127) as usize;
            let (mut x, bout) = ((c * PAS).max(x0), (fin * PAS).min(x0 + n));
            if avx2 && (PORTEE..self.h.saturating_sub(PORTEE)).contains(&y) {
                if x % PAS != 0 {
                    let m = (x / PAS + 1) * PAS;
                    if m <= bout { trace(i, x, &mut sortie[x - x0..m - x0]); x = m; }
                }
                let k = (bout.saturating_sub(x)) / PAS;
                if k > 0 && x % PAS == 0 {
                    let d = &b.ligne[i * noeuds + x / PAS..][..k + 1];
                    let g = &gains[x / PAS..][..k + 1];
                    let s = &mut sortie[x - x0..][..k * PAS];
                    let t = unsafe { &*texture(&self.couches[i]) };
                    // SAFETY : AVX2 atteste par l'appelant ; `y` est a plus de
                    // `PORTEE` des bords et les deplacements
                    // sont bornes en dessous (`avance`, `Houle::pas`) ; la nature separe les pentes raides.
                    unsafe {
                        if nature & 128 == 0 { bande_avx2(t, self.l, x, y, d, g, s) } else { bande_raide_avx2(t, self.l, x, y, d, g, s) }
                    }
                    x += k * PAS;
                }
            }
            while x < bout {
                let m = ((x / PAS + 1) * PAS).min(bout);
                trace(i, x, &mut sortie[x - x0..m - x0]);
                x = m;
            }
            c = fin;
        }
        // 2. Les aretes, de l'arriere vers l'avant.
        for c in c0..=c1 {
            let mut reste = b.traverse[c];
            while reste != 0 {
                let i = reste.trailing_zeros() as usize;
                reste &= reste - 1;
                let q = &self.couches[i];
                let (x, bout) = ((c * PAS).max(x0), ((c + 1) * PAS).min(x0 + n));
                let mut dessus = [0u32; PAS];
                let dessus = &mut dessus[..bout - x];
                trace(i, x, dessus);
                let (d, a) = (&b.ligne[i * noeuds + c..], &q.arete[c + DEBORD / PAS..]);
                let ordonnee = (y as i32) << 8;
                let (p0, p1) = (ordonnee + d[0] - a[0], ordonnee + d[1] - a[1]);
                let pose = Pose {
                    p: p0 * PAS as i32 + (p1 - p0) * (x % PAS) as i32, pas: p1 - p0, aplomb: q.aplomb[c + DEBORD / PAS],
                    fil: q.fil, vie: (q.vie[c] * gains[c] >> 8).clamp(0, 400),
                };
                let profil = if verre { &q.profil_flou } else { &q.profil };
                pose.sur(profil, dessus, &mut sortie[x - x0..bout - x0], avx2);
            }
        }
    }

    /// Le plus fort resserrement d'une etoffe (1024 : au repos ; zero ou moins :
    /// elle se replie, et l'image se lirait deux fois).
    #[cfg(test)]
    pub fn resserrement(&self) -> i32 {
        let rangs = (self.couches.len() + 1) * self.n;
        let (mut a, mut b) = (alloc::vec![0; rangs], alloc::vec![0; rangs]);
        let mut pire = 1024;
        for y in (0..self.h - BLOC).step_by(BLOC) {
            self.rangee(y, &mut a);
            self.rangee(y + BLOC, &mut b);
            for i in 0..self.couches.len() * self.n { pire = pire.min(1024 + (b[i] - a[i]) * 4 / BLOC as i32); }
        }
        pire
    }

    /// Pose les poussieres de la ligne.
    fn seme(&self, x0: usize, y: usize, sortie: &mut [u32]) {
        for p in &self.poussieres {
            let dy = ((y as i32) << 8) - p.y;
            let r = p.taille * 3;
            if dy.abs() >= r { continue; }
            let (g, d) = ((p.x - r >> 8).max(x0 as i32), (p.x + r >> 8).min((x0 + sortie.len()) as i32 - 1));
            for x in g..=d {
                let dx = (x << 8) - p.x;
                let r2 = (dx as i64 * dx as i64 + dy as i64 * dy as i64) as i32;
                let q = (r * r - r2).max(0) as i64 * 256 / (r as i64 * r as i64);
                let a = (q * q * q >> 16) as i32 * p.eclat >> 8;
                let s = &mut sortie[(x - x0 as i32) as usize];
                *s = unit(*s, 256, 0, 0, self.lueur, a as u32);
            }
        }
    }
}

/// Une arete posee sur ce qui est derriere elle.
struct Pose { p: i32, pas: i32, aplomb: i32, fil: u32, vie: i32 }
impl Pose {
    fn sur(&self, profil: &[u32], dessus: &[u32], sortie: &mut [u32], avx2: bool) {
        assert!(profil.len() == PROFIL && dessus.len() == sortie.len());
        // SAFETY : AVX2 atteste par l'appelant ; tailles verifiees.
        let fait = if avx2 { unsafe { self.huit(profil, dessus, sortie) } } else { 0 };
        let mut p = self.p + self.pas * fait as i32;
        for (s, f) in sortie.iter_mut().zip(dessus).skip(fait) {
            let rang = (p.wrapping_mul(self.aplomb) >> 18).wrapping_add(PROFIL_CENTRE).clamp(0, PROFIL as i32 - 1);
            let t = profil[rang as usize];
            *s = unit(*s, t & 511, *f, t >> 10 & 511, self.fil, (t >> 20) * self.vie as u32 >> 8);
            p += self.pas;
        }
    }

    /// Le meme calcul, huit points a la fois ; rend le nombre de points faits.
    ///
    /// # Safety
    /// AVX2 utilisable, `profil` de `PROFIL` cases, tranches de meme longueur.
    unsafe fn huit(&self, profil: &[u32], dessus: &[u32], sortie: &mut [u32]) -> usize {
        let n = sortie.len() / 8;
        if n == 0 { return 0; }
        static RAMPE: [i32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
        // Diffuses depuis la memoire : largeur du profil, centre, 256, fil...
        let k: [u32; 9] = [self.p as u32, self.pas as u32, self.aplomb as u32, PROFIL_CENTRE as u32,
            PROFIL as u32 - 1, self.vie as u32, 256, self.fil & 0xff00ff, self.fil >> 8 & 0xff];
        core::arch::asm!(
            "vpbroadcastd ymm1, [{k} + 4]", "vpmulld ymm0, ymm1, [{rampe}]", "vpbroadcastd ymm2, [{k}]",
            "vpaddd ymm0, ymm0, ymm2", "vpslld ymm1, ymm1, 3",
            "vpcmpeqd ymm15, ymm15, ymm15", "vpsrld ymm14, ymm15, 23", "vpsrlw ymm15, ymm15, 8", // 511 ; 0x00ff00ff
            "vpbroadcastd ymm13, [{k} + 24]", "vpxor xmm12, xmm12, xmm12",
            "2:",
            "vpbroadcastd ymm2, [{k} + 8]", "vpmulld ymm2, ymm2, ymm0", "vpsrad ymm2, ymm2, 18",
            "vpbroadcastd ymm3, [{k} + 12]", "vpaddd ymm2, ymm2, ymm3", "vpmaxsd ymm2, ymm2, ymm12",
            "vpbroadcastd ymm3, [{k} + 16]", "vpminsd ymm2, ymm2, ymm3",
            "vpcmpeqd ymm4, ymm4, ymm4", "vpgatherdd ymm3, [{t} + 4*ymm2], ymm4",
            "vpsrld ymm4, ymm3, 10", "vpsrld ymm5, ymm3, 20", "vpand ymm3, ymm3, ymm14", "vpand ymm4, ymm4, ymm14",
            // Force du fil : e * vie >> 8, au plus 256.
            "vpbroadcastd ymm2, [{k} + 20]", "vpmaddwd ymm5, ymm5, ymm2", "vpsrld ymm5, ymm5, 8", "vpminsd ymm5, ymm5, ymm13",
            "vpsubd ymm6, ymm13, ymm5",
            // Chaque poids sur les deux moities de son mot.
            "vpslld ymm2, ymm3, 16", "vpor ymm3, ymm3, ymm2", "vpslld ymm2, ymm4, 16", "vpor ymm4, ymm4, ymm2",
            "vpslld ymm2, ymm5, 16", "vpor ymm5, ymm5, ymm2", "vpslld ymm2, ymm6, 16", "vpor ymm6, ymm6, ymm2",
            "vmovdqu ymm7, [{s}]", "vmovdqu ymm8, [{f}]",
            "vpand ymm9, ymm7, ymm15", "vpmullw ymm9, ymm9, ymm3", "vpand ymm10, ymm8, ymm15", "vpmullw ymm10, ymm10, ymm4",
            "vpaddw ymm9, ymm9, ymm10", "vpsrlw ymm9, ymm9, 8", "vpmullw ymm9, ymm9, ymm6",
            "vpbroadcastd ymm10, [{k} + 28]", "vpmullw ymm10, ymm10, ymm5", "vpaddw ymm9, ymm9, ymm10", "vpsrlw ymm9, ymm9, 8",
            "vpsrld ymm7, ymm7, 8", "vpand ymm7, ymm7, ymm15", "vpmullw ymm7, ymm7, ymm3",
            "vpsrld ymm8, ymm8, 8", "vpand ymm8, ymm8, ymm15", "vpmullw ymm8, ymm8, ymm4",
            "vpaddw ymm7, ymm7, ymm8", "vpsrlw ymm7, ymm7, 8", "vpmullw ymm7, ymm7, ymm6",
            "vpbroadcastd ymm10, [{k} + 32]", "vpmullw ymm10, ymm10, ymm5", "vpaddw ymm7, ymm7, ymm10",
            "vpandn ymm7, ymm15, ymm7", "vpor ymm9, ymm9, ymm7", "vmovdqu [{s}], ymm9",
            "vpaddd ymm0, ymm0, ymm1", "add {s}, 32", "add {f}, 32", "sub {n}, 1", "jnz 2b",
            "vzeroupper",
            k = in(reg) k.as_ptr(), rampe = in(reg) RAMPE.as_ptr(), t = in(reg) profil.as_ptr(),
            s = inout(reg) sortie.as_mut_ptr() => _, f = inout(reg) dessus.as_ptr() => _, n = inout(reg) n => _,
            out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _, out("xmm6") _,
            out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm12") _, out("xmm13") _,
            out("xmm14") _, out("xmm15") _, options(nostack));
        n * 8
    }
}

/// Range un profil dans des mots, et dit ou commence et finit l'arete.
fn serre(p: &[[u16; 3]]) -> (Vec<u32>, (i32, i32)) {
    let vide = p.iter().position(|e| *e != [256, 0, 0]).unwrap_or(0) as i32;
    let plein = p.iter().rposition(|e| *e != [0, 256, 0]).unwrap_or(p.len()) as i32;
    // `unit` suppose a + b <= 256 : ses voies de seize bits ne debordent pas.
    let mots = p.iter().map(|e| {
        let a = (e[0] as u32).min(256);
        a | (e[1] as u32).min(256 - a) << 10 | (e[2] as u32).min(256) << 20
    }).collect();
    (mots, (vide - PROFIL_CENTRE, plein - PROFIL_CENTRE))
}

/// `dessous * a + dessus * b`, puis le fil par-dessus ; chaque canal plafonne.
#[inline(always)]
fn unit(dessous: u32, a: u32, dessus: u32, b: u32, fil: u32, e: u32) -> u32 {
    let e = e.min(256);
    let m = |s: u32| {
        let c = ((dessous >> s & 255) * a + (dessus >> s & 255) * b) >> 8;
        ((c * (256 - e) + (fil >> s & 255) * e) >> 8).min(255) << s
    };
    m(16) | m(8) | m(0)
}

/// Le flou du verre (deux moyennes de 33 points) applique au profil.
fn floute_profil(p: &[[u16; 3]]) -> Vec<[u16; 3]> {
    let mut v: Vec<[f32; 3]> = p.iter().map(|e| e.map(|x| x as f32)).collect();
    for _ in 0..2 {
        let s = v.clone();
        for (i, e) in v.iter_mut().enumerate() {
            let mut t = [0.0; 3];
            for k in 0..=64 {
                let w = &s[(i + 2 * k).saturating_sub(64).min(s.len() - 1)];
                for (a, b) in t.iter_mut().zip(w) { *a += b; }
            }
            *e = t.map(|x| x / 65.0);
        }
    }
    v.into_iter().map(|e| e.map(|x| (x + 0.5) as u16)).collect()
}

/// Tisser la pile prend plus de deux secondes sous emulation, dans le fil du
/// bureau, que rien n'interrompt : il rend le coeur entre deux lignes. Sans
/// cela une mise a jour en cours y perdait ses battements (#303).
#[cfg(not(test))]
struct Pas(u64);
#[cfg(not(test))]
impl Pas {
    fn neuf() -> Self { Pas(crate::kernel::timer::monotonic_ns()) }
    fn cede(&mut self) { crate::kernel::task::point_cooperatif(&mut self.0); }
}
#[cfg(test)]
struct Pas;
#[cfg(test)]
impl Pas {
    fn neuf() -> Self { Pas }
    fn cede(&mut self) {}
}

/// Tisse une texture : la rampe du pli selon la profondeur, puis la carte de
/// lumiere. Sans arete, la carte seule.
fn tisse(l: usize, h: usize, pli: Option<(&[i32], &[[i32; 3]])>, carte: &Carte) -> Option<Vec<u32>> {
    let mut image = Vec::new();
    image.try_reserve_exact(l * h).ok()?;
    let mut rangee = Vec::new();
    let mut pas = Pas::neuf();
    for y in 0..h {
        pas.cede();
        carte.ligne(y, &mut rangee);
        for x in 0..l {
            let (i, f) = (x / 16, (x % 16) as i32);
            let (a, b) = (&rangee[i], &rangee[i + 1]);
            let c = |k: usize| a[k] * (16 - f) + b[k] * f >> 4;
            let rgb: [i32; 3] = match pli {
                None => [c(0), c(1), c(2)],
                Some((arete, rampe)) => {
                    let j = i + DEBORD / PAS;
                    let prof = ((y as i32) << 8) - (arete[j] * (16 - f) + arete[j + 1] * f >> 4);
                    let p = rampe[((prof >> 6).max(0) as usize).min(rampe.len() - 1)];
                    let w = c(3);
                    core::array::from_fn(|k| p[k] + ((c(k) - p[k]) * w >> 8))
                }
            };
            let b = bruit(x, y) >> 2;
            let q = |v: i32| (v + b >> 6).clamp(0, CANAL_MAX as i32) as u32;
            image.push(q(rgb[0]) << 16 | q(rgb[1]) << 8 | q(rgb[2]));
        }
    }
    Some(image)
}

impl Couche {
    fn neuve(texture: Vec<u32>, l: usize, h: usize, n: usize, d: &mut Des, souplesse: i32, mobile: bool) -> Option<Self> {
        let mut flou = Vec::new();
        if mobile {
            flou.try_reserve_exact(texture.len()).ok()?;
            flou.extend_from_slice(&texture);
            super::flou::floute_reduit(&mut flou, l, h, 4, 4);
        }
        let sens = |d: &mut Des| if d.parmi(2) == 0 { 1 } else { -1 };
        let ondes = [
            ((d.entre(20.0, 30.0) * 256.0) as i32, d.entre(1100.0, 1900.0) as i64,
                sens(d) * d.entre(5_000.0, 8_000.0) as i64, d.entre(0.0, 65536.0) as i64),
            ((d.entre(7.0, 12.0) * 256.0) as i32, d.entre(560.0, 860.0) as i64,
                sens(d) * d.entre(3_600.0, 6_000.0) as i64, d.entre(0.0, 65536.0) as i64),
        ];
        Some(Couche {
            texture, flou, arete: Vec::new(), aplomb: Vec::new(), vie: alloc::vec![256; n], fil: 0,
            profil: Vec::new(), profil_flou: Vec::new(), souplesse, glisse: 0,
            periode: d.entre(10_000.0, 16_000.0) as i64, ondes, parallaxe: (0, 8),
            propre: alloc::vec![0; n], arete_utile: (0, 0), arete_floue: (0, 0),
        })
    }
}
