//! Registre d'animations Atelier, PUR (BOUCHAUD_ATELIER_ANIMATIONS_V1).
//!
//! # Ce que ce module est, et ce qu'il n'est pas
//!
//! Un registre BORNE d'animations datees sur l'horloge monotone : qui anime,
//! depuis quand, pour combien de temps, et quelle zone l'ecran doit recomposer.
//! Il ne dessine rien et ne connait ni le framebuffer ni l'allocateur : le
//! harnais hote l'inclut tel quel.
//!
//! Il n'est PAS le calcul des degats (`gui::transition`) : celui-ci dit quels
//! pixels une transition DISCRETE invalide. Ici on dit, a chaque trame d'une
//! transition CONTINUE, quelle zone la trame doit recouvrir -- et le
//! compositeur la verse dans les memes `Degats` que le reste.
//!
//! # Les trois regles qui empechent une animation de couter au repos
//!
//! 1. Un registre vide n'est pas `actif` : la boucle du bureau ne demande
//!    alors aucune trame de plus qu'avant (le test hote le verifie).
//! 2. Une animation finie est RETIREE par `termine`, qui rend sa derniere zone
//!    pour une ultime trame propre : aucune ne survit a sa duree.
//! 3. La capacite est fixe (`CAPACITE`). Lancer sur un registre plein evince la
//!    plus ancienne et la RENDS a l'appelant, qui recompose sa zone et libere
//!    ce qu'elle portait : une rafale d'ouvertures ne fait rien fuir.

use super::dock::Boite;
use super::mouvement::{applique, Courbe, PLEIN};
use super::ressort::{self, Ressort};

/// Nombre d'animations simultanees au plus.
pub const CAPACITE: usize = 8;

/// Memoire que les instantanes de fermeture peuvent retenir ENSEMBLE, en
/// octets. Une fenetre plein ecran 1920x1080 pese 8,3 Mo : sans plafond, huit
/// fermetures rapprochees retiendraient 66 Mo le temps d'un fondu. Au-dela du
/// budget, la fenetre se ferme sans animation -- c'est l'animation qui cede,
/// jamais la memoire.
pub const BUDGET_INSTANTANES_OCTETS: usize = 16 << 20;

/// Un instantane de `nouveau` octets peut-il etre retenu quand `retenus`
/// octets le sont deja ?
pub const fn admet_instantane(retenus: usize, nouveau: usize) -> bool {
    nouveau <= BUDGET_INSTANTANES_OCTETS
        && retenus.saturating_add(nouveau) <= BUDGET_INSTANTANES_OCTETS
}

/// `debut_ms` d'une animation lancee mais pas encore montree.
///
/// Une animation ne commence pas quand on la LANCE, mais a la premiere trame
/// qui la COMPOSE. Sous TCG, la premiere trame apres l'ouverture d'une fenetre
/// (plein ecran, contenu neuf) coute pres de 100 ms : datee de la creation,
/// une ouverture de 200 ms etait a moitie finie avant d'etre vue, et la
/// mesure n'en montrait qu'une trame.
pub const EN_ATTENTE: u64 = u64::MAX;

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
/// Allure des mouvements, en pour cent, et droit de depasser leur place : les
/// choix de la personne (`personnalisation`).
pub static ALLURE: AtomicU32 = AtomicU32::new(100);
pub static SOUPLE: AtomicBool = AtomicBool::new(true);

/// Reglage utilisateur du mouvement.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Fondu, translation et echelle.
    Normal,
    /// Fondu seul, plus court : aucun deplacement a l'ecran.
    Reduit,
    /// Aucune animation : l'etat final s'affiche a la trame suivante.
    Aucun,
}

/// Ce qui est anime.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Nature {
    /// Une fenetre apparait : opacite 0 -> 1, monte de `DECALAGE_OUVERTURE`.
    Ouverture,
    /// Une fenetre disparait : son INSTANTANE (copie de pixels, jamais sa
    /// surface) s'efface et se reduit legerement.
    Fermeture,
    /// Une cellule du dock prend le survol : fondu de l'infobulle.
    Survol,
    /// BOUCHAUD_ATELIER2_REBOND_V1 : l'icone d'une application lancee depuis
    /// le dock saute deux fois (un grand bond, un petit), dans sa bande.
    Rebond,
    /// Effet « genie » de BouchaudVisuels : la fenetre s'ecoule en entonnoir vers sa
    /// place dans le dock.
    Reduction,
    /// Le meme entonnoir a l'envers : la fenetre ressort du dock.
    Retour,
    /// Agrandir ou restaurer : l'image glisse d'un cadre a l'autre, puis se
    /// fond dans la fenetre reelle.
    Zoom,
    /// Un ilot grandit jusqu'a devenir le panneau qu'il ouvre.
    Deploie,
    /// Le panneau se replie dans son ilot.
    Replie,
    /// Les icones du dock grandissent a l'arrivee du pointeur.
    Loupe,
    /// La rangee d'ilots revient a l'ecran, ou passe sous son bord.
    Emerge,
    Plonge,
}

