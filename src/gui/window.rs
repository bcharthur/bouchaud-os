//! Fenetres et types partages du gestionnaire de fenetres.

use crate::gui::framebuffer::{height, width};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

// BOUCHAUD_GUI_COQUILLE_V1
//
// Les deux barres faisaient ONZE pixels. C'est la hauteur d'une ligne de texte
// bitmap 8x8 plus deux, et cela se voyait : des libelles colles aux bords, des
// boutons de neuf pixels, aucune place pour un rayon ni pour une marge. Le
// reste du bureau -- fenetres arrondies, ombres portees, titres en DejaVu --
// avait avance sans elles.
//
// Trente pixels laissent respirer un texte de treize, un bouton arrondi de
// vingt-deux et huit pixels de marge. Toutes les geometries en descendent, y
// compris celles du menu et des boutons : rien ici n'est un nombre pose a la
// main deux fois.
pub(crate) const BAR_H: usize = 0;        // place reservee en haut : aucune (BOUCHAUD_ILOTS_V1)

/// Bande du bas reservee au dock Atelier : dock, marge et ombre.
/// BOUCHAUD_VISUELS_BUREAU_V1 : titre central et raccourcis de l'ancien bureau.
pub(crate) const RACCOURCIS_BUREAU: bool = false;
pub(crate) const DOCK_H: usize = crate::gui::atelier::dock::HAUTEUR_ZONE as usize;

/// Marge verticale d'un bouton dans une barre, en haut comme en bas.
pub(crate) const MARGE_BARRE: i32 = 4;

/// Hauteur d'un bouton de barre : la barre, moins ses deux marges.
pub(crate) const BOUTON_BARRE_H: i32 = BAR_H as i32 - MARGE_BARRE * 2;
pub(crate) const TITLE_H: i32 = crate::gui::windowing::TITLEBAR_HEIGHT as i32;
pub(crate) const MIN_W: i32 = 90;
pub(crate) const MIN_H: i32 = 50;
pub(crate) const MENU_ITEM_H: i32 = 30;    // hauteur d'un item du menu Démarrer
pub(crate) const MENU_HEADER_H: i32 = 10;  // zone vide en haut du menu
pub(crate) const MENU_W: i32 = 226;        // largeur du menu Démarrer

// Les constantes ci-dessus et celles de `gui::disposition` decrivent le MEME
// bureau. Elles sont declarees deux fois parce que l'une doit rester pure et
// testable sur l'hote ; ces assertions garantissent qu'elles ne peuvent pas
// diverger sans casser la compilation.
const _: () = {
    assert!(BAR_H as u32 == crate::gui::disposition::HAUTEUR_BARRE);
    assert!(DOCK_H as u32 == crate::gui::disposition::HAUTEUR_ZONE_DOCK);
    assert!(crate::gui::atelier::dock::ICONE_MAX as usize <= crate::gui::icones::TAILLE_DOCK_MAX);
    assert!(crate::gui::atelier::dock::OMBRE == crate::gui::atelier::ombre::PEINTE);
    assert!(crate::gui::atelier::centre::OMBRE == crate::gui::atelier::ombre::DEBORD);
    assert!(crate::gui::disposition::DEBORD_VERRE as i32 == crate::gui::atelier::ombre::DEBORD);
    assert!(MENU_ITEM_H == crate::gui::disposition::HAUTEUR_LIGNE_MENU);
    assert!(MENU_HEADER_H == crate::gui::disposition::ENTETE_MENU);
    // Deux entrees du menu ne partagent jamais un `kind` : la seconde ouvrirait
    // l'application de la premiere (KIND_TACHES et KIND_LOGICIELS valaient 12,
    // chacun unique dans sa branche).
    let mut i = 0;
    while i < MENU.len() {
        let mut j = i + 1;
        while j < MENU.len() {
            assert!(MENU[i].1 != MENU[j].1);
            j += 1;
        }
        i += 1;
    }
    // Le debord d'ombre pilote DEUX choses qui doivent coincider : ce que
    // `paint_window_shape` peint (SHADOW_EXTENT anneaux) et ce que
    // `disposition::empreinte_fenetre_peinte` declare occupe. Quand elles ont
    // diverge, chaque fenetre deplacee a laisse une bande sombre a l'ecran.
    assert!(
        crate::gui::windowing::manager::SHADOW_EXTENT
            == crate::gui::disposition::DEBORD_OMBRE
    );
};

/// `kind` du navigateur.
///
/// Il fabrique desormais une fenetre comme les autres. Le programme vit toujours
/// en ring 3 (`tools/userland/navigateur/`), mais il ne prend plus l'ecran : il
/// peint dans une surface partagee que le gestionnaire de fenetres compose dans
/// sa fenetre. Voir `gui::client`.
pub(crate) const KIND_NAVIGATEUR: usize = 6;
/// Le journal noyau. Il n'a pas d'icone de bureau : c'est un outil de
/// diagnostic, pas une application qu'on lance tous les jours, et le menu
/// Demarrer est exactement l'endroit ou on va le chercher quand on en a besoin.
pub(crate) const KIND_JOURNAL: usize = 7;
/// Logiciels non natifs : telechargement, installation, ouverture (ring 3).
pub(crate) const KIND_LOGICIELS: usize = 12;

