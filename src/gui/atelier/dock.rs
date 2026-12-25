//! Geometrie du dock (BOUCHAUD_ATELIER2_DOCK_V1, BOUCHAUD_VISUELS_DOCK_V1).
//!
//! # Portage BouchaudVisuels
//!
//! Les proportions et l'agrandissement viennent de
//! `rust-teste/shell/src/dock.rs` de BouchaudVisuels (l auteur), theme Tahoe : voir
//! `third_party/visuels/` et `docs/current/PORTAGE_VISUELS.md`. Chaque constante
//! ci-dessous donne le facteur d'origine, applique a une icone de 48 px.
//!
//! Pur : prend les dimensions de l'ecran, ce que le dock contient et la
//! position du pointeur ; rend des boites. Le peintre (`widgets::draw_taskbar`),
//! le test d'impact (`widgets::cible_dock`), l'infobulle et les degats en
//! derivent tous : ils ne peuvent pas designer deux docks differents.
//!
//! # Le contenu
//!
//! Une pastille de verre centree en bas de l'ecran, a `MARGE_BAS` du bord :
//!   * la cellule Applications (ouvre le menu) ;
//!   * les applications EPINGLEES, lancables meme fermees (un point sous
//!     l'icone dit qu'une fenetre est ouverte) ;
//!   * apres un separateur, une cellule par fenetre ouverte d'une application
//!     non epinglee (Rustpad, DOOM, un client ring 3 quelconque).
//! Ce module ne connait que des NOMBRES : quelles applications sont epinglees
//! et quelles fenetres sont « autres » est decide par `window` et `widgets`.
//!
//! # L'agrandissement
//!
//! Celui de BouchaudVisuels : une icone dont le centre AU REPOS est a moins de 3,5 cases
//! du pointeur grandit selon `cos²(d / portee × π/2)`, de `ICONE` a
//! `ICONE_MAX`, et sa case s'elargit d'autant ; le separateur grandit aussi
//! (40/31). Le test d'impact lit l'agencement AGRANDI calcule pour le meme
//! pointeur : ce qui grossit sous le pointeur est ce que le clic designe.
//!
//! # La zone
//!
//! La BANDE du bas (`HAUTEUR_ZONE`, egale a `disposition::HAUTEUR_ZONE_DOCK`)
//! contient le dock, sa marge, son ombre et le debord des icones agrandies ou
//! en rebond : aucune n'en sort (verifie par le test d'hote).

/// Case au repos : `slot = tile × 1,0625` (BouchaudVisuels).
pub const CELLULE: i32 = 68;
/// Cote de l'icone au repos : `tile` (48 pt dans BouchaudVisuels, soit 64 px sur un
/// ecran 1080p a l'echelle 4/3). Egal a
/// `icones::TAILLE_DOCK`.
pub const ICONE: i32 = 64;
/// Cote de l'icone au sommet de l'agrandissement. BouchaudVisuels monte a 128 pt par
/// defaut ; ici 104, ce que la bande du dock montre en entier.
pub const ICONE_MAX: i32 = 104;
/// Ecart entre deux cases : nul, `slot` le contient deja.
pub const ECART: i32 = 0;
/// Diametre du point « ouverte ».
pub const POINT: i32 = 6;
/// Marge laterale interieure : `pad_x = tile × 0,125`.
pub const REMBOURRAGE: i32 = 8;
/// Marge au-dessus des icones : `pad_top = tile × 0,156`.
pub const REMBOURRAGE_HAUT: i32 = 10;
/// Marge sous les icones : `pad_bottom = tile × 0,148`.
pub const REMBOURRAGE_BAS: i32 = 9;
/// Place du separateur : `sep_w = tile × 0,484`.
pub const SEPARATEUR: i32 = 31;
/// Hauteur du dock lui-meme.
pub const HAUTEUR: i32 = REMBOURRAGE_HAUT + ICONE + REMBOURRAGE_BAS;
/// Ecart entre le dock et le bas de l'ecran : `margin = tile × 0,10`.
pub const MARGE_BAS: i32 = 6;
/// Rayon des coins : `dock_radius = tile × 0,40`.
pub const RAYON: u32 = 26;
/// Debord de l'ombre du dock (egal a `disposition::DEBORD_OMBRE`).
pub const OMBRE: i32 = 8;
/// Bande du bas reservee au dock : marge + marge basse + icone agrandie.
/// Egale a `disposition::HAUTEUR_ZONE_DOCK`.
pub const HAUTEUR_ZONE: u32 = 120;
/// Marge laterale minimale entre le dock et les bords de l'ecran.
pub const MARGE_LATERALE: i32 = 24;
/// Portee de l'agrandissement : 3,5 cases.
pub const RAYON_INFLUENCE: i32 = CELLULE * 7 / 2;
/// Nombre maximal de cellules (Applications comprise).
pub const MAX_CELLULES: usize = 24;
/// Hauteur maximale d'un rebond de lancement, en pixels.
pub const REBOND_MAX: i32 = 14;

