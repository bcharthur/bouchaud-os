//! Geometrie de l'ilot des applications (BOUCHAUD_ILOTS_V1).
//!
//! Pur : prend les dimensions de l'ecran, ce que le dock contient et la
//! position du pointeur ; rend des boites. Le peintre (`widgets::draw_taskbar`),
//! le test d'impact (`widgets::cible_dock`), l'infobulle et les degats en
//! derivent tous : ils ne peuvent pas designer deux docks differents.
//!
//! # Le contenu
//!
//! Le dernier ilot de la rangee du bas (`ilots`), a `MARGE_BAS` du bord :
//!   * la cellule Applications (ouvre la carte des applications) ;
//!   * les applications EPINGLEES, lancables meme fermees (un trait sous
//!     l'icone dit qu'une fenetre est ouverte) ;
//!   * apres un separateur, une cellule par fenetre ouverte d'une application
//!     non epinglee (DOOM, un client ring 3 quelconque).
//! Ce module ne connait que des NOMBRES : quelles applications sont epinglees
//! et quelles fenetres sont « autres » est decide par `window` et `widgets`.
//!
//! # L'agrandissement
//!
//! Une icone grandit SUR PLACE sous le pointeur, selon `cos²` de la distance.
//! Ni la plaque ni les cases ne bougent : les ilots voisins restent en place et
//! ce qui est sous le pointeur est toujours ce que le clic designe.
//!
//! # La zone
//!
//! La BANDE du bas (`HAUTEUR_ZONE`, egale a `disposition::HAUTEUR_ZONE_DOCK`)
//! contient la rangee, sa marge, son ombre et le debord des icones agrandies ou
//! en rebond : aucune n'en sort (verifie par le test d'hote).

/// Case d'une application.
pub const CELLULE: i32 = 44;
/// Cote de l'icone au repos.
pub const ICONE: i32 = 32;
/// Cote de l'icone au sommet de l'agrandissement : elle tient dans sa case.
pub const ICONE_MAX: i32 = 44;
/// Trait « ouverte », et trait de l'application active.
pub const POINT: i32 = 6;
pub const TRAIT_ACTIF: i32 = 16;
/// Marge laterale interieure.
pub const REMBOURRAGE: i32 = 8;
/// Marge au-dessus des icones.
pub const REMBOURRAGE_HAUT: i32 = 7;
/// Marge sous les icones : le trait y tient.
pub const REMBOURRAGE_BAS: i32 = 9;
/// Place du separateur.
pub const SEPARATEUR: i32 = 17;
/// Hauteur du dock lui-meme.
pub const HAUTEUR: i32 = REMBOURRAGE_HAUT + ICONE + REMBOURRAGE_BAS;
/// Ecart entre le dock et le bas de l'ecran.
pub const MARGE_BAS: i32 = 10;
/// Rayon des coins : une pilule.
pub const RAYON: u32 = HAUTEUR as u32 / 2;
/// Debord lateral de l'ombre du dock (egal a `ombre::PEINTE`).
pub const OMBRE: i32 = 20;
/// Bande du bas reservee a la rangee. Egale a `disposition::HAUTEUR_ZONE_DOCK`.
pub const HAUTEUR_ZONE: u32 = 80;
/// Marge laterale minimale entre le dock et les bords de l'ecran.
pub const MARGE_LATERALE: i32 = 12;
/// Portee de l'agrandissement : une case et demie.
pub const RAYON_INFLUENCE: i32 = CELLULE * 3 / 2;
/// Nombre maximal de cellules (Applications comprise).
pub const MAX_CELLULES: usize = 24;
/// Hauteur maximale d'un rebond de lancement, en pixels.
pub const REBOND_MAX: i32 = 15;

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
    let n = (utile / CELLULE) as usize;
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
            y: self.ligne_icones() + 3,
            w: largeur,
            h: 3,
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

/// Pas et marge des cases dans l'ilot de Smooth (`views/bar.rs` : `SLOT`, `apps`).
pub const PAS_SMOOTH: i32 = 42;
const BORD_SMOOTH: i32 = 5;

/// Le dock tel que la barre de Smooth l'a pose : `ilot`, `cellules` cases. Le
/// clic, l'infobulle et les fenetres qui s'y rangent visent ce qu'elle montre.
pub fn pose_par_smooth(ilot: Boite, contenu: Contenu, cellules: usize) -> Agencement {
    let n = cellules.min(1 + contenu.epingles + contenu.autres).min(MAX_CELLULES);
    let epingles = contenu.epingles.min(n.saturating_sub(1));
    let mut a = Agencement {
        cadre: Boite { y: ilot.y - (HAUTEUR - ilot.h) / 2, h: HAUTEUR, ..ilot },
        contenu: Contenu { epingles, autres: n.saturating_sub(1 + epingles) },
        n,
        x: [0; MAX_CELLULES],
        w: [PAS_SMOOTH; MAX_CELLULES],
        cote: [ICONE; MAX_CELLULES],
        separateur: None,
    };
    for r in 0..n { a.x[r] = ilot.x + BORD_SMOOTH + r as i32 * PAS_SMOOTH; }
    a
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

/// Largeur de la plaque pour ce contenu.
pub const fn largeur(c: Contenu) -> i32 {
    2 * REMBOURRAGE + (1 + c.epingles + c.autres) as i32 * CELLULE
        + if c.autres > 0 { SEPARATEUR } else { 0 }
}

/// Le dock pose pour le pointeur `pointeur` (`None` : au repos). `gauche` :
/// place prise par les ilots qui le precedent (`ilots::Rangee::gauche`) ;
/// l'ensemble est centre. `force` : celle de la loupe, en 256es (un ressort :
/// elle depasse 256 un instant).
pub fn agence(largeur: u32, hauteur: u32, gauche: i32, contenu: Contenu,
    pointeur: Option<(i32, i32)>, force: i32) -> Agencement {
    let place = (largeur as i32 - gauche).max(0) as u32;
    let c = visible(place, contenu);
    let n = if capacite(place) == 0 { 0 } else { 1 + c.epingles + c.autres };
    let w = if n == 0 { 2 * REMBOURRAGE } else { self::largeur(c) };
    let cadre = Boite { x: gauche + (place as i32 - w) / 2, y: hauteur as i32 - MARGE_BAS - HAUTEUR, w, h: HAUTEUR };
    let mut a = Agencement {
        cadre,
        contenu: c,
        n,
        x: [0; MAX_CELLULES],
        w: [CELLULE; MAX_CELLULES],
        cote: [ICONE; MAX_CELLULES],
        separateur: None,
    };
    let mut x = cadre.x + REMBOURRAGE;
    for r in 0..n {
        if r == 1 + c.epingles {
            a.separateur = Some(x + SEPARATEUR / 2);
            x += SEPARATEUR;
        }
        a.x[r] = x;
        x += CELLULE;
    }
    let Some((px, py)) = pointeur else { return a };
    if n > 0 && sous_influence(&a, hauteur, px, py) {
        for r in 0..n {
            let k = influence(px - a.x[r] - CELLULE / 2) * force / 256;
            a.cote[r] = ICONE + (ICONE_MAX - ICONE) * k / 256;
        }
    }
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