/// Taille de la zone utile du navigateur, en pixels.
///
/// Elle est **fixe** pour ce jalon, et c'est assume : la surface partagee est
/// allouee une fois et Qt dimensionne son ecran dessus au demarrage. Redimensionner
/// la fenetre demanderait de reallouer la surface, de la reprojeter dans le client
/// et de faire admettre a `linuxfb` un changement de resolution a chaud — trois
/// chantiers qui n'ont rien a voir entre eux, et aucun qui doive retarder le
/// moment ou le navigateur devient une fenetre.
/// Nom du navigateur, tel qu'il apparait pour qui utilise la machine.
///
/// Il est ecrit **une fois**. Le bureau, le menu Demarrer, la barre de titre et
/// la barre des taches le lisent ici. « Nautile » est le produit ; Ladybird, le
/// moteur qu'il execute, garde son nom dans les journaux, les chemins et les
/// licences.
pub(crate) const TITRE_NAVIGATEUR: &str = "Nautile";
/// Le terminal et son agent.
pub(crate) const TITRE_COMMANDE: &str = "Bouchaud Commande";

/// Le rectangle d'une fenetre maximisee : tout l'ecran, barres comprises
/// (BOUCHAUD_PLEIN_ECRAN_V1).
///
/// LA definition. Elle etait ecrite trois fois -- dans `toggle_max`, dans le
/// `Maximize` de `route_window_command`, et dans le `Snap` juste dessous. Trois
/// copies d'une expression que personne ne relit ensemble, et dont la surface
/// partagee d'un client depend maintenant pour sa taille : une divergence d'un
/// pixel se serait vue comme une bande sale au bord d'une fenetre maximisee, et
/// aurait ete cherchee dans le compositeur.
pub(crate) fn rect_maximise() -> crate::gui::windowing::Rect {
    crate::gui::windowing::Rect::new(0, 0, width() as u32, height() as u32)
}

/// La place entre les deux barres : celle que se partagent les fenetres aimantees.
pub(crate) fn zone_de_travail() -> crate::gui::windowing::Rect {
    crate::gui::windowing::Rect::new(0, BAR_H as i32, width() as u32,
        (height() - BAR_H - DOCK_H) as u32)
}

// BOUCHAUD_PLEIN_ECRAN_V1 : une fenetre agrandie au premier plan prend tout
// l'ecran. Les barres s'effacent ; le Dock revient quand le pointeur touche le
// bas. Une barre cachee n'est ni peinte, ni cliquable.
static BARRE_CACHEE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static DOCK_CACHE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub(crate) fn barre_haute_visible() -> bool {
    !BARRE_CACHEE.load(core::sync::atomic::Ordering::Relaxed)
}
pub(crate) fn dock_visible() -> bool {
    !DOCK_CACHE.load(core::sync::atomic::Ordering::Relaxed)
}
/// Applique l'etat des barres ; dit lesquelles ont change (haut, dock).
pub(crate) fn regle_barres(wins: &[Win], panneau_ouvert: bool, my: i32) -> (bool, bool) {
    use core::sync::atomic::Ordering::Relaxed;
    let plein = !panneau_ouvert && wins.iter().rev().find(|w| !w.min).is_some_and(|w|
        w.placement == crate::gui::windowing::WindowPlacement::Maximized
            // Les barres restent pendant que l'image s'agrandit.
            && !crate::gui::atelier::effets::masquee(w.id.get()));
    let h = height() as i32;
    // Une video ou un jeu garde le bas de l'ecran : ses commandes y sont.
    let reserve = plein && wins.iter().rev().find(|w| !w.min).is_some_and(|w| w.plein_ecran());
    let appele = !reserve && (my >= h - 2 || (dock_visible() && my >= h - DOCK_H as i32));
    let dock_cache = plein && !appele;
    AUTRES.store(fenetres_autres(wins).count(), Relaxed);
    // Les ilots et le dock forment une seule rangee : ils partent ensemble.
    (BARRE_CACHEE.swap(dock_cache, Relaxed) != dock_cache, DOCK_CACHE.swap(dock_cache, Relaxed) != dock_cache)
}

/// Rayon des coins : aucun en plein ecran, le fond s'y verrait.
pub(crate) fn rayon(w: &Win) -> u32 {
    if w.placement == crate::gui::windowing::WindowPlacement::Maximized { 0 }
    else { crate::gui::theme::RADIUS_WINDOW }
}

/// Plus grande zone utile que le bureau puisse donner : l'ecran entier, pour un
/// programme en plein ecran.
///
/// BOUCHAUD_C14_SURFACE_ALLOUEE_AU_MAXIMUM_V1 : c'est la taille a laquelle la
/// surface d'un client est allouee, une fois pour toutes.
pub(crate) fn zone_maximale() -> (usize, usize) {
    (width(), height())
}

pub(crate) const NAV_LARGEUR: i32 = 1100;
pub(crate) const NAV_HAUTEUR: i32 = 604;