/// Une boite en coordonnees ecran.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Boite {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Boite {
    pub const fn contient(&self, px: i32, py: i32) -> bool {
        self.w > 0 && self.h > 0
            && px >= self.x && px < self.x + self.w
            && py >= self.y && py < self.y + self.h
    }
}

/// Ce que le dock montre : combien d'applications epinglees, combien de
/// fenetres « autres ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contenu {
    pub epingles: usize,
    pub autres: usize,
}

/// Une cellule du dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cible {
    Applications,
    /// L'application epinglee de rang `i`.
    Epingle(usize),
    /// La `i`-ieme fenetre « autre » (non epinglee).
    Fenetre(usize),
}

/// Cellules que l'ecran peut montrer au repos, Applications comprise.
pub const fn capacite(largeur: u32) -> usize {
    let utile = largeur as i32 - 2 * MARGE_LATERALE - 2 * REMBOURRAGE - SEPARATEUR;
    if utile < CELLULE {
        return 0;
    }
    let n = ((utile + ECART) / (CELLULE + ECART)) as usize;
    if n > MAX_CELLULES { MAX_CELLULES } else { n }
}

/// Le contenu reellement montre : les fenetres « autres » cedent la place les
/// premieres, puis les epingles. Applications est toujours la.
pub const fn visible(largeur: u32, c: Contenu) -> Contenu {
    let cap = capacite(largeur);
    if cap == 0 {
        return Contenu { epingles: 0, autres: 0 };
    }
    let place = cap - 1;
    let epingles = if c.epingles < place { c.epingles } else { place };
    let reste = place - epingles;
    let autres = if c.autres < reste { c.autres } else { reste };
    Contenu { epingles, autres }
}

/// Rang d'une cible parmi les cellules (0 = Applications), si elle est montree.
pub const fn rang(c: Contenu, cible: Cible) -> Option<usize> {
    match cible {
        Cible::Applications => Some(0),
        Cible::Epingle(i) => if i < c.epingles { Some(1 + i) } else { None },
        Cible::Fenetre(i) => if i < c.autres { Some(1 + c.epingles + i) } else { None },
    }
}

/// La cible de la cellule de rang `r`.
pub const fn cible_de_rang(c: Contenu, r: usize) -> Cible {
    if r == 0 {
        Cible::Applications
    } else if r <= c.epingles {
        Cible::Epingle(r - 1)
    } else {
        Cible::Fenetre(r - 1 - c.epingles)
    }
}

/// Le dock, pose pour un pointeur donne.
#[derive(Clone, Copy, Debug)]
pub struct Agencement {
    /// La plaque de verre.
    pub cadre: Boite,
    /// Ce qui est montre.
    pub contenu: Contenu,
    /// Nombre de cellules (Applications comprise).
    pub n: usize,
    /// Abscisse et largeur de chaque cellule.
    x: [i32; MAX_CELLULES],
    w: [i32; MAX_CELLULES],
    /// Cote de l'icone de chaque cellule.
    cote: [i32; MAX_CELLULES],
    /// Abscisse du filet separateur, s'il y en a un.
    pub separateur: Option<i32>,
    /// Place qu'il prend : elle grandit avec l'agrandissement.
    largeur_separateur: i32,
}

impl Agencement {
    /// Boite de la cellule de rang `r` : du haut de son icone au bas de la
    /// rangee. C'est la boite de clic ET de survol.
    pub const fn cellule(&self, r: usize) -> Boite {
        if r >= self.n {
            return Boite { x: 0, y: 0, w: 0, h: 0 };
        }
        let bas = self.cadre.y + HAUTEUR;
        let haut = self.ligne_icones() - self.cote[r];
        Boite { x: self.x[r], y: haut, w: self.w[r], h: bas - haut }
    }

    /// Ordonnee du BAS des icones : elles grandissent vers le haut.
    pub const fn ligne_icones(&self) -> i32 {
        self.cadre.y + REMBOURRAGE_HAUT + ICONE
    }