/// Part du zoom pendant laquelle la fenetre reelle reste cachee (255 ms sur
/// 340), puis le fondu.
pub const ZOOM_DEPLACEMENT: u32 = 750;

/// Une animation en cours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Animation {
    /// Identifiant de ce qui est anime (fenetre ou instantane).
    pub cle: u64,
    pub nature: Nature,
    pub debut_ms: u64,
    pub duree_ms: u32,
    /// Opacite de depart d'une fermeture (une fenetre fermee en cours
    /// d'ouverture part de l'opacite qu'elle avait, sans saut).
    pub depart: u8,
    /// Zone que la DERNIERE trame a recouverte. La trame suivante recouvre
    /// celle-ci ET la nouvelle : une fenetre deplacee pendant son ouverture ne
    /// laisse pas de bande derriere elle.
    pub bornes: Boite,
}

impl Animation {
    pub const fn fin_ms(&self) -> u64 {
        self.debut_ms.saturating_add(self.duree_ms as u64)
    }

    /// Millisecondes jouees a `maintenant_ms`, a l'allure choisie.
    fn jouees(&self, maintenant_ms: u64) -> u64 {
        maintenant_ms.saturating_sub(self.debut_ms) * ALLURE.load(Relaxed) as u64 / 100
    }

    /// Avancement brut, 0..=PLEIN.
    pub fn avancement(&self, maintenant_ms: u64) -> u32 {
        if self.debut_ms == EN_ATTENTE {
            return if self.duree_ms == 0 { PLEIN } else { 0 };
        }
        let ecoule = self.jouees(maintenant_ms);
        if ecoule >= self.duree_ms as u64 {
            return PLEIN;
        }
        (ecoule * PLEIN as u64 / self.duree_ms as u64) as u32
    }

    /// Avancement apres la courbe de la nature.
    pub fn progression(&self, maintenant_ms: u64) -> u32 {
        if let Some(r) = ressort_de(self.nature).filter(|_| self.duree_ms == duree_ms(Mode::Normal, self.nature)) {
            if self.avancement(maintenant_ms) >= PLEIN { return PLEIN; }
            return r.avance(self.ecoule(maintenant_ms));
        }
        applique(courbe(self.nature), self.avancement(maintenant_ms))
    }

    /// Millisecondes depuis la premiere trame montree.
    pub fn ecoule(&self, maintenant_ms: u64) -> u64 {
        if self.debut_ms == EN_ATTENTE { 0 } else { self.jouees(maintenant_ms) }
    }
}

/// Le ressort d'une nature en mode normal ; les autres suivent une courbe. Son
/// avancement peut depasser `PLEIN` avant de s'y poser.
pub fn ressort_de(nature: Nature) -> Option<Ressort> {
    let r = match nature {
        Nature::Ouverture | Nature::Deploie => Some(ressort::PANNEAU),
        Nature::Survol | Nature::Loupe => Some(ressort::SUIVI),
        Nature::Replie => Some(ressort::RETRAIT),
        Nature::Emerge => Some(ressort::EMERGE),
        Nature::Plonge => Some(ressort::PLONGE),
        _ => None,
    }?;
    Some(if SOUPLE.load(Relaxed) { r } else { Ressort { zeta: 1.0, ..r } })
}

/// La courbe de chaque nature : une ouverture decelere (elle arrive), une
/// fermeture accelere puis se pose (elle s'en va sans trainer).
pub const fn courbe(nature: Nature) -> Courbe {
    match nature {
        Nature::Ouverture => Courbe::SortieCubique,
        Nature::Fermeture => Courbe::EntreeSortieCubique,
        Nature::Survol => Courbe::SortieCubique,
        // Le profil du bond est dans `hauteur_rebond` : le temps reste lineaire.
        Nature::Rebond => Courbe::Lineaire,
        Nature::Reduction | Nature::Retour => Courbe::Mac,
        // Deux temps (deplacement, fondu) : la courbe est dans `zoom`.
        Nature::Zoom => Courbe::Lineaire,
        // Portees par un ressort (`ressort_de`).
        _ => Courbe::SortieCubique,
    }
}