/// Entrees du menu Demarrer : (libelle, `kind` passe a `make_app`).
///
/// Le `kind` est explicite et non deduit de la position : retirer une entree ne
/// doit pas decaler silencieusement les autres vers la mauvaise application.
pub(crate) const MENU: [(&str, usize); 25] = [
    (TITRE_NAVIGATEUR, KIND_NAVIGATEUR), ("DOOM", KIND_DOOM),
    (TITRE_COMMANDE, 0), ("Fichiers", 1), ("Moniteur", KIND_MONITEUR), ("Tâches", KIND_TACHES),
    ("Réglages", KIND_SERVICES),
    ("Calculatrice", 4), ("Rustpad", 5), ("Journal", KIND_JOURNAL),
    ("Notes", KIND_NOTES), ("Insights", KIND_INSIGHTS), ("Logiciels", KIND_LOGICIELS),
    ("Tableau OSI", KIND_OSI), ("Périphériques USB", KIND_USB),
    ("Fonds d'écran", KIND_FONDS), ("Permissions", KIND_PERMISSIONS),
    ("Assistant", KIND_ASSISTANT),
    ("Énergie", KIND_ENERGIE), ("Stockage", KIND_STOCKAGE), ("Connexions", KIND_CONNEXIONS),
    ("Personnalisation", KIND_PERSONNALISATION),
    ("Quitter", usize::MAX),
    ("Redémarrer", KIND_REDEMARRER),
    ("Éteindre", KIND_ETEINDRE),
];

/// Redemarrer la machine.
///
/// # Pourquoi ces deux entrees existent
///
/// Sans elles, la seule facon d'arreter la machine etait le bouton
/// d'alimentation -- et une coupure brutale n'a personne pour ecrire ce qui
/// reste. Les trois premieres sessions physiques se sont ainsi terminees, et
/// chaque archive extraite s'arretait aux premieres dizaines de secondes :
/// celles ou tout allait bien. Ce sont les dernieres qu'on cherche.
///
/// Une extinction par le menu vide l'enregistreur de vol et la persistance
/// avant de couper. Elle ferme la session au lieu de l'interrompre.
pub(crate) const KIND_REDEMARRER: usize = usize::MAX - 1;
/// Eteindre la machine. Voir [`KIND_REDEMARRER`].
pub(crate) const KIND_ETEINDRE: usize = usize::MAX - 2;

/// Icones du bureau : (libelle, kind). Cliquables pour lancer l'application.
pub(crate) const ICONS: [(&str, usize); 9] = [
    (TITRE_NAVIGATEUR, KIND_NAVIGATEUR),
    ("Calculatrice", 4), (TITRE_COMMANDE, 0), ("Fichiers", 1), ("Rustpad", 5), ("Réglages", KIND_SERVICES),
    ("Notes", KIND_NOTES), ("Insights", KIND_INSIGHTS), ("DOOM", KIND_DOOM),
];

/// Positions des icones de bureau (x, y). Modifiables par drag-and-drop.
pub(crate) static mut ICON_POSITIONS: [(i32, i32); 9] = [
    (16, 42), (16, 132), (16, 222), (16, 312), (16, 402), (106, 42),
    (106, 132), (106, 222), (196, 42),
];

/// Etat applicatif porte par une fenetre.
// Chaque application dispose d'un identifiant UNIQUE (Journal = 7).
pub(crate) const KIND_SERVICES: usize = 8;
pub(crate) const KIND_NOTES: usize = 9;
pub(crate) const KIND_OSI: usize = 14;
/// Gestionnaire des ports et des cles USB (ring 3, `/bin/usb-gui`).
pub(crate) const KIND_USB: usize = 15;
/// Fonds d'ecran (frame-rust, ring 3), dans une fenetre de Nautile.
pub(crate) const KIND_FONDS: usize = 16;
/// Permissions des applications (ring 3, `/bin/permissions-gui`).
pub(crate) const KIND_PERMISSIONS: usize = 17;
/// L'Assistant (ring 3, `/bin/assistant-gui`) : le modele tourne sur la machine.
pub(crate) const KIND_ASSISTANT: usize = 18;
/// BOUCHAUD_GESTION_V1 : ce que la machine consomme, ce qui prend la place, et
/// quel programme parle a qui (ring 3, `/bin/{energie,stockage,connexions}-gui`).
pub(crate) const KIND_ENERGIE: usize = 19;
pub(crate) const KIND_STOCKAGE: usize = 20;
pub(crate) const KIND_CONNEXIONS: usize = 21;
/// Personnalisation : couleurs, verre, mouvement, barre (ring 3).
pub(crate) const KIND_PERSONNALISATION: usize = 22;
pub(crate) const KIND_INSIGHTS: usize = 10;
/// DOOM est un client graphique ring 3, independant de Ladybird.
pub(crate) const KIND_DOOM: usize = 11;
/// La Calculatrice : application ring 3 (`/bin/calculatrice-gui`), ouverte par
/// `window_manager::lance_calculatrice`, jamais par `make_app`.
pub(crate) const KIND_MONITEUR: usize = 3;
/// Le Gestionnaire de taches : application ring 3 (`/bin/taches-gui`),
/// distincte du Moniteur systeme. Lancee par `ouvre_app_integree`.
pub(crate) const KIND_TACHES: usize = 13;
pub(crate) const KIND_CALCULATRICE: usize = 4;

pub(crate) enum App {
    Services,
    Terminal(alloc::boxed::Box<crate::gui::apps::terminal::Terminal>),
    /// `selected` est un noeud du RAMFS, pas un rang de la liste.
    Files { cur: usize, scroll: i32, selected: Option<usize>, history: crate::gui::apps::file_explorer::History,
        ui: crate::gui::apps::file_explorer::Ui },
    Rustpad { state: crate::gui::apps::rustpad::RustpadState },
    Insights,
    /// Fenetre d'un client ring 3 : le contenu vient de sa surface partagee.
    Navigateur { client: alloc::boxed::Box<crate::gui::client::Client> },
    /// Jeu video externe : meme protocole GUI isole que Ladybird.
    Doom { client: alloc::boxed::Box<crate::gui::client::Client> },
    /// BOUCHAUD_GUI_CLIENT_GENERIQUE_V1 : tout autre programme ring 3 qui
    /// parle le protocole GUI -- meme fenetre, meme composition, sans aucun
    /// traitement propre a un navigateur ou a un jeu.
    Application { client: alloc::boxed::Box<crate::gui::client::Client> },
}