    /// Boite de l'icone de rang `r`, levee de `levee` pixels (rebond), gardee
    /// dans la bande du dock.
    pub const fn icone(&self, r: usize, levee: i32, hauteur_ecran: u32) -> Boite {
        if r >= self.n {
            return Boite { x: 0, y: 0, w: 0, h: 0 };
        }
        let c = self.cote[r];
        let mut y = self.ligne_icones() - c - levee;
        let plafond = hauteur_ecran as i32 - HAUTEUR_ZONE as i32;
        if y < plafond {
            y = plafond;
        }
        Boite { x: self.x[r] + (self.w[r] - c) / 2, y, w: c, h: c }
    }

    /// Le point « ouverte » sous la cellule `r`, de largeur `largeur`.
    pub const fn indicateur(&self, r: usize, largeur: i32) -> Boite {
        if r >= self.n {
            return Boite { x: 0, y: 0, w: 0, h: 0 };
        }
        Boite {
            x: self.x[r] + (self.w[r] - largeur) / 2,
            y: self.ligne_icones() + 1,
            w: largeur,
            h: largeur,
        }
    }

    /// Cote de l'icone de rang `r`.
    pub const fn cote(&self, r: usize) -> i32 {
        if r < self.n { self.cote[r] } else { 0 }
    }

    /// Ce que le dock peut peindre : plaque, ombre, icones agrandies ou en
    /// rebond. Bornes du degat d'un survol, toujours dans la bande du bas.
    pub const fn empreinte(&self, hauteur_ecran: u32) -> Boite {
        let haut = hauteur_ecran as i32 - HAUTEUR_ZONE as i32;
        Boite {
            x: self.cadre.x - OMBRE,
            y: haut,
            w: self.cadre.w + 2 * OMBRE,
            h: HAUTEUR_ZONE as i32,
        }
    }

    /// Tout ce qui decide des pixels du dock, resume en valeurs : deux
    /// agencements qui rendent les memes valeurs se peignent pareil.
    pub fn traits(&self) -> impl Iterator<Item = i32> + '_ {
        [self.cadre.x, self.cadre.w, self.n as i32, self.separateur.unwrap_or(-1)]
            .into_iter()
            .chain((0..self.n).flat_map(|r| [self.x[r], self.w[r], self.cote[r]]))
    }

    /// La cellule sous `(px, py)`.
    pub fn cible_sous(&self, px: i32, py: i32) -> Option<Cible> {
        (0..self.n).find(|&r| self.cellule(r).contient(px, py))
            .map(|r| cible_de_rang(self.contenu, r))
    }
}

/// Le pointeur `(px, py)` agrandit-il le dock au repos `r` ?
pub const fn sous_influence(r: &Agencement, hauteur: u32, px: i32, py: i32) -> bool {
    py >= hauteur as i32 - HAUTEUR_ZONE as i32 && py < hauteur as i32
        && px >= r.cadre.x - CELLULE / 2 && px < r.cadre.x + r.cadre.w + CELLULE / 2
}

/// Cosinus sur `[0, π/2]` par sa serie : le noyau n'a pas de libm ici.
fn cosinus_quart(x: f32) -> f32 {
    let x2 = x * x;
    1.0 - x2 / 2.0 * (1.0 - x2 / 12.0 * (1.0 - x2 / 30.0 * (1.0 - x2 / 56.0)))
}

/// Agrandissement (0..=256) d'une icone a `d` pixels du pointeur : `cos²` de
/// BouchaudVisuels (`k = cos(d / portee × π/2)`, `s = 1 + (m − 1) k²`).
pub fn influence(d: i32) -> i32 {
    let d = if d < 0 { -d } else { d };
    if d >= RAYON_INFLUENCE {
        return 0;
    }
    let k = cosinus_quart(d as f32 / RAYON_INFLUENCE as f32 * core::f32::consts::FRAC_PI_2);
    ((k * k * 256.0 + 0.5) as i32).clamp(0, 256)
}

/// Pose les cellules a partir de `x0` ; rend la largeur de la plaque.
fn pose(a: &mut Agencement, x0: i32) -> i32 {
    let sep = if a.contenu.autres > 0 { a.largeur_separateur } else { 0 };
    let mut x = x0 + REMBOURRAGE;
    a.separateur = None;
    for r in 0..a.n {
        if r == 1 + a.contenu.epingles && sep > 0 {
            // Le filet au milieu de l'intervalle entre les deux groupes.
            a.separateur = Some(x + (sep - ECART) / 2);
            x += sep;
        }
        a.x[r] = x;
        x += a.w[r] + ECART;
    }
    if a.n == 0 {
        return 2 * REMBOURRAGE;
    }
    x - ECART + REMBOURRAGE - x0
}