/// Duree d'une nature dans un mode. Zero veut dire « pas d'animation ».
pub const fn duree_ms(mode: Mode, nature: Nature) -> u32 {
    match (mode, nature) {
        (Mode::Normal, Nature::Ouverture) => 380,
        (Mode::Normal, Nature::Fermeture) => 150,
        (Mode::Reduit, Nature::Ouverture) => 110,
        (Mode::Reduit, Nature::Fermeture) => 90,
        (Mode::Normal, Nature::Survol) | (Mode::Normal, Nature::Loupe) => 260,
        (Mode::Reduit, Nature::Survol) => 80,
        // Le rebond est un DEPLACEMENT : le mode reduit n'en garde rien.
        (Mode::Normal, Nature::Rebond) => ressort::BOND_MS,
        (Mode::Reduit, Nature::Rebond) => 0,
        (Mode::Normal, Nature::Reduction) | (Mode::Normal, Nature::Retour) => 420,
        (Mode::Normal, Nature::Zoom) => 340,
        // Le temps qu'il faut au ressort pour se poser au demi-pixel pres.
        (Mode::Normal, Nature::Deploie) => 560,
        (Mode::Normal, Nature::Replie) => 380,
        (Mode::Normal, Nature::Emerge) => 400,
        (Mode::Normal, Nature::Plonge) => 260,
        // Des deplacements : le mode reduit n'en garde rien.
        (Mode::Reduit, Nature::Deploie) | (Mode::Reduit, Nature::Replie) | (Mode::Reduit, Nature::Loupe)
        | (Mode::Reduit, Nature::Emerge) | (Mode::Reduit, Nature::Plonge) => 0,
        (Mode::Reduit, Nature::Reduction) | (Mode::Reduit, Nature::Retour)
        | (Mode::Reduit, Nature::Zoom) => 0,
        (Mode::Aucun, _) => 0,
    }
}

/// Translation verticale d'une ouverture, en pixels, au depart.
pub const DECALAGE_OUVERTURE: i32 = 10;
/// Reduction d'une fermeture, en pour mille, a l'arrivee.
pub const REDUCTION_FERMETURE: u32 = 40;

/// Decalage vers le bas d'une fenetre qui s'ouvre, a la progression `p`.
pub const fn decalage(mode: Mode, p: u32) -> i32 {
    match mode {
        Mode::Normal => {
            let p = if p > PLEIN { PLEIN } else { p };
            (DECALAGE_OUVERTURE as u32 * (PLEIN - p) / PLEIN) as i32
        }
        _ => 0,
    }
}

/// Echelle (pour mille) d'un instantane qui se ferme, a la progression `p`.
pub const fn echelle(mode: Mode, p: u32) -> u32 {
    match mode {
        Mode::Normal => {
            let p = if p > PLEIN { PLEIN } else { p };
            PLEIN - REDUCTION_FERMETURE * p / PLEIN
        }
        _ => PLEIN,
    }
}

/// Opacite (0..=255) a la progression `p`.
pub const fn opacite(nature: Nature, depart: u8, p: u32) -> u8 {
    let p = if p > PLEIN { PLEIN } else { p };
    match nature {
        Nature::Ouverture => (255 * p / PLEIN) as u8,
        Nature::Fermeture => (depart as u32 * (PLEIN - p) / PLEIN) as u8,
        Nature::Survol => (255 * p / PLEIN) as u8,
        Nature::Rebond => 255,
        _ => 255,
    }
}

/// `smoothstep` en milliemes : 0 avant `e0`, 1000 apres `e1`.
pub const fn lisse(e0: i64, e1: i64, x: i64) -> i64 {
    if x <= e0 {
        return 0;
    }
    if x >= e1 {
        return 1000;
    }
    let t = (x - e0) * 1000 / (e1 - e0);
    t * t * (3000 - 2 * t) / 1_000_000
}