impl App {
    pub(crate) fn client_mut(&mut self) -> Option<&mut crate::gui::client::Client> {
        match self { Self::Navigateur { client } | Self::Doom { client } | Self::Application { client } => Some(client), _ => None }
    }
    pub(crate) fn client(&self) -> Option<&crate::gui::client::Client> {
        match self { Self::Navigateur { client } | Self::Doom { client } | Self::Application { client } => Some(client), _ => None }
    }
}

pub(crate) struct Win {
    pub window: crate::gui::windowing::Window,
    pub app: App,
}

impl Win {
    pub(crate) fn new(title: String, x: i32, y: i32, w: i32, h: i32,
        flags: crate::gui::windowing::WindowFlags, app: App) -> Self {
        let id = crate::gui::windowing::WindowId::allocate();
        let rect = crate::gui::windowing::Rect::new(x, y, w.max(0) as u32, h.max(0) as u32);
        Self { window: crate::gui::windowing::Window::new(id, title, rect, flags), app }
    }
}

impl core::ops::Deref for Win {
    type Target = crate::gui::windowing::Window;
    fn deref(&self) -> &Self::Target { &self.window }
}
impl core::ops::DerefMut for Win {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.window }
}

/// Mode de manipulation de la fenetre du dessus a la souris.
#[derive(Clone, Copy)]
pub(crate) enum Drag {
    Move(i32, i32),
    Resize(crate::gui::windowing::ResizeEdge),
}

pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn hit(&self, mx: i32, my: i32) -> bool {
        mx >= self.x && mx < self.x + self.w && my >= self.y && my < self.y + self.h
    }
}

/// Tronque une chaine a `n` octets max en respectant les frontieres UTF-8.
pub(crate) fn clip(s: &str, n: usize) -> &str {
    if s.len() <= n { return s; }
    let mut end = 0;
    for (i, _) in s.char_indices() {
        if i >= n { break; }
        end = i;
    }
    &s[..end]
}

/// BOUCHAUD_ATELIER2_DOCK_V1 : applications EPINGLEES au dock, dans l'ordre.
/// (libelle de l'infobulle, `kind` lance par un clic quand aucune fenetre de
/// l'application n'est ouverte). Le `kind` est explicite, comme dans `MENU`.
pub(crate) const EPINGLES: [(&str, usize); 9] = [
    (TITRE_NAVIGATEUR, KIND_NAVIGATEUR),
    (TITRE_COMMANDE, 0),
    ("Fichiers", 1),
    ("Notes", KIND_NOTES),
    ("Calculatrice", KIND_CALCULATRICE),
    ("Moniteur", KIND_MONITEUR),
    ("Journal", KIND_JOURNAL),
    ("Fonds d'écran", KIND_FONDS),
    ("Réglages", KIND_SERVICES),
];

/// L'epingle d'une fenetre, si son application est epinglee. Une fenetre et
/// une epingle se reconnaissent par leur ICONE (`icones::pour_app` et
/// `icones::pour_kind`) : la meme traduction que le bureau et le menu.
pub(crate) fn epingle_de(w: &Win) -> Option<usize> {
    let icone = crate::gui::icones::pour_app(&w.app)?;
    EPINGLES.iter().position(|&(_, kind)| crate::gui::icones::pour_kind(kind) == Some(icone))
}

/// Les fenetres « autres » du dock (application non epinglee), dans l'ordre de
/// la pile : la `i`-ieme est la cellule `Cible::Fenetre(i)`.
pub(crate) fn fenetres_autres(wins: &[Win]) -> impl Iterator<Item = usize> + '_ {
    wins.iter().enumerate().filter(|(_, w)| epingle_de(w).is_none()).map(|(i, _)| i)
}

/// Ce que le dock contient.
pub(crate) fn contenu_dock(wins: &[Win]) -> crate::gui::atelier::dock::Contenu {
    crate::gui::atelier::dock::Contenu { epingles: EPINGLES.len(), autres: fenetres_autres(wins).count() }
}

/// Le dock pose pour le pointeur `(mx, my)`. LA definition, pour le peintre,
/// l'infobulle, le clic et les degats.
pub(crate) fn agencement_dock(wins: &[Win], mx: i32, my: i32) -> crate::gui::atelier::dock::Agencement {
    let c = contenu_dock(wins);
    crate::gui::atelier::dock::agence(width() as u32, height() as u32, rangee(c.autres).gauche, c,
        Some((mx, my)), crate::gui::atelier::effets::loupe() * crate::gui::atelier::reglages::choix().loupe as i32 / 100)
}

/// La cellule Applications AU REPOS, `autres` fenetres non epinglees ouvertes.
/// C'est la geometrie journalisee pour les bancs (`BOUCHAUD_ATELIER_DEMARRER`) :
/// un pointeur pose en son centre designe toujours Applications, agrandie ou
/// non (test d'hote `le_centre_au_repos_reste_sous_le_pointeur_agrandi`).
pub(crate) fn start_btn(autres: usize) -> Rect {
    depuis_boite(dock_au_repos(autres).cellule(0))
}