/// Le dock pose pour le pointeur `pointeur` (`None` : au repos).
pub fn agence(largeur: u32, hauteur: u32, contenu: Contenu, pointeur: Option<(i32, i32)>) -> Agencement {
    let c = visible(largeur, contenu);
    let n = if capacite(largeur) == 0 { 0 } else { 1 + c.epingles + c.autres };
    let mut a = Agencement {
        cadre: Boite::default(),
        contenu: c,
        n,
        x: [0; MAX_CELLULES],
        w: [CELLULE; MAX_CELLULES],
        cote: [ICONE; MAX_CELLULES],
        separateur: None,
        largeur_separateur: SEPARATEUR,
    };
    let y = hauteur as i32 - MARGE_BAS - HAUTEUR;
    // 1. Au repos, centre.
    let w = pose(&mut a, 0);
    let x_repos = (largeur as i32 - w) / 2;
    pose(&mut a, x_repos);
    a.cadre = Boite { x: x_repos, y, w, h: HAUTEUR };
    // 2. Agrandissement : chaque icone selon la distance de son centre AU
    // REPOS au pointeur. Ces centres ne dependent pas du pointeur : le profil
    // ne glisse pas sous lui.
    let Some((px, py)) = pointeur else { return a };
    if n == 0 || !sous_influence(&a, hauteur, px, py) {
        return a;
    }
    let mut centres = [0; MAX_CELLULES];
    for r in 0..n {
        centres[r] = a.x[r] + CELLULE / 2;
    }
    // Comme `fit_tile` de BouchaudVisuels : quand le dock agrandi ne tiendrait pas dans
    // l'ecran, c'est l'agrandissement qui se reduit, jusqu'a ce qu'il tienne.
    let place = (largeur as i32 - 2 * OMBRE - w).max(0);
    let separateur = a.separateur;
    let mut amplitude = ICONE_MAX - ICONE;
    let croissance = loop {
        let mut croissance = 0;
        for r in 0..n {
            let centre = centres[r];
            let cote = ICONE + amplitude * influence(px - centre) / 256;
            a.cote[r] = cote;
            // `wv = slot × s` : la case grandit dans le meme rapport que l'icone.
            a.w[r] = (CELLULE * cote + ICONE / 2) / ICONE;
            croissance += a.w[r] - CELLULE;
        }
        if let Some(sx) = separateur {
            // `sep_s = 1 + (40/31 − 1) × cos²`.
            a.largeur_separateur = SEPARATEUR
                + SEPARATEUR * 9 * amplitude * influence(px - sx) / (31 * 256 * (ICONE_MAX - ICONE));
            croissance += a.largeur_separateur - SEPARATEUR;
        }
        if croissance <= place || amplitude == 0 {
            break croissance;
        }
        amplitude -= 1;
    };
    let x0 = x_repos - croissance / 2;
    let w = pose(&mut a, x0);
    a.cadre = Boite { x: x0, y, w, h: HAUTEUR };
    a
}

// ─── Infobulle ─────────────────────────────────────────────────────────────

/// Hauteur de l'infobulle.
pub const INFOBULLE_H: i32 = 24;
/// Ecart entre l'infobulle et le haut de la bande du dock.
pub const INFOBULLE_ECART: i32 = 4;
/// Rembourrage horizontal du texte de l'infobulle.
pub const INFOBULLE_REMBOURRAGE: i32 = 10;

/// L'infobulle de la cellule de rang `r`, dont le libelle mesure `texte`
/// pixels : centree au-dessus de la cellule, au-dessus de la bande du dock
/// (aucune icone ne la recouvre), gardee dans l'ecran.
pub fn infobulle(a: &Agencement, largeur: u32, hauteur: u32, r: usize, texte: i32) -> Boite {
    let c = a.cellule(r);
    let w = texte.max(0) + 2 * INFOBULLE_REMBOURRAGE;
    let x = (c.x + c.w / 2 - w / 2).clamp(4, (largeur as i32 - 4 - w).max(4));
    let haut = hauteur as i32 - HAUTEUR_ZONE as i32;
    Boite { x, y: haut - INFOBULLE_ECART - INFOBULLE_H, w, h: INFOBULLE_H }
}