/// Genie : ou se trouve la ligne `v` (0 en haut de la fenetre, 1000 en bas) a
/// l'instant `p` (0 = fenetre a sa place, 1000 = dans le dock). Rend
/// `(y, bord gauche, bord droit)`. C'est `StripAt` de leur `genio.cpp`.
pub const fn genie(fenetre: Boite, place: Boite, p: u32, v: u32) -> (i32, i32, i32) {
    let (p, v) = (p as i64, v as i64);
    // Le bas part le premier, le haut suit.
    let a = lisse(50 + (1000 - v) * 35 / 100, 1000, p);
    let y0 = fenetre.y as i64 * 1000 + fenetre.h as i64 * v;
    let y1 = place.y as i64 * 1000 + place.h as i64 * v;
    let y = (y0 + (y1 - y0) * a / 1000) / 1000;
    // La largeur depend de la hauteur a l'ecran : une courbe en S entre la
    // largeur de la fenetre (en haut) et celle de la place (en bas).
    let c = if place.y - fenetre.y > 1 { lisse(fenetre.y as i64, place.y as i64, y) } else { 1000 };
    let k = c * lisse(0, 350, p) / 1000;
    let gauche = fenetre.x as i64 + (place.x - fenetre.x) as i64 * k / 1000;
    let d0 = (fenetre.x + fenetre.w) as i64;
    let droite = d0 + ((place.x + place.w) as i64 - d0) * k / 1000;
    (y as i32, gauche as i32, droite as i32)
}

/// Genie : la fenetre s'efface en entrant dans le dock.
pub const fn opacite_genie(p: u32) -> u8 {
    (255 * (1000 - lisse(750, 1000, p as i64)) / 1000) as u8
}

/// Zoom : le cadre et l'opacite de l'image au temps `t` (0..=1000).
pub const fn zoom(depart: Boite, arrivee: Boite, t: u32) -> (Boite, u8) {
    if t >= ZOOM_DEPLACEMENT {
        let reste = PLEIN.saturating_sub(t);
        return (arrivee, (255 * reste / (PLEIN - ZOOM_DEPLACEMENT)) as u8);
    }
    let e = applique(Courbe::Mac, t * PLEIN / ZOOM_DEPLACEMENT) as i32;
    (Boite {
        x: depart.x + (arrivee.x - depart.x) * e / 1000,
        y: depart.y + (arrivee.y - depart.y) * e / 1000,
        w: depart.w + (arrivee.w - depart.w) * e / 1000,
        h: depart.h + (arrivee.h - depart.h) * e / 1000,
    }, 255)
}

/// Hauteur d'un bond de `max` pixels a la progression `p` : elan, montee, chute,
/// petit rebond (`ressort::bond`). Nulle au depart et a l'arrivee.
pub fn hauteur_rebond(max: i32, p: u32) -> i32 {
    (max as f32 * ressort::bond(p.min(PLEIN) as f32 / PLEIN as f32) + 0.5) as i32
}

/// La boite `x` du chemin de `de` a `vers` (0.0 : au depart ; au-dela de 1.0 : le
/// ressort depasse).
pub fn boite_entre(de: Boite, vers: Boite, x: f32) -> Boite {
    let m = |a: i32, b: i32| {
        let v = a as f32 + (b - a) as f32 * x;
        (if v < 0.0 { v - 0.5 } else { v + 0.5 }) as i32
    };
    let (g, h) = (m(de.x, vers.x), m(de.y, vers.y));
    let (d, b) = (m(de.x + de.w, vers.x + vers.w), m(de.y + de.h, vers.y + vers.h));
    Boite { x: g, y: h, w: (d - g).max(1), h: (b - h).max(1) }
}

/// Opacite (0..=255) du contenu d'un panneau, `ms` apres le debut du mouvement :
/// il entre une fois la plaque en route, et sort avant qu'elle ne se referme.
pub const fn opacite_contenu(nature: Nature, ms: u64) -> u32 {
    let (retard, duree) = match nature {
        Nature::Replie => (0, ressort::CONTENU_SORT_MS as u64),
        _ => (40, ressort::CONTENU_ENTRE_MS as u64),
    };
    let passe = ms.saturating_sub(retard);
    let k = if passe >= duree { 255 } else { (passe * 255 / duree) as u32 };
    if matches!(nature, Nature::Replie) { 255 - k } else { k }
}