/// Sa boite au repos : le lanceur en sort et s'y replie.
pub(crate) fn cellule_applications() -> crate::gui::atelier::dock::Boite {
    dock_au_repos(AUTRES.load(core::sync::atomic::Ordering::Relaxed)).cellule(0)
}

/// Le pointeur agrandit-il les icones du dock ?
pub(crate) fn sous_loupe(mx: i32, my: i32) -> bool {
    crate::gui::atelier::dock::sous_influence(&dock_au_repos(AUTRES.load(core::sync::atomic::Ordering::Relaxed)),
        height() as u32, mx, my)
}

fn dock_au_repos(autres: usize) -> crate::gui::atelier::dock::Agencement {
    crate::gui::atelier::dock::agence(width() as u32, height() as u32, rangee(autres).gauche,
        crate::gui::atelier::dock::Contenu { epingles: EPINGLES.len(), autres }, None, 0)
}

/// Fenetres non epinglees au dernier tour du bureau : la rangee est centree,
/// sa place depend donc de leur nombre.
static AUTRES: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

fn rangee(autres: usize) -> crate::gui::atelier::ilots::Rangee {
    crate::gui::atelier::ilots::agence(width() as u32, height() as u32,
        crate::gui::widgets::largeurs_ilots(),
        crate::gui::atelier::dock::Contenu { epingles: EPINGLES.len(), autres })
}

/// La rangee d'ilots. LA definition, pour le peintre, le clic et les degats.
pub(crate) fn ilots() -> crate::gui::atelier::ilots::Rangee {
    rangee(AUTRES.load(core::sync::atomic::Ordering::Relaxed))
}

pub(crate) fn ilot(i: crate::gui::atelier::ilots::Ilot) -> Rect { depuis_boite(ilots().boite(i)) }

/// Reperes `(largeur, haut)` qui posent le centre de controle au-dessus de
/// l'ilot d'etat (voir `atelier::centre::cadre`).
pub(crate) fn ancre_centre() -> (u32, u32) {
    use crate::gui::atelier::centre as c;
    let e = ilot(crate::gui::atelier::ilots::Ilot::Etat);
    let l = (e.x + c::LARGEUR as i32 + c::MARGE_DROITE).clamp(0, width() as i32);
    let haut = height() as i32 - DOCK_H as i32 - c::hauteur() as i32 - c::ECART_BARRE - 4;
    (l as u32, haut.max(0) as u32)
}

/// Repere vertical qui pose le menu « Fenetre » au-dessus de la rangee.
pub(crate) fn haut_menu_fenetre() -> i32 {
    use crate::gui::atelier::menu_fenetre as m;
    height() as i32 - DOCK_H as i32 - m::panneau(0, 0).h - 4
}

fn depuis_boite(b: crate::gui::atelier::dock::Boite) -> Rect {
    Rect { x: b.x, y: b.y, w: b.w, h: b.h }
}

/// BOUCHAUD_ATELIER2_MENU_V1 : le menu Applications s'ouvre depuis la cellule
/// Applications du dock (au-dessus de lui) OU depuis la marque de la barre du
/// haut (sous elle). L'ancre est choisie a l'ouverture et ne change pas tant
/// qu'il est ouvert : `menu_rect` reste LA definition pour le peintre, le
/// survol, le clic et les degats.
static MENU_DEPUIS_BARRE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Choisit l'ancre du menu, avant de l'ouvrir.
pub(crate) fn ancre_menu_barre(depuis_barre: bool) {
    MENU_DEPUIS_BARRE.store(depuis_barre, core::sync::atomic::Ordering::Relaxed);
}

/// Le menu est-il (ou sera-t-il) ancre a la marque de la barre du haut ?
pub(crate) fn menu_depuis_barre() -> bool {
    MENU_DEPUIS_BARRE.load(core::sync::atomic::Ordering::Relaxed)
}

/// Le « menu » ouvert est-il Spotlight ? Il passe par la meme couche, les
/// memes degats et la meme fermeture que les deux autres formes.
static RECHERCHE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub(crate) fn recherche_ouverte() -> bool {
    RECHERCHE.load(core::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn regle_recherche(ouverte: bool) {
    RECHERCHE.store(ouverte, core::sync::atomic::Ordering::Relaxed);
}

/// Le menu « Fenetre » ouvert : abscisse de son titre (bit 0 : la fenetre
/// visee est agrandie), ou -1 s'il est ferme.
static MENU_FENETRE: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(-1);

pub(crate) fn menu_fenetre() -> Option<(i32, bool)> {
    let v = MENU_FENETRE.load(core::sync::atomic::Ordering::Relaxed);
    (v >= 0).then_some((v >> 1, v & 1 == 1))
}

pub(crate) fn regle_menu_fenetre(ouvert: Option<(i32, bool)>) {
    let v = ouvert.map_or(-1, |(x, agrandie)| (x.max(0) << 1) | agrandie as i32);
    MENU_FENETRE.store(v, core::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn menu_rect() -> Rect {
    if let Some((x, _)) = menu_fenetre() {
        let p = crate::gui::atelier::menu_fenetre::panneau(x, haut_menu_fenetre());
        return Rect { x: p.x, y: p.y, w: p.w, h: p.h };
    }
    if recherche_ouverte() {
        // La hauteur maximale : les degats couvrent aussi les resultats qui
        // disparaissent quand la requete se precise.
        let p = crate::gui::atelier::recherche::panneau(crate::gui::framebuffer::width() as i32,
            height() as i32, crate::gui::atelier::recherche::MAX_RESULTATS);
        return Rect { x: p.x, y: p.y, w: p.w, h: p.h };
    }
    // Ouvert depuis le dock, le menu est la carte des applications ; depuis la
    // marque, la liste au-dessus d'elle.
    if lanceur() {
        return depuis_boite(carte_lanceur());
    }
    let h = MENU.len() as i32 * MENU_ITEM_H + MENU_HEADER_H + 8;
    let x = ilot(crate::gui::atelier::ilots::Ilot::Pastille).x;
    Rect { x, y: (height() as i32 - DOCK_H as i32 - h - 4).max(0), w: MENU_W, h }
}

/// Le menu ouvert (ou sur le point de l'etre) est-il le lanceur ?
pub(crate) fn lanceur() -> bool {
    !recherche_ouverte() && menu_fenetre().is_none() && !MENU_DEPUIS_BARRE.load(core::sync::atomic::Ordering::Relaxed)
}

/// La carte des applications, centree sur l'ilot qui l'ouvre.
pub(crate) fn carte_lanceur() -> crate::gui::atelier::dock::Boite {
    let d = dock_au_repos(AUTRES.load(core::sync::atomic::Ordering::Relaxed)).cadre;
    crate::gui::atelier::lanceur::carte(width() as i32, height() as i32 - DOCK_H as i32, d.x + d.w / 2,
        cases_lanceur())
}

/// L'entree de `MENU` du bouton du bas de la carte sous le pointeur.
pub(crate) fn bouton_lanceur_sous(mx: i32, my: i32) -> Option<usize> {
    use crate::gui::atelier::lanceur as l;
    let nom = l::BOUTONS[l::bouton_sous(carte_lanceur(), mx, my)?];
    MENU.iter().position(|(libelle, _)| *libelle == nom)
}

/// Les applications du menu : tout ce qui precede « Quitter ».
pub(crate) fn applications() -> usize {
    MENU.iter().position(|(libelle, _)| *libelle == "Quitter").unwrap_or(MENU.len())
}

/// Cases du lanceur : les applications du systeme, puis celles que la
/// bibliotheque a installees (`gui::bibliotheque`).
pub(crate) fn cases_lanceur() -> usize {
    applications() + crate::gui::bibliotheque::liste().len()
}

/// Le menu, dans le systeme de coordonnees du compositeur.
pub(crate) fn menu_proto() -> crate::gui::protocole::Rect {
    let r = menu_rect();
    crate::gui::protocole::Rect::neuf(r.x, r.y, r.w.max(0) as u32, r.h.max(0) as u32)
}

// BOUCHAUD_GUI_HOVER_CONTRAT_V1
//
// LA definition du survol du menu, pour tout le systeme.
//
// `draw_menu` la calculait chez lui, et personne d'autre ne la connaissait. Le
// survol repeint pourtant TOUTE une ligne -- fond, bordure de selection,
// couleur et graisse du texte -- alors qu'un deplacement de souris n'invalide
// que les deux empreintes 14x22 du curseur. Passer d'une ligne a l'autre
// laissait donc l'ancienne surbrillance a l'ecran.
//
// Le peintre et l'invalidation appellent maintenant la meme fonction. Elles ne
// peuvent plus repondre differemment.

/// Ligne du menu sous le pointeur, ou `None` si le menu n'est pas survole.
pub(crate) fn ligne_menu_survolee(mx: i32, my: i32) -> Option<usize> {
    if let Some((x, _)) = menu_fenetre() {
        return crate::gui::atelier::menu_fenetre::ligne_sous(x, haut_menu_fenetre(), mx, my);
    }
    if recherche_ouverte() {
        let n = crate::gui::recherche::etat().map_or(0, |e| e.resultats.len());
        return crate::gui::atelier::recherche::ligne_sous(
            crate::gui::framebuffer::width() as i32, height() as i32, n, mx, my);
    }
    if lanceur() {
        return crate::gui::atelier::lanceur::case_sous(carte_lanceur(), cases_lanceur(), mx, my);
    }
    crate::gui::disposition::ligne_menu_survolee(menu_proto(), mx, my)
}

/// Rectangle repeint quand la ligne `index` prend ou perd le survol.
pub(crate) fn rect_ligne_menu(index: usize) -> crate::gui::protocole::Rect {
    if let Some((x, _)) = menu_fenetre() {
        let c = crate::gui::atelier::menu_fenetre::ligne(x, haut_menu_fenetre(), index);
        return crate::gui::protocole::Rect::neuf(c.x, c.y, c.w as u32, c.h as u32);
    }
    if recherche_ouverte() {
        let c = crate::gui::atelier::recherche::ligne(
            crate::gui::framebuffer::width() as i32, height() as i32, index);
        return crate::gui::protocole::Rect::neuf(c.x, c.y, c.w as u32, c.h as u32);
    }
    if lanceur() {
        let c = crate::gui::atelier::lanceur::cellule(carte_lanceur(), index);
        return crate::gui::protocole::Rect::neuf(c.x, c.y, c.w as u32, c.h as u32);
    }
    crate::gui::disposition::rect_ligne_menu(menu_proto(), index)
}

/// Rectangle de l'icone de bureau `i`. Position pilotee par ICON_POSITIONS (drag).
/// Taille d'une cellule d'icone de bureau : l'image, plus la place du libelle.
pub(crate) const ICONE_CELLULE_W: i32 = 78;
pub(crate) const ICONE_CELLULE_H: i32 = 80;

pub(crate) fn icon_rect(i: usize) -> Rect {
    let (x, y) = unsafe { ICON_POSITIONS[i] };
    Rect { x, y, w: ICONE_CELLULE_W, h: ICONE_CELLULE_H }
}

/// Zone utile d'une fenetre : l'interieur des bordures, sous la barre de titre.
///
/// C'est le repere dans lequel un client exprime ses degats et recoit ses
/// evenements. Une seule definition, ici : deux calculs concurrents de cette
/// zone donneraient un decalage entre l'endroit ou l'on peint et celui ou l'on
/// clique — un pixel, invisible a la lecture, evident a l'usage.
pub(crate) fn zone_utile(w: &Win) -> crate::gui::protocole::Rect {
    let rect = crate::gui::windowing::client_rect(w.rect(), TITLE_H as u32);
    crate::gui::protocole::Rect::neuf(rect.x, rect.y, rect.width, rect.height)
}

/// Rectangle a rafraichir pour animer la jauge de chargement d'un client.
///
/// Pendant le DEMARRAGE, la jauge vit dans la carte d'attente au centre de la
/// zone utile : il faut la zone entiere. Une fois le client actif, elle se
/// reduit a la barre de titre -- ou s'ecrit la duree -- et aux trois premieres
/// lignes du contenu. Rafraichir la fenetre entiere dix fois par seconde pour
/// animer trois lignes serait exactement l'inverse de ce que le compositeur
/// passe son temps a eviter.
///
/// BOUCHAUD_C13_JAUGE_DE_CHARGEMENT_V1
pub(crate) fn zone_jauge(w: &Win) -> crate::gui::protocole::Rect {
    let zone = zone_utile(w);
    let demarre = matches!(&w.app,
        App::Navigateur { client } if client.etat == crate::gui::client::Etat::Demarrage);
    if demarre {
        return zone;
    }
    let haut = w.rect();
    let bas = zone.y.saturating_add(crate::gui::widgets::JAUGE_H as i32);
    crate::gui::protocole::Rect::neuf(
        haut.x, haut.y, haut.width, bas.saturating_sub(haut.y).max(0) as u32,
    )
}

/// Geometrie d'une fenetre dont la zone utile doit faire `largeur` x `hauteur`.
pub(crate) fn fenetre_pour_zone(largeur: i32, hauteur: i32) -> (i32, i32) {
    let rect = crate::gui::windowing::outer_rect_for_client_size(
        crate::gui::windowing::Point { x: 0, y: 0 }, largeur.max(0) as u32,
        hauteur.max(0) as u32, TITLE_H as u32);
    (rect.width as i32, rect.height as i32)
}

/// La fenetre porte-t-elle un client ring 3 ?
pub(crate) fn est_client(w: &Win) -> bool {
    matches!(w.app, App::Navigateur { .. } | App::Doom { .. } | App::Application { .. })
}

/// Bascule maximiser / restaurer une fenetre.
///
/// BOUCHAUD_C14_SURFACE_ALLOUEE_AU_MAXIMUM_V1 : un client ring 3 etait refuse
/// ici. Sa surface avait la taille exacte de sa fenetre ; l'agrandir n'aurait
/// agrandi que le cadre, et le contenu aurait flotte dans un coin. La surface
/// est desormais allouee a `zone_maximale()` et le client apprend sa zone par
/// `Configure` : le refus n'a plus d'objet, et le bouton du milieu cesse
/// d'etre un bouton qui ne fait rien.
pub(crate) fn toggle_max(w: &mut Win) {
    if w.quitte_plein_ecran() { return; }
    if w.placement == crate::gui::windowing::WindowPlacement::Maximized {
        if let Some(rect) = w.restore_rect.take() { w.set_rect(rect); }
        w.placement = crate::gui::windowing::WindowPlacement::Normal;
    } else if w.flags.maximizable {
        if w.placement == crate::gui::windowing::WindowPlacement::Normal {
            w.restore_rect = Some(w.rect());
        }
        w.set_rect(rect_maximise());
        w.placement = crate::gui::windowing::WindowPlacement::Maximized;
    }
}

pub(crate) fn clamp_win(w: &mut Win) {
    if w.x < 0 { w.x = 0; }
    if w.y < BAR_H as i32 { w.y = BAR_H as i32; }
    if w.x + w.w > width() as i32 { w.x = width() as i32 - w.w; }
    if w.y + w.h > height() as i32 - DOCK_H as i32 { w.y = height() as i32 - DOCK_H as i32 - w.h; }
}

/// Le scenario automatise M8 demande au bureau d'ouvrir directement le
/// navigateur. La variable vient du shell/autorun et ne change donc rien au
/// demarrage interactif normal. On la limite a la toute premiere fenetre : un
/// clic ulterieur sur « Terminal » doit rester un terminal, meme pendant le test.
fn autostart_browser_requested(first_window: bool) -> bool {
    first_window
        && crate::shell::exported()
            .iter()
            .any(|entry| entry == "BO_AUTOSTART_BROWSER=1")
}

/// BOUCHAUD_ATELIER_CAPTURE_V1 : applications a ouvrir au demarrage du bureau,
/// pour les captures et les bancs (`export BO_ATELIER_OUVRE=1,4,5` dans
/// l'autorun). Inerte sans la variable. Les fenetres passent par `make_app`,
/// le chemin exact du clic sur une icone : la capture montre le vrai bureau.
pub(crate) fn fenetres_demandees_au_demarrage() -> Vec<usize> {
    let mut kinds = Vec::new();
    for entree in crate::shell::exported().iter() {
        if let Some(liste) = entree.strip_prefix("BO_ATELIER_OUVRE=") {
            for morceau in liste.split(',') {
                if let Ok(kind) = morceau.trim().parse::<usize>() {
                    // Le navigateur et les entrees d'alimentation ne s'ouvrent
                    // pas par ce chemin : seules les applications natives.
                    if kind < 64 && kind != KIND_NAVIGATEUR && kind != KIND_DOOM && kinds.len() < 8 {
                        kinds.push(kind);
                    }
                }
            }
        }
    }
    kinds
}

/// Cree une fenetre d'application a partir d'un index de menu.
pub(crate) fn make_app(kind: usize, home: usize, spawn_n: &mut i32) -> Win {
    let n = *spawn_n;
    *spawn_n += 1;
    let x = 30 + (n % 6) * 22;
    let y = 30 + (n % 6) * 18;

    // Le WM cree historiquement un terminal comme premiere fenetre. Pour M8 on
    // reutilise exactement ce point de creation afin de tester un vrai client
    // graphique, avec sa Surface partagee et son canal GUI, sans simuler de clic
    // souris en CI. En cas d'echec on retombe sur le terminal pour garder un
    // bureau diagnostic visible.
    // LE MEME CHEMIN QUE LE CLIC SUR L'ICONE, pas une fenetre a part.
    //
    // La preuve d'acceptation de la vue Services est une CAPTURE : il faut
    // donc pouvoir l'ouvrir sans simuler un clic souris en CI. On detourne la
    // premiere fenetre vers `KIND_SERVICES` -- c'est `make_app` qui la
    // construit, exactement comme le clic sur l'icone du bureau, et la fenetre
    // obtenue est la meme a l'octet pres.
    let kind = if n == 0
        && crate::shell::exported()
            .iter()
            .any(|entry| entry == "BO_AUTOSTART_SERVICES=1")
    {
        KIND_SERVICES
    } else {
        kind
    };
    if kind == 0 && autostart_browser_requested(n == 0) {
        crate::kernel::perf::browser_click();
        match crate::gui::client::Client::lance(
            crate::gui::client::CHEMIN_NAVIGATEUR,
            TITRE_NAVIGATEUR,
            home,
            (NAV_LARGEUR as usize, NAV_HAUTEUR as usize),
            zone_maximale(),
        ) {
            Ok(client) => {
                let (w, h) = fenetre_pour_zone(NAV_LARGEUR, NAV_HAUTEUR);
                crate::serial_println!("[gui] BO_AUTOSTART_BROWSER=1 -> /bo-navigateur");
                return Win::new(TITRE_NAVIGATEUR.to_string(), x, y, w, h,
                    crate::gui::windowing::WindowFlags::STANDARD,
                    App::Navigateur { client: alloc::boxed::Box::new(client) });
            }
            Err(error) => {
                crate::serial_println!("[gui] autostart navigateur impossible: {}", error);
            }
        }
    }

    match kind {
        0 => Win::new(TITRE_COMMANDE.to_string(), x, y, 900, 600,
            crate::gui::windowing::WindowFlags::STANDARD,
            App::Terminal(alloc::boxed::Box::new(crate::gui::apps::terminal::Terminal::neuf(home)))),
        // BOUCHAUD_ATELIER_FICHIERS_V1 : assez large pour la barre laterale
        // (`fichiers::LARGEUR_MIN_LATERALE`) et quatre colonnes de grille.
        1 => Win::new("Fichiers".to_string(), x, y, 780, 470,
            crate::gui::windowing::WindowFlags::STANDARD,
            // BOUCHAUD_DOSSIERS_PERSONNELS_V1 : Fichiers s'ouvre sur le dossier
            // personnel (persistant), a defaut sur l'accueil du compte.
            App::Files { cur: {
                    // Le chemin d'abord, le verrou ensuite : `dossier_personnel`
                    // interroge la zone, jamais sous le garde du RAMFS.
                    let perso = crate::fs::dossiers::dossier_personnel();
                    crate::fs::ramfs::fs().resolve(&perso, 0).unwrap_or(home)
                },
                scroll: 0, selected: None, history: crate::gui::apps::file_explorer::History::new(),
                ui: crate::gui::apps::file_explorer::Ui::new() }),
        5 => Win::new("Rustpad — Hello World".to_string(), x, y, 560, 400,
            crate::gui::windowing::WindowFlags::STANDARD,
            App::Rustpad { state: crate::gui::apps::rustpad::RustpadState::new() }),
        // L'ARBRE NE TENAIT PAS. La premiere capture montrait « Navigateur »
        // hors de l'ecran et les colonnes de droite coupees par le bord : une
        // fenetre dimensionnee pour six lignes Ladybird ne montre pas une
        // pile de soixante-sept services.
        KIND_SERVICES => Win::new("Services".to_string(), x, y, 900, 560,
            crate::gui::windowing::WindowFlags::STANDARD, App::Services),
        // KIND_INSIGHTS ; un numero inconnu montre aussi cette vue de diagnostic.
        _ => Win::new("Bouchaud Insights".to_string(), x, y, 660, 490,
            crate::gui::windowing::WindowFlags::STANDARD, App::Insights),
    }
}