/// Union de deux boites ; une boite vide est neutre.
pub const fn union(a: Boite, b: Boite) -> Boite {
    if a.w <= 0 || a.h <= 0 {
        return b;
    }
    if b.w <= 0 || b.h <= 0 {
        return a;
    }
    let x0 = if a.x < b.x { a.x } else { b.x };
    let y0 = if a.y < b.y { a.y } else { b.y };
    let ax1 = a.x + a.w;
    let bx1 = b.x + b.w;
    let ay1 = a.y + a.h;
    let by1 = b.y + b.h;
    let x1 = if ax1 > bx1 { ax1 } else { bx1 };
    let y1 = if ay1 > by1 { ay1 } else { by1 };
    Boite { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

/// Le registre. Aucune allocation : `CAPACITE` cases.
#[derive(Clone, Copy, Debug)]
pub struct Registre {
    cases: [Option<Animation>; CAPACITE],
}

impl Registre {
    pub const fn neuf() -> Self {
        Self { cases: [None; CAPACITE] }
    }

    /// Y a-t-il une trame a demander ?
    pub fn actif(&self) -> bool {
        self.cases.iter().any(|c| c.is_some())
    }

    pub fn nombre(&self) -> usize {
        self.cases.iter().filter(|c| c.is_some()).count()
    }

    /// Lance `a`. Remplace une animation de meme cle et de meme nature. Sur un
    /// registre plein, evince la plus ancienne et la rend : l'appelant doit
    /// recomposer sa zone et liberer ce qu'elle portait.
    pub fn lance(&mut self, a: Animation) -> Option<Animation> {
        if let Some(c) = self.cases.iter_mut()
            .find(|c| matches!(c, Some(x) if x.cle == a.cle && x.nature == a.nature))
        {
            let ancienne = c.take();
            *c = Some(Animation { bornes: union(a.bornes, ancienne.map_or(a.bornes, |x| x.bornes)), ..a });
            return None;
        }
        if let Some(c) = self.cases.iter_mut().find(|c| c.is_none()) {
            *c = Some(a);
            return None;
        }
        let (rang, _) = self.cases.iter().enumerate()
            .min_by_key(|(_, c)| c.map_or(u64::MAX, |x| x.debut_ms))?;
        let evincee = self.cases[rang].take();
        self.cases[rang] = Some(a);
        evincee
    }

    /// L'animation de `cle` et `nature`, si elle est en cours.
    pub fn cherche(&self, cle: u64, nature: Nature) -> Option<Animation> {
        self.cases.iter().flatten().copied().find(|x| x.cle == cle && x.nature == nature)
    }

    /// L'animation de `cle`, quelle que soit sa nature.
    pub fn par_cle(&self, cle: u64) -> Option<Animation> {
        self.cases.iter().flatten().copied().find(|x| x.cle == cle)
    }

    /// Retire l'animation de `cle` (toutes natures) et rend la premiere trouvee.
    pub fn annule(&mut self, cle: u64, nature: Nature) -> Option<Animation> {
        let c = self.cases.iter_mut()
            .find(|c| matches!(c, Some(x) if x.cle == cle && x.nature == nature))?;
        c.take()
    }

    /// Note la zone recouverte par la trame courante, et rend celle a
    /// invalider : l'ancienne ET la nouvelle.
    pub fn recouvre(&mut self, cle: u64, nature: Nature, zone: Boite) -> Option<Boite> {
        let a = self.cases.iter_mut().flatten()
            .find(|x| x.cle == cle && x.nature == nature)?;
        let total = union(a.bornes, zone);
        a.bornes = zone;
        Some(total)
    }

    /// Retire les animations finies a `maintenant_ms`, en rendant chacune a
    /// `f` (derniere zone a recomposer, ressources a liberer).
    pub fn termine(&mut self, maintenant_ms: u64, mut f: impl FnMut(Animation)) {
        for c in self.cases.iter_mut() {
            if let Some(a) = *c {
                if maintenant_ms >= a.fin_ms() {
                    *c = None;
                    f(a);
                }
            }
        }
    }

    /// Date de `maintenant_ms` chaque animation encore en attente : appele
    /// au debut d'une trame composee.
    pub fn demarre(&mut self, maintenant_ms: u64) {
        for a in self.cases.iter_mut().flatten() {
            if a.debut_ms == EN_ATTENTE {
                a.debut_ms = maintenant_ms;
            }
        }
    }

    /// Les animations en cours.
    pub fn en_cours(&self) -> impl Iterator<Item = &Animation> {
        self.cases.iter().flatten()
    }
}
