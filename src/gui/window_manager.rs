//! Boucle d'evenements du gestionnaire de fenetres : entree souris/clavier,
//! focus / z-order, deplacement / redimensionnement, composition et rendu.
//!
//! ## Le bureau est une tache
//!
//! Il l'est depuis que le navigateur doit tourner **pendant** que le bureau
//! vit. Auparavant, ouvrir le navigateur appelait `exec`, qui ne rendait la main
//! qu'a la mort du programme : le bureau etait gele, sa barre des taches et son
//! horloge disparaissaient de l'ecran avec lui. Le bureau passe donc par
//! [`task::run_noyau`] et devient un fil noyau ordonnance comme les autres, ce
//! qui permet a l'ordonnanceur d'alterner entre lui et les clients.
//!
//! Un fil noyau n'est jamais preempte — l'IRQ0 ne commute que depuis le ring 3.
//! Une composition n'est donc jamais coupee en son milieu, et c'est ce qui rend
//! une surface simple (sans double tampon) suffisante pour ce jalon : le client
//! ne peut pas ecrire pendant qu'on le lit, faute de pouvoir s'executer.
//!
//! ## Le bureau ne redessine que s'il se passe quelque chose
//!
//! La boucle dessinait autrefois a chaque tour, c'est-a-dire aussi vite que le
//! processeur le permettait — le PIT bat a 1 kHz. Tant que rien d'autre ne
//! tournait, cela ne se voyait pas. Face a un navigateur qui a besoin du meme
//! processeur, c'est une famine. On ne redessine donc que sur evenement, et au
//! plus souvent que la cadence de [`crate::gui::cadence`].

use crate::gui::apps;
use crate::gui::client::{self, Client};
use crate::gui::event::{Key, KeyEvent};
use crate::gui::atelier::fond_anime;
use crate::gui::framebuffer as fb;
use crate::gui::mouse;
use crate::gui::degats::{Degats, Origine};
use crate::gui::disposition;
use crate::gui::transition;
use crate::gui::chaine::{Veilleur, Verdict};
use crate::gui::protocole::Rect;
use crate::gui::widgets;
use crate::gui::window::{
    self as window,
    clamp_win, icon_rect, menu_rect,
    zone_utile, App, Drag, Win, BAR_H, DOCK_H, ICONS, MENU, MIN_H, MIN_W,
    NAV_HAUTEUR, NAV_LARGEUR, TITLE_H,
};
use crate::drivers::keyboard;
use crate::fs::ramfs;
use crate::gui::politique;
use crate::gui::scene::{self, Calque, Element};
use crate::gui::reveil;
use crate::kernel::sync::reveil::INTERFACE;
use crate::kernel::task;
use crate::users;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

// Diagnostic matrix only; MODE 0 is the shipped behavior.
// 1 = full damage + normal culling, 2 = sparse damage + no occlusion,
// 3 = full damage + no occlusion. Never use these as a permanent fix.
const GUI_RENDER_DIAGNOSTIC_MODE: u8 = 0;

fn diagnostic_mode_name() -> &'static str {
    match GUI_RENDER_DIAGNOSTIC_MODE { 1 => "full-damage", 2 => "no-occlusion",
        3 => "full-no-occlusion", _ => "normal" }
}


/// Periode de rafraichissement des indicateurs systeme (heure, CPU, memoire).
///
/// Ils changent tout seuls, sans evenement pour l'annoncer. Une seconde est la
/// granularite de l'horloge : rafraichir plus vite ne montrerait rien de plus.
use politique::PERIODE_HORLOGE_MS;



/// Periode du releve de charge par processus, en millisecondes.
///
/// Cinq secondes : assez rare pour ne pas noyer le journal, assez frequent pour
/// qu'une lenteur de quelques secondes laisse au moins une trace. C'est la ligne
/// qu'on lit quand on se demande « qui prend le processeur ».
use politique::PERIODE_RELEVE_MS;

/// Duree pendant laquelle un client muet est recompose a pleine cadence apres
/// une interaction, en millisecondes.
///
/// Un client qui n'annonce pas ses trames ne dit pas quand il peint : le
/// compositeur ne peut que recopier sa surface « au cas ou ». Le faire a chaque
/// tour de boucle coutait le prix fort — 1100x604 pixels recopies puis presentes
/// jusqu'a soixante fois par seconde, y compris devant une surface qui n'avait
/// pas change d'un pixel depuis cinq minutes. C'est ce qui mettait le bureau a
/// 76 % de processeur pendant que le navigateur attendait une reponse DNS.
///
/// La cadence est donc liee a ce qui peut faire changer l'image : une entree.
/// Apres une touche, un clic ou un mouvement transmis au client, on recompose a
/// pleine cadence pendant cette duree — le temps qu'une page reagisse, defile,
/// affiche un curseur. Passe ce delai sans aucune entree, plus rien ne peut
/// bouger a l'ecran sans que le client nous le dise, et on retombe a la cadence
/// de veille.

/// Periode de recomposition d'un client muet au repos, en millisecondes.
///
/// 200 ms, soit cinq trames par seconde. Ce n'est pas une cadence d'affichage :
/// c'est un filet de securite pour le cas ou un client repeindrait de lui-meme
/// sans entree — une animation, un chargement. Cinq fois par seconde suffit a
/// ce qu'une telle page reste visiblement vivante, et divise par douze le cout
/// que payait le repos.

/// Silence de l'enregistreur de vol au-dela duquel le compositeur ecrit a sa
/// place, en nanosecondes.
///
/// Deux secondes. L'enregistreur ecrit quatre fois par seconde quand tout va
/// bien : deux secondes de silence ne sont pas une pause, c'est un fil qui ne
/// tourne plus.
const SILENCE_ENREGISTREUR_NS: u64 = 2_000_000_000;

fn zone_notifications() -> Rect {
    let z = crate::gui::notifications::zone();
    Rect::neuf(z.x, z.y, z.w.max(0) as u32, z.h.max(0) as u32)
}

fn zone_question() -> Rect {
    let z = crate::gui::question::zone();
    Rect::neuf(z.x, z.y, z.w.max(0) as u32, z.h.max(0) as u32)
}

fn plein_ecran() -> Rect {
    Rect::neuf(0, 0, fb::width() as u32, fb::height() as u32)
}

// BOUCHAUD_UX_KEY_DAMAGE_V1
//
// De quoi prouver, et non supposer, qu'une frappe ne repeint plus le bureau.
// Trois compteurs, publies une fois par releve : ce n'est pas une trace par
// touche, qui changerait justement ce qu'on cherche a mesurer.
static TOUCHES_VERS_CLIENT: AtomicU64 = AtomicU64::new(0);
static TOUCHES_VERS_BUREAU: AtomicU64 = AtomicU64::new(0);

/// Compteurs d'entree du bureau : (touches remises a un client, touches
/// traitees par le bureau, degats plein ecran imposes).
pub fn stats_entree() -> (u64, u64, u64) {
    (
        TOUCHES_VERS_CLIENT.load(Ordering::Relaxed),
        TOUCHES_VERS_BUREAU.load(Ordering::Relaxed),
        crate::gui::degats::degats_plein_ecran(),
    )
}

/// Rectangle de widget (`window::Rect`) vers rectangle de degat.
///
/// Les deux existent pour des raisons differentes -- l'un decrit une zone
/// cliquable en largeur/hauteur signees, l'autre une region de degat que le
/// protocole GUI transporte. La conversion est ecrite une fois ici plutot que
/// dupliquee a chaque appel.
fn depuis_widget(r: window::Rect) -> Rect {
    Rect::neuf(r.x, r.y, r.w.max(0) as u32, r.h.max(0) as u32)
}

/// Lossless bridge from policy transitions into the established sparse damage
/// pipeline; no second compositor queue is retained.
#[allow(dead_code)]
fn ajoute_transition(degats: &mut Degats, transition: &crate::gui::windowing::Transition) {
    for crate::gui::windowing::Damage(rect) in &transition.damage {
        degats.ajoute(Origine::Fenetre,
            Rect::neuf(rect.x, rect.y, rect.width, rect.height));
    }
}

// BOUCHAUD_GUI_SCENE_CULLING_V1
//
// Les calques du bureau, du fond vers le haut. L'ordre EST celui du dessin :
// c'est le meme que celui de l'ancien `draw_desktop` suivi de `draw_menu`,
// `draw_taskbar` et `draw_cursor`, et il ne doit pas changer -- une inversion
// se verrait a l'ecran, pas dans un test.
//
// Chaque calque annonce des bornes qui MAJORENT ce qu'il dessine, et dit s'il
// est opaque. Dans le doute, non : un calque declare opaque a tort fait
// disparaitre ce qu'il y a dessous ; l'inverse ne coute qu'un peu de travail.
fn plan_de_scene(
    wins: &[Win],
    menu_open: bool,
    centre_ouvert: bool,
    souris: (usize, usize),
    calques: &mut Vec<Calque>,
) {
    calques.clear();
    calques.push(Calque::plein(Element::Fond, plein_ecran()));

    // BOUCHAUD_VISUELS_BUREAU_V1 : le bureau de BouchaudVisuels est nu -- ni titre
    // central, ni raccourcis. Les applications s'ouvrent depuis le Dock.
    if window::RACCOURCIS_BUREAU {
        let (fx, fy, fw, fh) = widgets::filigrane_rect();
        calques.push(Calque::transparent(
            Element::Filigrane,
            Rect::neuf(fx as i32, fy as i32, fw as u32, fh as u32),
        ));
        for index in 0..window::ICONS.len() {
            // Bornes elargies : l'icone porte une ombre portee et un libelle.
            calques.push(Calque::transparent(
                Element::Icone(index),
                widgets::empreinte_icone(index),
            ));
        }
    }

    // BOUCHAUD_ATELIER2_WIDGET_V1 : le widget horloge, sous les fenetres.
    let (wx, wy, ww, wh) = widgets::widget_rect();
    calques.push(Calque::transparent(Element::Widget,
        Rect::neuf(wx as i32, wy as i32, ww as u32, wh as u32)));

    for (index, w) in wins.iter().enumerate() {
        if w.min {
            continue;
        }
        // One canonical contract: painted bounds include the full eight-pixel
        // shadow; opacity is only the rounded shape's guaranteed central strip.
        let geometry = render_geometry(w);
        // Son image est encore en route (genie, zoom) : ne pas la declarer.
        if crate::gui::atelier::effets::masquee(w.id.get()) {
            continue;
        }
        // BOUCHAUD_ATELIER_EFFETS_V1 : une fenetre qui s'ouvre est
        // TRANSLUCIDE et DECALEE. Declaree opaque, elle ferait sauter le fond
        // qu'elle laisse voir ; bornee a sa position finale, la decoupe
        // ecarterait la bande ou elle se trouve encore.
        if let Some((dy, _)) = crate::gui::atelier::effets::ouverture(w.id.get()) {
            let zone = crate::gui::atelier::effets::zone_ouverture_courante(
                vers_boite(proto_from_window_rect(geometry.painted_bounds)), dy);
            calques.push(Calque::transparent(Element::Fenetre(index), depuis_boite(zone)));
            continue;
        }
        calques.push(Calque::avec_ombre(
            Element::Fenetre(index),
            proto_from_window_rect(geometry.painted_bounds),
            proto_from_window_rect(geometry.opaque),
        ));
    }
    // Les fenetres qui se ferment : au-dessus des autres, le temps de s'effacer.
    for rang in 0..crate::gui::atelier::effets::nombre_instantanes() {
        if let Some(b) = crate::gui::atelier::effets::bornes_instantane(rang) {
            calques.push(Calque::transparent(Element::Fantome(rang), depuis_boite(b)));
        }
    }

    if menu_open && !crate::gui::atelier::effets::masquee(crate::gui::atelier::effets::CLE_MENU) {
        // Meme forme que les fenetres, meme raison.
        // Du VERRE flou : jamais opaque. Declare opaque, le culling sauterait
        // l'arriere-plan que le flou doit lire.
        calques.push(Calque::transparent(Element::Menu, empreinte_menu()));
    }

    if centre_ouvert && !crate::gui::atelier::effets::masquee(crate::gui::atelier::effets::CLE_CENTRE) {
        // Du VERRE : jamais opaque, pour la meme raison que les barres.
        calques.push(Calque::transparent(Element::Centre, empreinte_centre()));
    }

    // BOUCHAUD_ATELIER_VERRE_V1 : les ilots et le dock sont du VERRE. Declares
    // opaques, ils masqueraient le fond que leur translucidite montre : le
    // culling sauterait le fond sous eux et le verre se melangerait a la trame
    // precedente.
    let en_route = crate::gui::atelier::effets::barre(COURSE_BARRE).is_some();
    if window::dock_visible() || en_route {
        let place = |r: Rect| if en_route { zone_barre() } else { r };
        calques.push(Calque::transparent(Element::BarreHaute, place(barre_haute_rect())));
        calques.push(Calque::transparent(Element::BarreTaches, place(barre_taches_rect())));
    }
    // Aucune infobulle par-dessus un panneau ouvert : elle masquait le bas du
    // menu Applications, ouvert justement depuis la cellule survolee.
    if !menu_open && !centre_ouvert {
        if let Some((_, b)) = widgets::infobulle_dock(wins, souris.0 as i32, souris.1 as i32) {
            calques.push(Calque::transparent(Element::Infobulle, depuis_boite(b)));
        }
    }
    if crate::gui::notifications::visible() {
        calques.push(Calque::transparent(Element::Notifications, zone_notifications()));
    }
    if crate::gui::question::visible() {
        calques.push(Calque::transparent(Element::Question, zone_question()));
    }
    // BOUCHAUD_ATELIER2_REGLAGES_V1 : le voile de luminosite couvre tout sauf le
    // curseur ; il n'existe que s'il attenue quelque chose.
    if crate::gui::atelier::reglages::opacite_voile() > 0 {
        calques.push(Calque::transparent(Element::Voile, plein_ecran()));
    }
    // BOUCHAUD_VIRTIO_GPU_CURSEUR_V1 : avec le curseur materiel, l'hote superpose le pointeur ;
    // le dessiner aussi ferait deux curseurs et reintroduirait la recomposition a chaque mouvement.
    if !CURSEUR_MATERIEL.load(core::sync::atomic::Ordering::Relaxed) {
        calques.push(Calque::transparent(
            Element::Curseur,
            degat_curseur(souris.0, souris.1),
        ));
    }
}

/// Le pointeur est porte par le plan curseur du GPU (virtio-gpu `cursorq`) : il se deplace
/// sans recomposition ni transfert.
static CURSEUR_MATERIEL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Un degat peut depasser de quelques pixels de chaque cote d'une
/// fenetre opaque. Peindre seulement les morceaux de papier peint visibles,
/// sans fragmenter la presentation ni les plaques de verre au-dessus.
fn fond_decoupe(calques: &[Calque], zone: Rect) {
    let coins = |r: Rect| (r.x,r.y,r.x+r.largeur as i32,r.y+r.hauteur as i32);
    let caches = calques.iter().filter_map(|c| {
        if !matches!(c.element,Element::Fenetre(_)) { return None; }
        let r = c.opaque_sur?.intersecte(&zone);
        if r.vide() { return None; }
        // Un verre partiellement visible doit lire tout son arriere-plan.
        for dessous in calques.iter().take_while(|d| d.element != c.element) {
            if matches!(dessous.element,Element::Widget) {
                let b = dessous.bornes_dessin.intersecte(&zone);
                if scene::se_touchent(&b,&r) && !scene::recouvre(&r,&b) { return None; }
            }
        }
        Some(coins(r))
    });
    let Some((zones,n)) = fond_anime::visibles(coins(zone),caches) else {
        return widgets::draw_fond();
    };
    for &(x,y,d,b) in &zones[..n] {
        fb::set_clip(x as usize,y as usize,(d-x) as usize,(b-y) as usize);
        widgets::draw_fond();
    }
    fb::set_clip(zone.x as usize,zone.y as usize,zone.largeur as usize,zone.hauteur as usize);
}

/// Ce que la rangee d'ilots parcourt pour passer sous l'ecran.
const COURSE_BARRE: i32 = crate::gui::atelier::dock::HAUTEUR_ZONE as i32;

/// Le bas de l'ecran, avec ce que le ressort depasse.
fn zone_barre() -> Rect {
    let h = COURSE_BARRE + 12;
    Rect::neuf(0, fb::height() as i32 - h, fb::width() as u32, h as u32)
}

/// Peint la rangee d'ilots a sa place, ou la ou son mouvement l'a menee.
fn peint_barre(dessine: impl FnOnce()) {
    use crate::gui::atelier::effets;
    match effets::barre(COURSE_BARRE) {
        Some(dy) => effets::compose_ouverture(vers_boite(zone_barre()), dy, 255, dessine),
        None => dessine(),
    }
}

/// Dessine un calque. Le seul endroit qui traduit un `Element` en pixels.
fn dessine_calque(
    calque: &Calque,
    wins: &[Win],
    menu_open: bool,
    centre_ouvert: bool,
    souris: (usize, usize),
    mx: i32,
    my: i32,
) {
    match calque.element {
        Element::Fond => widgets::draw_fond(),
        Element::Filigrane => widgets::draw_filigrane(),
        Element::Icone(index) => widgets::draw_icone(index),
        Element::Widget => widgets::draw_widget(),
        Element::Voile => widgets::draw_voile(),
        Element::BarreHaute => peint_barre(|| widgets::draw_barre_haute(wins, centre_ouvert,
            menu_open && window::menu_depuis_barre(), mx, my)),
        Element::Fenetre(index) => {
            if let Some(w) = wins.get(index) {
                let actif = widgets::indice_focus(wins) == Some(index);
                match crate::gui::atelier::effets::ouverture(w.id.get()) {
                    Some((dy, alpha)) => crate::gui::atelier::effets::compose_ouverture(
                        vers_boite(empreinte_fenetre(w)), dy, alpha,
                        || widgets::draw_fenetre(w, actif)),
                    None => widgets::draw_fenetre(w, actif),
                }
            }
        }
        Element::Fantome(rang) => crate::gui::atelier::effets::dessine_instantane(rang),
        Element::Menu => widgets::draw_menu(mx, my),
        Element::Centre => widgets::draw_centre(mx, my),
        Element::BarreTaches => peint_barre(|| widgets::draw_taskbar(wins, menu_open, mx, my)),
        Element::Infobulle => widgets::draw_infobulle(wins, mx, my),
        Element::Notifications => crate::gui::notifications::dessine(crate::kernel::timer::monotonic_ms()),
        Element::Question => crate::gui::question::dessine(),
        Element::Curseur => widgets::draw_cursor(souris.0, souris.1),
    }
}

// BOUCHAUD_GUI_CIBLE_DEGAT_V1
//
// La seule traduction entre ce qu'une transition VISE et ce que la mesure
// COMPTE. Une transition qui touche deux elements de nature differente -- le
// menu et le bouton Demarrer, deux fenetres et les boutons de la barre -- rend
// desormais chaque rectangle avec sa cible, au lieu de laisser l'appelant les
// etiqueter tous pareil.
//
// Sans cela, `[GUI-DAMAGE] taskbar=0` sur une session entiere, pendant que la
// barre des taches etait repeinte des dizaines de fois.
// BOUCHAUD_GUI_CHAINE_ENTREE_LFB_V1
//
// LE FAUX POSITIF QUE CE HELPER SUPPRIME
// --------------------------------------
// Les deux gestes -- compter l'entree, armer la surveillance -- doivent se
// faire dans CET ordre : le veilleur memorise la chaine TELLE QU'ELLE ETAIT
// AVANT l'entree qui l'arme.
//
// Arme apres, sa reference contient deja l'evenement. Le premier maillon ne
// peut alors plus avancer, et le veilleur annonce « aucune entree recue »
// chaque fois que la souris s'arrete cinq cents millisecondes. C'est ce qui
// s'est vu au runtime : des paires BROKEN/RECOVERED sur `input_received` a
// longueur de journal, alors que les entrees arrivaient parfaitement.
//
// Un diagnostic qui crie au loup est pire qu'aucun diagnostic : il apprend a
// ne pas le lire. Les deux gestes sont donc reunis ici, ou l'ordre se voit.

/// Compte une entree du bureau ET arme la surveillance de la chaine.
fn note_entree_bureau(veilleur: &mut Veilleur, maintenant_ms: u64) {
    // La reference D'ABORD : l'etat d'avant cette entree.
    veilleur.note_entree(maintenant_ms, reveil::chaine());
    reveil::note_entree();
}

fn origine_de(cible: transition::Cible) -> Origine {
    match cible {
        transition::Cible::Fenetre => Origine::Fenetre,
        transition::Cible::Menu => Origine::Menu,
        transition::Cible::BarreTaches => Origine::BarreTaches,
        transition::Cible::BarreHaute => Origine::BarreHaute,
        transition::Cible::Curseur => Origine::Curseur,
        transition::Cible::Icone => Origine::Icone,
    }
}

/// Rectangle de la barre des taches — celle du BAS.
///
/// Bouton Demarrer et boutons de fenetres. Rien n'y change avec le temps.
fn barre_taches_rect() -> Rect {
    disposition::barre_taches(fb::width() as u32, fb::height() as u32)
}

// BOUCHAUD_GUI_TOPBAR_DAMAGE_V1
//
// LE BUG QUE CETTE FONCTION CORRIGE
// ---------------------------------
// Le bureau a deux barres. En haut : titre, charge CPU par coeur, memoire,
// disque, et l'horloge. En bas : Demarrer et les fenetres. Ce sont deux
// rectangles opposes de l'ecran.
//
// Les seuls pixels du bureau qui changent SANS que personne ne l'annonce sont
// tous dans celle du HAUT. C'est pour eux que `PERIODE_HORLOGE_MS` existe.
//
// Le tic invalidait pourtant `barre_taches_rect()` — la barre du BAS. Le
// compositeur faisait alors exactement ce qu'on lui demandait : il recomposait
// et presentait une bande de 11 pixels tout en bas, ou strictement rien n'avait
// change, et laissait intacte celle du haut ou l'heure venait d'avancer.
//
// Le symptome est trompeur : `frames_clock_only` monte, `presents` monte,
// `presented_pixels` monte — toutes les metriques disent « je travaille » —
// et `HH:MM:SS` reste fige a l'ecran. Rien dans les compteurs ne pouvait le
// reveler, parce que le compositeur n'avait commis aucune faute : il presentait
// fidelement la zone qu'on lui avait designee.
//
// Ce n'est donc pas un renommage d'`Origine` : c'est le RECTANGLE qui etait
// faux. Il vient maintenant de `gui::disposition`, la meme definition que celle
// dont `plan_de_scene` derive les bornes d'`Element::BarreHaute`. Les deux ne
// peuvent plus designer deux bandes differentes.

/// Rectangle des ilots d'etat : horloge, reseau, processeur, memoire.
fn barre_haute_rect() -> Rect {
    disposition::ilots(fb::width() as u32, fb::height() as u32)
}

// BOUCHAUD_GUI_EMPREINTE_OMBRE_V1
//
// CE QUE LA FENETRE PEINT, par opposition a son cadre.
//
// `draw_window` peint une ombre decalee de `DEBORD_OMBRE` pixels : son
// empreinte reelle deborde donc du cadre en bas et a droite. Les
// invalidations, elles, utilisaient `cadre_fenetre` -- le cadre seul.
//
// Consequence a l'ecran : quand une fenetre bouge, se restaure ou se ferme, la
// bande d'ombre de son ANCIENNE position n'est jamais invalidee. Personne ne la
// repeint, et elle reste : un rectangle sombre abandonne sur le bureau. Le
// menu Demarrer avait exactement le meme defaut, d'ou les artefacts autour de
// lui.
//
// Lot 2 exposed both failure modes: transitions used the outer rectangle while
// the painter touched an eight-pixel outset, and scene culling advertised the
// entire rectangular outer frame as opaque although rounded corners are not
// painted. Both now derive from `WindowRenderGeometry`.
//
// Ces deux fonctions sont donc la seule facon autorisee de designer « ce que ce
// calque occupe a l'ecran ». `plan_de_scene` et toutes les invalidations
// passent par elles, de sorte qu'elles ne peuvent plus diverger.
fn empreinte_fenetre(w: &Win) -> Rect {
    proto_from_window_rect(render_geometry(w).painted_bounds)
}

fn render_geometry(w: &Win) -> crate::gui::windowing::WindowRenderGeometry {
    crate::gui::windowing::window_render_geometry(w.rect(), TITLE_H as u32,
        window::rayon(w),
        crate::gui::windowing::manager::SHADOW_EXTENT)
}

fn proto_from_window_rect(rect: crate::gui::windowing::Rect) -> Rect {
    Rect::neuf(rect.x, rect.y, rect.width, rect.height)
}

/// Ce que le centre de controle peut peindre, ombre comprise.
/// (BOUCHAUD_ATELIER_CENTRE_V1 : bornes du calque ET de chaque degat.)
fn empreinte_centre() -> Rect {
    let (l, b) = window::ancre_centre();
    depuis_boite(crate::gui::atelier::centre::empreinte(l, b))
}

/// Un ilot et son ombre.
fn empreinte_ilot(b: &window::Rect) -> Rect {
    if b.w <= 0 { return Rect::default(); }
    disposition::empreinte_verre(Rect::neuf(b.x, b.y, b.w as u32, b.h as u32))
}

/// Tous les ilots d'etat, ombre comprise.
fn zone_ilots() -> Rect {
    let c = window::ilots().cadre();
    disposition::empreinte_verre(depuis_boite(c))
}

/// Regle la luminosite ou le volume d'apres l'abscisse du pointeur.
fn regle_curseur(action: crate::gui::atelier::centre::Action, mx: i32, degats: &mut Degats) {
    use crate::gui::atelier::{centre as c, reglages};
    use crate::gui::reglage_demande::Reglage;
    let (l, b) = window::ancre_centre();
    let v = c::valeur_piste(c::boite_action(l, b, action), mx);
    let tout = if action == c::Action::VolumePiste {
        if !crate::drivers::ac97::muet() && crate::drivers::ac97::volume() == v { return; }
        let _ = crate::drivers::ac97::pret() || crate::drivers::ac97::init();
        applique_reglage(Reglage::Volume(v), AU_CENTRE)
    } else {
        let v = 20 + (v as u32 * 80 / 100) as u8;
        if reglages::luminosite() == v { return; }
        applique_reglage(Reglage::Luminosite(v), AU_CENTRE)
    };
    // Le voile de luminosite couvre l'ecran ; le volume rallume aussi sa tuile.
    if tout { degats.tout(); } else { degats.ajoute(Origine::Menu, empreinte_centre()); }
}

/// Le bouton tenu, le curseur suit le pointeur, meme hors de sa piste.
fn tire_curseur(mx: i32, my: i32, appuye: bool, ouvert: bool,
    tenu: &mut Option<Option<crate::gui::atelier::centre::Action>>, degats: &mut Degats) {
    use crate::gui::atelier::centre::{self as c, Action};
    if !appuye {
        *tenu = None;
        return;
    }
    let action = *tenu.get_or_insert_with(|| {
        let (l, b) = window::ancre_centre();
        c::action_sous(l, b, mx, my).filter(|a| ouvert && matches!(a, Action::LuminositePiste | Action::VolumePiste))
    });
    if let (true, Some(action)) = (ouvert, action) { regle_curseur(action, mx, degats); }
}

/// Une action du centre, telle que la peint `widgets::draw_centre`.
fn rect_action_centre(action: crate::gui::atelier::centre::Action) -> Rect {
    let (l, b) = window::ancre_centre();
    depuis_boite(crate::gui::atelier::centre::boite_action(l, b, action))
}

fn depuis_boite(b: crate::gui::atelier::dock::Boite) -> Rect {
    Rect::neuf(b.x, b.y, b.w.max(0) as u32, b.h.max(0) as u32)
}

fn vers_boite(r: Rect) -> crate::gui::atelier::dock::Boite {
    crate::gui::atelier::dock::Boite { x: r.x, y: r.y, w: r.largeur as i32, h: r.hauteur as i32 }
}

fn boite_widget(r: window::Rect) -> crate::gui::atelier::dock::Boite {
    vers_boite(depuis_widget(r))
}

/// Le menu ouvert (carte des applications, recherche, menu de fenetre) sort de
/// l'ilot qui le commande, ou s'y replie. A appeler tant que le menu est la.
fn anime_menu(ouvre: bool) {
    use crate::gui::atelier::{centre, dock, effets, ilots::Ilot, lanceur, recherche};
    let pastille = || boite_widget(window::ilot(Ilot::Pastille));
    let mut cadre = boite_widget(menu_rect());
    let (ilot, rayon) = if window::menu_fenetre().is_some() {
        (pastille(), 10)
    } else if window::recherche_ouverte() {
        let n = crate::gui::recherche::etat().map_or(0, |e| e.lignes());
        cadre = recherche::panneau(fb::width() as i32, fb::height() as i32, n);
        (pastille(), (recherche::BARRE / 2) as u32)
    } else if window::lanceur() {
        (window::cellule_applications(), lanceur::RAYON)
    } else {
        (pastille(), centre::RAYON)
    };
    let ilot = dock::Boite { h: ilot.h.max(8), ..ilot };
    let anime = if ouvre { effets::deploie } else { effets::replie };
    anime(effets::CLE_MENU, cadre, ilot, rayon, || widgets::draw_menu(-1, -1));
}

/// Ouvre ou ferme le centre. Ce qu'il couvrait redevient bureau (ombre
/// comprise), et le bouton de la barre change de voile.
fn bascule_centre(centre_ouvert: &mut bool, ouvert: bool, degats: &mut Degats) {
    if *centre_ouvert == ouvert {
        return;
    }
    {
        use crate::gui::atelier::{centre, effets};
        let (l, b) = window::ancre_centre();
        let ilot = boite_widget(window::ilot(crate::gui::atelier::ilots::Ilot::Etat));
        let anime = if ouvert { effets::deploie } else { effets::replie };
        anime(effets::CLE_CENTRE, centre::cadre(l, b), ilot, centre::RAYON, || widgets::draw_centre(-1, -1));
    }
    *centre_ouvert = ouvert;
    degats.ajoute(Origine::Menu, empreinte_centre());
    degats.ajoute(Origine::BarreHaute, barre_haute_rect());
}

/// Referme le menu quel qu'il soit (liste, Launchpad, Spotlight) : ce qu'il
/// couvrait redevient bureau.
fn ferme_menu(menu_open: &mut bool, degats: &mut Degats) {
    if *menu_open { anime_menu(false); }
    *menu_open = false;
    for (rect, cible) in transition::menu_bascule(window::menu_proto(), barre_taches_rect()).iter() {
        degats.ajoute(origine_de(cible), rect);
    }
    degats.ajoute(Origine::BarreHaute, barre_haute_rect());
    window::regle_recherche(false);
    window::regle_menu_fenetre(None);
}

/// Applique a la fenetre active la commande choisie dans le menu « Fenetre ».
fn applique_menu_fenetre(wins: &mut Vec<Win>, degats: &mut Degats,
    action: crate::gui::atelier::menu_fenetre::Action) {
    use crate::gui::atelier::menu_fenetre::Action;
    use crate::gui::windowing::{SnapZone, WindowCommand, WindowPlacement};
    let Some(index) = widgets::indice_focus(wins) else { return };
    if action == Action::Fermer {
        // Meme chemin que le bouton rouge : un client est prevenu.
        if let Some(client) = wins[index].app.client_mut() {
            client.demande_fermeture();
        } else {
            ferme_fenetre(wins, index, degats);
        }
        return;
    }
    let w = &mut wins[index];
    let id = w.id;
    let commande = match action {
        Action::Reduire => WindowCommand::Minimize(id),
        Action::Agrandir if w.placement == WindowPlacement::Maximized => WindowCommand::Restore(id),
        Action::Agrandir => WindowCommand::Maximize(id),
        Action::MoitieGauche => WindowCommand::Snap(id, SnapZone::Left),
        _ => WindowCommand::Snap(id, SnapZone::Right),
    };
    if route_window_command(w, commande) {
        if action == Action::Reduire {
            let m = wins.remove(index);
            wins.insert(0, m);
        } else {
            journalise_geometrie(&wins[index]);
        }
        degats.tout();
    }
}

fn ouvre_recherche(menu_open: &mut bool, degats: &mut Degats) {
    crate::gui::recherche::ouvre();
    window::regle_recherche(true);
    *menu_open = true;
    anime_menu(true);
    degats.ajoute(Origine::Menu, empreinte_menu());
    degats.ajoute(Origine::BarreHaute, barre_haute_rect());
}

/// Ouvre ce que Spotlight a trouve : une application, un dossier dans
/// Fichiers, ou un fichier dans Notes.
fn ouvre_resultat(wins: &mut Vec<Win>, home: usize, degats: &mut Degats,
    entree: crate::gui::recherche::Entree) {
    use crate::gui::recherche::Quoi;
    match entree.quoi {
        Quoi::Application(kind) => lance_par_kind(wins, home, degats, kind),
        Quoi::Installee(exec) => { lance_installee(wins, home, degats, &exec, &entree.nom); }
        Quoi::Dossier(chemin) => lance_fichiers(wins, home, degats, Some(&chemin)),
        Quoi::Fichier(chemin) => {
            ouvre_dans_notes(wins, home, degats, &chemin);
        }
    }
}

/// Ce qu'ouvre un clic sur une notification.
fn ouvre_cible(wins: &mut Vec<Win>, home: usize, degats: &mut Degats,
    cible: crate::gui::notifications::Cible) {
    use crate::gui::notifications::Cible;
    match cible {
        Cible::Aucune => {}
        Cible::Usb => ouvre_app_integree(wins, home, degats, window::KIND_USB),
        Cible::Moniteur => ouvre_app_integree(wins, home, degats, window::KIND_MONITEUR),
        Cible::Permissions => ouvre_app_integree(wins, home, degats, window::KIND_PERMISSIONS),
        Cible::Dossier(chemin) => lance_fichiers(wins, home, degats, Some(&chemin)),
        Cible::Installation(chemin) => { ouvre_native(wins, home, degats, &chemin); }
        // Fermee depuis : il n'y a plus rien a ramener.
        Cible::Fenetre(id) => if let Some(i) = wins.iter().position(|w| w.id.get() == id) {
            crate::serial_println!("BOUCHAUD_AVIS_OUVERT titre={}", wins[i].title);
            ramene(wins, degats, i);
        },
        Cible::Application { chemin, titre, zone } => {
            if chemin.ends_with(crate::gui::bibliotheque::NATIVE) { ouvre_native(wins, home, degats, &chemin); }
            else { lance_application_zone(wins, home, degats, &chemin, &titre, zone); }
        }
    }
}

/// Idem pour le menu deroulant.
fn empreinte_menu() -> Rect {
    disposition::empreinte_verre(depuis_widget(menu_rect()))
}

/// Rectangle ecran d'une fenetre, cadre et barre de titre compris.
///
/// C'est la zone PLEINE -- ce que la fenetre remplit reellement. Pour ce
/// qu'elle OCCUPE, ombre comprise, voir [`empreinte_fenetre`].
///
/// C'est aussi ce qu'attendent `transition::fenetre_bougee` et
/// `transition::focus_transfere` : elles ajoutent l'ombre elles-memes, pour
/// qu'un appelant ne puisse pas l'oublier. Leur passer une empreinte deja
/// dilatee la dilaterait deux fois -- des degats trop larges, donc du travail
/// de composition inutile a chaque deplacement.
fn cadre_fenetre(w: &Win) -> Rect {
    Rect::neuf(w.x, w.y, w.w.max(0) as u32, w.h.max(0) as u32)
}

/// Empreinte volontairement un peu large du curseur logiciel (fleche 12x19).
fn degat_curseur(x: usize, y: usize) -> Rect {
    disposition::curseur(x as i32, y as i32)
}

/// Lance le bureau (bloquant jusqu'a Quitter).
pub fn run() {
    // Le desktop est un vrai fil noyau. Le faire tourner directement depuis
    // le fil de boot laisse CURRENT=NO_TASK et rend toute WaitQueue illegale.
    // BOUCHAUD_COMPOSITORD_PRESENTATION_V1 : l'ecran est au bureau noyau ;
    // `bo_display_present` le refuse desormais (un seul compositeur ecrit).
    // BOUCHAUD_BUREAU_RING3_2A : et il ne demarre pas si l'ecran est deja au
    // compositeur ring 3 -- jamais deux compositeurs sur le meme ecran.
    if !crate::kernel::native::affichage::bureau_noyau_demarre() {
        return;
    }
    task::run_noyau(fil_bureau, "desktop");
}

/// Corps du fil noyau du bureau.
fn fil_bureau() -> ! {
    task::declare_bureau();
    crate::platform::pc::ecran_faute::point_silencieux("bureau-entree");
    #[cfg(feature = "reference-desktop")]
    crate::serial_println!("BOUCHAUD_STAGE2_DESKTOP_TASK_ENTER");

    #[cfg(feature = "installateur")]
    crate::gui::installateur::avant_le_bureau();
    crate::drivers::dcn_mode::avant_le_bureau();
    crate::gui::verrou::avant_le_bureau();
    crate::drivers::dcn_mode::delai_depuis_le_bureau();
    vit()
}

fn vit() -> ! {
    crate::gui::reprise::admis();
    boucle();
    crate::gui::reprise::rend();
    task::bureau_parti();
    crate::drivers::dcn_curseur::cache();
    task::exit_current(0)
}

/// BOUCHAUD_BUREAU_RELEVE_V1 : le meme fil, apres une panique. Le mot de passe
/// d'abord, s'il y en a un.
pub fn fil_bureau_releve() -> ! {
    crate::gui::atelier::effets::reprend();
    crate::gui::verrou::apres_une_releve();
    vit()
}

/// Codes de touche du protocole GUI.
///
/// Ce ne sont pas des codes evdev : le pilote clavier du bureau ne produit pas
/// de code brut mais une touche deja interpretee selon la disposition. Envoyer
/// un faux code Linux serait pire qu'un code a nous — le client le croirait.
mod touche {
    /// La touche porte un caractere ; le point de code est dans `unicode`.
    pub const CARACTERE: u32 = 0;
    pub const ENTREE: u32 = 1;
    pub const RETOUR: u32 = 2;
    pub const TABULATION: u32 = 3;
    pub const HAUT: u32 = 4;
    pub const BAS: u32 = 5;
    pub const GAUCHE: u32 = 6;
    pub const DROITE: u32 = 7;
    pub const ECHAP: u32 = 8;

    // Le pave de navigation, arrive avec le navigateur.
    //
    // Sans lui, une page ne se faisait defiler qu'a la molette : le decodeur
    // clavier reconnaissait quatre fleches et jetait tout le reste des
    // sequences etendues. Ces codes ne sont pas des scancodes -- le bureau
    // produit une touche deja interpretee -- et leur valeur n'a d'importance
    // que parce que trois implementations du protocole doivent s'accorder
    // dessus. `tools/verifie-protocole-gui.py` refuse un desaccord.
    pub const DEBUT: u32 = 9;
    pub const FIN: u32 = 10;
    pub const PAGE_HAUT: u32 = 11;
    pub const PAGE_BAS: u32 = 12;
    pub const SUPPRIMER: u32 = 13;
    pub const INSERER: u32 = 14;
    /// F1 a F12. Le NUMERO voyage dans le champ `unicode`, pas dans le code :
    /// douze codes de touche pour douze touches qui ne different que par un
    /// entier auraient demande douze lignes a chaque implementation, et douze
    /// occasions de se tromper.
    pub const FONCTION: u32 = 15;
    pub const MENU: u32 = 16;
    pub const SUPER: u32 = 17;
    pub const IMPRESSION: u32 = 18;
    pub const PAUSE: u32 = 19;
    pub const ARRET_DEFIL: u32 = 20;
}

/// Bits du champ `modificateurs` d'un message `Key`.
///
/// Meme raison d'etre que `touche` : c'est le bureau qui les produit, donc
/// c'est ici qu'ils sont definis, et `tools/verifie-protocole-gui.py` verifie
/// que les trois implementations du protocole s'accordent dessus. Les valeurs
/// etaient deja ecrites en clair chez l'hote Qt ; les nommer est ce qui permet
/// a la barriere de les voir.
mod modificateur {
    pub const SHIFT: u32 = 1;
    pub const CTRL: u32 = 2;
    pub const ALT: u32 = 4;
    pub const ALTGR: u32 = 8;
}

fn boucle() {
    fb::enter();
    crate::platform::pc::ecran_faute::point_silencieux("bureau-framebuffer");

    // La souris PS/2 suit SA propre decision : une machine dont le clavier USB
    // est reconnu et la souris non doit garder un pointeur, et une machine
    // dont la souris USB repond ne doit pas recevoir chaque mouvement deux
    // fois.
    let legacy_souris = crate::platform::pc::stage2::legacy_ps2_souris();

    if legacy_souris {
        mouse::init();
    }

    #[cfg(feature = "reference-desktop")]
    {
        // Le journal dit d'ou vient CHAQUE genre d'entree. « prete » sans
        // preciser laquelle ne permettait pas de distinguer un bureau qui a un
        // clavier et pas de souris d'un bureau qui a les deux.
        let legacy_clavier = crate::platform::pc::stage2::legacy_ps2_clavier();
        // AUCUN POINTEUR EST UN ETAT, ET IL DOIT SE LIRE.
        //
        // Le 12 septembre a 18:40, un controleur xHCI n'a pas rendu sa souris,
        // le repli PS/2 s'est arme sur un 8042 qui n'en avait pas non plus, et
        // la machine est morte. Le bureau survit desormais sans pointeur -- le
        // clavier suffit a l'utiliser -- mais encore faut-il que le releve le
        // DISE, au lieu d'annoncer « souris=ps2 » sur une machine qui n'en a
        // aucune.
        let souris = if !legacy_souris {
            "usb"
        } else if crate::drivers::mouse::ps2_presente() {
            "ps2"
        } else {
            "aucune"
        };
        crate::serial_println!(
            "BOUCHAUD_STAGE2_INPUT_READY clavier={} souris={}",
            if legacy_clavier { "ps2" } else { "usb" },
            souris,
        );
        crate::serial_println!("BOUCHAUD_STAGE2_WINDOW_MANAGER_READY");
    }
    crate::serial_println!("[gui] window manager demarre (fil noyau)");
    crate::serial_println!("BOUCHAUD_PRODUCT_M11_ACTIVE compositor_frame_ms={} blind_ms={} persistence_notes=1",
        politique::PERIODE_TRAME_MS, politique::REPOS_MUET_MS);
    crate::serial_println!(
        "[GUI-RENDER-CONTRACT] mode={} titlebar={} shadow={} rounded={} window_bounds=outer+shadow",
        diagnostic_mode_name(), TITLE_H,
        crate::gui::windowing::manager::SHADOW_EXTENT,
        crate::gui::windowing::WINDOW_RADIUS,
    );

    let home = ramfs::fs().resolve(&users::session().home(), 0).unwrap_or(0);
    let mut flux_brdp = false;
    let mut widgets_visuels: Option<Client> = None;
    let mut widgets_visuels_tente = false;
    let mut smooth = crate::gui::smooth::Barre::default();
    // BOUCHAUD_BUREAU_RELEVE_V1 : apres une panique, les fenetres d'avant.
    let releve = crate::gui::reprise::prends();
    let premier = releve.is_none();
    if premier { crate::kernel::portable::demarre(); }
    let (mut wins, cause_releve): (Vec<Win>, _) = releve.unwrap_or_default();
    crate::gui::reprise::confie(&mut wins, &mut widgets_visuels, &mut smooth);
    // BOUCHAUD_ATELIER_ACCUEIL_V1 : le bureau prend sa place.
    if premier && fb::width() != 0 {
        widgets_visuels_tente = true;
        widgets_visuels = crate::gui::visuels_widgets::lance(home);
        // La barre entre deja a sa place : sans ce court delai, celle du noyau
        // se verrait d'abord.
        let limite = crate::kernel::timer::monotonic_ms() + 600;
        loop {
            let t = crate::kernel::timer::monotonic_ms();
            smooth.tour(&wins, home, t);
            if !smooth.attendue() || t > limite { break; }
            crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(4).max(1));
        }
        let (b, d) = (zone_ilots(), window::agencement_dock(&wins, -1, -1).empreinte(fb::height() as u32));
        crate::gui::accueil::arrivee(
            (b.x, b.y, b.largeur as i32, b.hauteur as i32), (d.x, d.y, d.w, d.h),
            &|| if crate::gui::smooth::prete() { widgets::draw_taskbar(&wins, false, -1, -1) }
                else { widgets::draw_barre_haute(&wins, false, false, -1, -1) },
            &|| widgets::draw_taskbar(&wins, false, -1, -1),
            || match widgets_visuels.as_mut() {
                Some(client) => { crate::gui::visuels_widgets::pompe(client); crate::gui::visuels_widgets::prets() }
                None => true,
            });
    }
    #[cfg(volume_rr)]
    let mut pont_rr = None;
    let mut menu_open = false;
    let mut super_seule = false;
    let mut suivi_dock = crate::gui::degats::Suivi::default();
    let mut suivi_infobulle = crate::gui::degats::Suivi::default();
    let mut banc_rendu = crate::gui::verif_rendu::Banc::depuis_env();
    // BOUCHAUD_ATELIER_CENTRE_V1 : le centre de controle, ouvert depuis la
    // barre du haut. Exclusif avec le menu Applications.
    let mut centre_ouvert = false;
    let mut loupe_ouverte = false;
    let mut pointeur_clavier = crate::gui::pointeur_clavier::PointeurClavier::neuf();
    let mut source_clavier: Option<usize> = None;
    // Le curseur tenu depuis l'appui ; `Some(None)` : l'appui etait ailleurs.
    let mut curseur_tenu: Option<Option<crate::gui::atelier::centre::Action>> = None;
    let mut releve_centre = 0u64;
    let mut survol_centre: Option<crate::gui::atelier::centre::Action> = None;
    let mut survol_bouton_centre = false;
    // BOUCHAUD_ATELIER_DOCK_SURVOL_V1 : la cellule du dock survolee, et ce
    // qu'elle a peint (cellule + infobulle) pour l'effacer en la quittant.
    let mut survol_dock: Option<(crate::gui::atelier::dock::Cible, Rect)> = None;
    let mut dernier_pointeur_dock: (i32, i32) = (-1, -1);
    let mut signature_barre: Option<(u64, usize)> = None;
    crate::gui::atelier::reglages::charge();
    // BOUCHAUD_ANCRE_MURALE_AU_BUREAU_V1 : l'ancre de l'horloge murale n'etait
    // posee qu'au premier `clock_gettime` d'un programme. Un bureau sans
    // navigateur ne l'appelait jamais : le prefixe de CHAQUE ligne du journal
    // (BOUCHAUD_PREFIXE_SANS_CMOS_V1, qui ne pose pas l'ancre lui-meme) relisait
    // alors la RTC -- ~30 E/S CMOS par ligne, chacune une sortie de la VM sous
    // WHPX, quel que soit le fil qui ecrit. On la pose ici, une fois, depuis un
    // fil ordinaire.
    let _ = crate::kernel::abi::realtime_ns();
    // BOUCHAUD_DOSSIERS_PERSONNELS_V1 : le dossier personnel de la session et
    // ses sous-dossiers existent avant la premiere fenetre.
    let _ = crate::fs::dossiers::prepare_session();
    // BOUCHAUD_ATELIER_EFFETS_V1 : ce fil est le seul a toucher l'etat des
    // effets (voir `effets::fil_ok`).
    crate::gui::atelier::effets::adopte_fil();
    if premier { crate::gui::equipe::demarre(); }
    let mut prev_left = false;
    // BOUCHAUD_CLIC_PERDU_V1 : fronts montants deja vus (`mouse::appuis_gauche`).
    let mut appuis_vus = mouse::appuis_gauche();
    let mut appuis_droit_vus = mouse::appuis_droit();
    // BOUCHAUD_VEILLE_V1 : le clic qui a reveille l'ecran est encore tenu.
    let mut reveil_tenu = false;
    // Bouton DROIT : menu contextuel des applications natives (Fichiers).
    let mut drag: Option<Drag> = None;
    // Position du pointeur a l'appui qui a ouvert le glissement en cours.
    let mut depart_glissement = (0i32, 0i32);
    // (icon_idx, offset_x_from_icon, offset_y_from_icon, start_mx, start_my)
    let mut icon_drag: Option<(usize, i32, i32, i32, i32)> = None;
    let mut last_icon_tap: Option<(usize, u64)> = None;
    let mut title_clicks = crate::gui::windowing::DoubleClickDetector::default();
    let mut hover_button: Option<Rect> = None;


    let mut quit = false;
    // BOUCHAUD_ATELIER_CADENCE_PHASE_V1 : grille de creneaux en nanosecondes.
    let (mut cadence, mut source_cadence) = {
        let reglee = crate::shell::exported().iter()
            .find_map(|e| crate::gui::cadence::hz_depuis_texte(e));
        // Un bureau qui se releve garde la frequence deja mesuree : son fond anime
        // ne laisse plus le repos qu'une nouvelle mesure attend.
        let bornes = crate::gui::cadence::HZ_MIN as u64 * 1000..=crate::gui::cadence::HZ_MAX as u64 * 1000;
        let mesuree = crate::drivers::dcn_cadence::frequence_mhz_mesuree().filter(|m| bornes.contains(m));
        let (mhz, source) = match (reglee, mesuree) {
            (Some(hz), _) => (hz as u64 * 1000, "BO_ATELIER_HZ"),
            (None, Some(mhz)) => (mhz, "dcn-otg"),
            _ => (politique::FREQUENCE_TRAME_MHZ, "defaut"),
        };
        (crate::gui::cadence::Cadence::neuve(crate::gui::cadence::periode_ns_mhz(mhz)), source)
    };
    crate::serial_println!(
        "BOUCHAUD_ATELIER_CADENCE_PHASE_V1 periode_ns={} source={} ecran_hz=inconnu",
        cadence.periode_ns(), source_cadence,
    );
    crate::gui::frame_clock::note_cadence(cadence.periode_ns(), cadence.bilan());
    // BOUCHAUD_DCN_CADENCE_V1 : sans reglage explicite, premier repere de la
    // frequence reelle de l'ecran (AMD DCN 2.1, lecture seule ; rien ailleurs).
    if source_cadence == "defaut" {
        crate::drivers::dcn_cadence::amorce();
    }
    // Du travail attendait le creneau : un retard sera un vrai retard.
    let mut trame_differee = false;
    // Tout est sale au premier tour : il n'y a encore rien a l'ecran.
    let mut sale = true;
    let mut degats = Degats::neuf(plein_ecran());
    // Reutilise d'une trame a l'autre : construire le plan ne doit pas allouer.
    let mut calques: Vec<Calque> = Vec::new();
    degats.tout(); // premier tour : rien n'est encore a l'ecran

    // BOUCHAUD_ATELIER_TERMINAL_BOOT_V15: session normale sans Terminal impose.
    // Les bancs M8 explicitement armes gardent leur point de lancement initial.
    let lancement_explicite = crate::shell::exported().iter().any(|entree| {
        entree == "BO_AUTOSTART_BROWSER=1"
    });
    crate::serial_println!(
        "BOUCHAUD_ATELIER_TERMINAL_BOOT_V15 terminal_auto=0 lancement_explicite={}",
        lancement_explicite as u8
    );
    // BOUCHAUD_ATELIER_TERMINAL_BOOT_V16 (10/11) : AUCUN Terminal au
    // demarrage, meme dans un lancement explicite. L'ancien code retombait sur
    // un Terminal quand le navigateur demande ne pouvait pas partir (disque
    // sans Ladybird, lancement DOOM...) : c'est le Terminal « deja ouvert »
    // vu au demarrage. Le Terminal ne s'ouvre plus qu'a la demande.
    #[cfg(not(feature = "reference-desktop"))]
    if premier && lancement_explicite {
        match window::navigateur_demande(home) {
            Some(fenetre) => ouvre_fenetre(&mut wins, fenetre, &mut degats),
            None => crate::serial_println!("BOUCHAUD_ATELIER_TERMINAL_BOOT_V16 repli_terminal_refuse=1"),
        }
    }
    for kind in window::fenetres_demandees_au_demarrage().into_iter().filter(|_| premier) {
        if kind == window::KIND_CALCULATRICE {
            lance_calculatrice(&mut wins, home, &mut degats);
            continue;
        }
        ouvre_app_integree(&mut wins, home, &mut degats, kind);
    }
    // Avant tout lancement : une application peut demander des sa premiere ligne.
    crate::kernel::security::autorisations::bureau_ouvert(true);
    // BOUCHAUD_DOOM_AUTOSTART_BANC_V1 : les bancs QEMU n'ont pas de souris
    // pour double-cliquer ; `BO_AUTOSTART_DOOM=1` ouvre DOOM comme le ferait
    // l'icone (meme chemin `lance_doom`). Une session normale ne l'exporte pas.
    #[cfg(not(feature = "reference-desktop"))]
    if premier && crate::shell::exported().iter().any(|e| e == "BO_AUTOSTART_DOOM=1") {
        lance_doom(&mut wins, home, &mut degats);
    }
    #[cfg(not(feature = "reference-desktop"))]
    for entree in crate::shell::exported().iter().filter(|_| premier) {
        if let Some(chemin) = entree.strip_prefix("BO_AUTOSTART_APP=") {
            let chemin = alloc::string::String::from(chemin);
            lance_application(&mut wins, home, &mut degats, &chemin);
        }
    }
    #[cfg(all(feature = "reference-desktop", feature = "banc-gpu-perte-scanout"))]
    lance_application(&mut wins, home, &mut degats, "/mire-gpu");
    // Le portail du navigateur : voir BOUCHAUD_NAVIGATEUR_ATTEND_SON_RESOLVEUR_V2
    // plus bas. `services_initialises` dit que la session supervisee PEUT
    // demarrer : la premiere trame est posee et le reseau a eu sa chance. Le
    // bureau legacy ne demarre aucune session supervisee et n'a rien a
    // arbitrer ; son portail est ouvert d'emblee.
    let debut_services = crate::kernel::timer::monotonic_ms();
    let mut services_initialises = !cfg!(feature = "reference-desktop");
    let mut derniere_decision_navigateur =
        crate::gui::demarrage_navigateur::Decision::LaisserLeBureauSePoser;
    let mut portail = crate::gui::demarrage_navigateur::Portail::neuf();
    let mut derniere_trame = 0u64;
    let mut derniere_horloge = 0u64;
    // BOUCHAUD_ATELIER2_REPOS_V1 : periode courante de l'horloge et derniere
    // signature affichee (minute, etat du lien).
    let mut periode_horloge = PERIODE_HORLOGE_MS;
    let mut signature_horloge: (u8, u8, u8, u32) = (255, 255, 255, 0);
    let mut derniere_souris = (usize::MAX, usize::MAX);
    let mut derniers_boutons = 0u32;
    // BOUCHAUD_GUI_HOVER_CONTRAT_V1 : la ligne du menu actuellement en
    // surbrillance. C'est de l'etat du BUREAU, pas du peintre : sans elle,
    // personne ne sait quelle ligne doit cesser de l'etre. Voir plus bas.
    let mut survol_menu: Option<usize> = None;
    let mut dernier_releve = 0u64;
    // Derniere entree transmise a un client, et derniere recomposition
    // « aveugle » : ensemble, ils donnent sa cadence a un client muet.
    let mut derniere_entree = 0u64;
    // Derniere activite de l'utilisateur (clavier ou souris), pour le verrou automatique.
    let mut derniere_activite = crate::kernel::timer::monotonic_ms();
    let mut souris_vue = (0usize, 0usize, false);
    let mut dernier_aveugle = 0u64;
    let mut derniere_jauge = 0u64;
    // BOUCHAUD_GUI_CHAINE_ENTREE_LFB_V1 : voir `gui::chaine`.
    let mut veilleur = Veilleur::neuf();
    // Tours du bureau. Il sert au montage DIFFERE du disque interne : la
    // persistance ne doit pas etre tentee avant que l'utilisateur ait vu son
    // bureau -- voir `installation::differe_le_montage`.
    let mut tours: u64 = 0;

    // BOUCHAUD_GPU_COMPOSITION_V2 : une fenetre composee par le GPU a peint
    // sans que le bureau ait rien a repeindre -- la trame est due quand meme.
    let mut trame_gpu_due = false;
    // BOUCHAUD_GPU_REPLI_SURVIT_A_LA_TRAME_V1 : le GPU a refuse la trame ; la
    // repeinture CPU complete qu'il impose doit survivre a `degats.efface()`.
    let mut repli_cpu_du = false;
    // Degats des clients deja routes (processeur), plusieurs rectangles.
    let mut degats_routes: Vec<Rect> = Vec::new();
    // Sur le TAS : la pile du bureau est comptee (verifie-pile-noyau-profondeur).
    let mut plan_gpu_precedent = alloc::boxed::Box::new(crate::gui::composition::Plan::vide());

    // BOUCHAUD_FOND_VIVANT_V1
    let fond_voulu = crate::gui::atelier::fond::anime_voulu();
    let mut fond_cout_ns = 0u64;
    let mut fond_zones = [Rect::default(); fond_anime::ZONES_MAX + 2];
    // Ce que le GPU peint lui-meme du fond (BOUCHAUD_FOND_GPU_V1).
    let mut fond_gpu = ([crate::drivers::composition_gpu::R::default(); crate::drivers::amd::bureau::ZONES_MAX], 0usize);
    let mut fond_n = 0usize;
    let mut appui_notification = false;
    // BOUCHAUD_RESSENTI_V1
    let mut ressenti = alloc::boxed::Box::new(crate::gui::ressenti::Ressenti::neuf());
    let mut mouvement_ns: Option<u64> = None;
    let mut mouvements_vus = crate::drivers::mouse::mouvements();

    crate::gui::power_screen::bureau_peint(true);
    if !premier {
        crate::kernel::incidents::bureau(&cause_releve, crate::kernel::timer::monotonic_ms(), !wins.is_empty());
        crate::serial_println!("BOUCHAUD_BUREAU_RELEVE_FAITE fenetres={}", wins.len());
    }
    while !quit {
        crate::kernel::releve::essai("bureau");
        tours = tours.saturating_add(1);
        if crate::gui::power_screen::ecran_demande() {
            crate::gui::composition::materialise(&wins);
            crate::gui::power_screen::cede();
        }
        // BOUCHAUD_PAQUETS_V1 : la Bibliotheque demande de lancer une application installee.
        if let Some((id, nom, exec)) = crate::gui::bibliotheque::prend_demande() {
            crate::serial_println!("BOUCHAUD_PKG_LANCE id={} exec={}", id, exec);
            lance_installee(&mut wins, home, &mut degats, &exec, &nom);
        }
        if let Some(nom) = crate::gui::recherche::prends_fermeture() {
            // Le titre de Nautile est celui de sa page : son programme le designe.
            let trouve = wins.iter().rposition(|w| w.title == nom
                || w.app.client().is_some_and(|c| c.image == nom || (nom == window::TITRE_NAVIGATEUR && c.image == crate::gui::client::CHEMIN_NAVIGATEUR)));
            if let Some(i) = trouve {
                ferme_fenetre(&mut wins, i, &mut degats);
                sale = true;
            }
        }
        if let Some(entree) = crate::gui::recherche::prends_demande() {
            ouvre_resultat(&mut wins, home, &mut degats, entree);
            sale = true;
        }
        // BOUCHAUD_USB_INVENTAIRE_V1 : ce qui vient d'etre branche ou retire.
        for c in crate::drivers::xhci_active::prends_changements() {
            crate::gui::notifications::annonce_usb(&c);
        }
        if let Some(dossier) = crate::fs::cle_usb::prends_ouverture() {
            ouvre_cible(&mut wins, home, &mut degats, crate::gui::notifications::Cible::Dossier(dossier));
            sale = true;
        }
        // Le bureau est peint depuis deux tours : la persistance peut etre
        // tentee. Dans SON PROPRE FIL -- ce qui suit ne doit rien attendre du
        // disque, et une faute dans le chemin de stockage ne doit pas emporter
        // le compositeur avec elle.
        if tours == 3 {
            crate::platform::pc::installation::lance_le_montage_differe();
        }
        // BOUCHAUD_GUI_EVENT_DRIVEN_V1
        //
        // Le billet est pris AVANT toute lecture d'etat, et c'est tout
        // l'interet : un evenement qui arrive pendant le traitement rend ce
        // billet perime, et le sommeil de fin de tour sera refuse. Le prendre
        // apres avoir constate « rien a faire » rouvrirait exactement la
        // fenetre de reveil perdu que ce protocole existe pour fermer.
        let billet = INTERFACE.billet();
        reveil::note_tour();
        task::note_wm_heartbeat();
        // BOUCHAUD_XHCI_HID_POLL_V3: polling bootstrap, remplace plus tard par MSI-X.
        //
        // L'ENTREE N'EST PLUS LUE A LA CADENCE DU RENDU.
        //
        // Cet appel etait le SEUL : une trame longue n'arrivait donc pas a
        // ralentir le pointeur, elle l'arretait. Sur la machine de reference,
        // les cinq premieres secondes du bureau tournaient a une trame par
        // seconde -- et la souris etait lue une fois par seconde avec elles.
        //
        // Le fil d'entree scrute maintenant toutes les millisecondes, elu par
        // le tick et non par la fin d'une trame. Cet appel ne subsiste que
        // pour le cas ou le fil n'a pas pu etre cree : `poll()` est borne, ne
        // bloque pas, et se protege deja de la reentrance -- le remettre ici
        // ne fige rien, contrairement a un montage de disque.
        if !crate::drivers::xhci_active::fil_hid_actif() {
            crate::drivers::xhci_active::poll();
        }
        // LE FILET DE L'ENREGISTREUR DE VOL.
        //
        // Les trois archives physiques s'arretent a l'instant ou le navigateur
        // demarre, sans une seule erreur d'ecriture : l'enregistreur n'avait
        // pas echoue, il n'etait plus elu. Sa priorite a ete relevee ; ce
        // filet couvre le cas ou ce ne serait pas la seule cause.
        //
        // Le compositeur, lui, tourne toujours -- c'est la boucle qui dessine.
        // `filet_de_securite` ne fait rien tant que l'enregistreur produit, et
        // depuis V3 `poll()` ne touche que la memoire -- deux increments
        // atomiques, une copie, une publication. Il ne peut donc pas allonger
        // une trame, meme quand le support est perdu : c'etait la seule
        // reserve qui pesait sur cet appel.
        crate::kernel::blackbox::filet_de_securite(SILENCE_ENREGISTREUR_NS);
        if crate::net::diag_distant::observation::demandee() {
            crate::gui::composition::materialise(&wins);
            crate::net::diag_distant::observation::pompe();
        }
        crate::gui::composition::sert_la_vue(&wins, crate::kernel::timer::monotonic_ns());
        if crate::drivers::son_test::pompe() {
            degats.tout();
        }
        let maintenant_ns = crate::kernel::timer::monotonic_ns();
        let maintenant = maintenant_ns / 1_000_000;

        // ---- Verrou automatique (inactivite) ----
        {
            let (sx, sy) = mouse::pos();
            let vue = (sx, sy, mouse::left_down());
            if vue != souris_vue {
                souris_vue = vue;
                derniere_activite = maintenant;
            }
            let delai = crate::users::identifiants::inactivite_s() as u64 * 1000;
            if crate::gui::verrou::rattrape() || crate::users::verrou::doit_verrouiller(maintenant.wrapping_sub(derniere_activite), delai)
                && {
                    crate::gui::veille::retient(clients_ouverts(&wins));
                    crate::gui::verrou::verrouille(crate::gui::verrou::Raison::Inactivite)
                }
            {
                degats.tout();
                sale = true;
                derniere_activite = crate::kernel::timer::monotonic_ms();
                continue;
            }
        }

        // ---- Veille : demandee, ou au bout du delai choisi ----
        {
            let occupe = !crate::drivers::ac97::vide()
                || wins.iter().any(|w| !w.window.min && w.window.plein_ecran());
            let seul = crate::gui::atelier::reglages::choix().doit_dormir(maintenant.wrapping_sub(derniere_activite), occupe);
            if crate::gui::veille::demandee() || seul {
                crate::gui::veille::dort(clients_ouverts(&wins));
                // Le clic qui reveille n'est pour personne, jusqu'a son relachement.
                appuis_vus = mouse::appuis_gauche();
                reveil_tenu = mouse::left_down();
                prev_left = false;
                derniere_activite = crate::kernel::timer::monotonic_ms();
                degats.tout();
                sale = true;
                continue;
            }
        }

        // ---- Clavier (non bloquant) ----
        //
        // BOUCHAUD_UX_KEY_DAMAGE_V1
        //
        // Une touche ne salit l'ecran que si le BUREAU change. Ce qui part chez
        // un client n'en fait pas partie : le client annoncera son propre degat
        // quand il aura repeint, et `pompe_clients` le reprend. Le bureau, lui,
        // n'a rien a redessiner.
        //
        // Chaque frappe imposait ici `sale = true` et un degat PLEIN ECRAN,
        // avant meme de savoir ou allait la touche. Le compositeur repeignait
        // donc fond, barre des taches, cadres et curseur, puis reprojetait tout
        // l'ecran -- a chaque lettre. C'est exactement ce qui se voyait comme
        // « la page se recharge » : ni navigation, ni requete HTTP, ni capture
        // LibWeb supplementaire, seulement le bureau redessine par-dessus.
        while let Some(evenement) = keyboard::try_key_event() {
            profil_trames::note_touche();
            note_activite();
            // BOUCHAUD_CHOIX_V1 : un fichier se choisit aussi au clavier.
            if let Some(repeindre) = crate::gui::question::touche(&evenement, maintenant) {
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                if repeindre {
                    degats.ajoute(Origine::BarreHaute, zone_question());
                    sale = true;
                }
                continue;
            }
            let k = evenement.logique;
            // La touche au logo, tapee seule, ouvre ou ferme Spotlight, comme
            // Ctrl+Espace. Au relachement : tenue avec une autre touche, elle
            // ne doit rien ouvrir. Elle appartient au bureau.
            if k == Key::Super {
                if evenement.appui {
                    super_seule = !evenement.repeat || super_seule;
                } else if core::mem::take(&mut super_seule) {
                    bascule_centre(&mut centre_ouvert, false, &mut degats);
                    let ouvrir = !(menu_open && window::recherche_ouverte());
                    if menu_open {
                        ferme_menu(&mut menu_open, &mut degats);
                    }
                    if ouvrir {
                        ouvre_recherche(&mut menu_open, &mut degats);
                    }
                    sale = true;
                }
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            super_seule &= !evenement.appui;
            // BOUCHAUD_POINTEUR_CLAVIER_V1 : le clavier conduit le pointeur. La source
            // se reserve au premier geste : les autres souris gardent les leurs.
            {
                use crate::gui::pointeur_clavier::Touche;
                let (m, touche) = (evenement.modificateurs, match k {
                    Key::Up => Touche::Haut, Key::Down => Touche::Bas, Key::Left => Touche::Gauche, Key::Right => Touche::Droite,
                    Key::Enter => Touche::Clic, Key::PageUp => Touche::DefileHaut, Key::PageDown => Touche::DefileBas, _ => Touche::Autre,
                });
                if let Some(r) = pointeur_clavier.touche(touche, evenement.appui, m.ctrl && m.alt, m.shift, maintenant) {
                    let source = *source_clavier.get_or_insert_with(crate::drivers::mouse::reserve_source_souris);
                    crate::drivers::mouse::inject_usb_report(source, r.boutons, r.dx, r.dy, r.molette);
                    TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                    derniere_activite = maintenant;
                    continue;
                }
            }
            // Echap ferme le menu, puis la fenetre du dessus, puis le bureau —
            // sauf quand un client a le focus. Un navigateur a besoin d'Echap
            // (arreter un chargement, fermer une boite de dialogue) et le lui
            // confisquer pour fermer sa fenetre serait le pire des deux mondes :
            // la touche ne ferait pas ce que la page attend, et detruirait le
            // travail en cours. La croix de la barre de titre reste la.
            let actif = fenetre_active(&wins);
            let client_actif = actif
                .map_or(false, |index| window::est_client(&wins[index]));
            // Un client recoit les deux transitions ; le bureau, lui, n'agit
            // que sur l'appui. Fermer une fenetre sur le relachement d'Echap la
            // fermerait une seconde fois, et une application du noyau
            // insererait chaque caractere en double.
            if !evenement.appui && client_actif && !menu_open && !centre_ouvert {
                if let Some(index) = actif {
                    if let Some(client) = wins[index].app.client_mut() {
                        envoie_touche(client, evenement);
                        TOUCHES_VERS_CLIENT.fetch_add(1, Ordering::Relaxed);
                        derniere_entree = maintenant;
                        // BOUCHAUD_GUI_FRAPPE_EST_UNE_ENTREE_V1
                        //
                        // La souris notait l'entree au veilleur, le clavier
                        // non. Une session de SAISIE -- taper une adresse dans
                        // le navigateur, precisement le cas qu'on cherche a
                        // mesurer -- etait donc comptee comme un bureau au
                        // repos, et la telemetrie mentait sur le seul moment
                        // qui nous interesse.
                        note_entree_bureau(&mut veilleur, maintenant);
                    }
                }
                continue;
            }
            if !evenement.appui {
                continue;
            }
            // BOUCHAUD_VISUELS_RECHERCHE_V1 : Ctrl+Espace ouvre ou ferme
            // Spotlight ; ouvert, il prend le clavier.
            if evenement.modificateurs.ctrl && matches!(k, Key::Char(b' ')) {
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                bascule_centre(&mut centre_ouvert, false, &mut degats);
                let ouvrir = !(menu_open && window::recherche_ouverte());
                if menu_open {
                    ferme_menu(&mut menu_open, &mut degats);
                }
                if ouvrir {
                    ouvre_recherche(&mut menu_open, &mut degats);
                }
                sale = true;
                continue;
            }
            derniere_activite = maintenant;
            // Ctrl+Alt+L : verrouille la session (sans effet si aucun facteur n'est pose).
            if evenement.modificateurs.ctrl && evenement.modificateurs.alt
                && matches!(k, Key::Char(b'l') | Key::Char(b'L'))
            {
                crate::gui::veille::retient(clients_ouverts(&wins));
                if crate::gui::verrou::verrouille(crate::gui::verrou::Raison::Verrouillage) {
                    degats.tout();
                    derniere_activite = crate::kernel::timer::monotonic_ms();
                }
                sale = true;
                continue;
            }
            // BOUCHAUD_LOUPE_V1 : Ctrl+Alt+Plus et Moins agrandissent tout l'ecran,
            // Ctrl+Alt+0 le rend. Les touches voisines du clavier francais comptent.
            if evenement.modificateurs.ctrl && evenement.modificateurs.alt {
                let zoom = crate::gui::atelier::reglages::choix().zoom;
                let neuf = match k {
                    Key::Char(b'+' | b'=') => Some(zoom.saturating_add(1).min(5)),
                    Key::Char(b'-' | b'6') => Some(zoom.saturating_sub(1)),
                    Key::Char(b'0') => Some(0),
                    // La touche 0 d'un clavier francais, sans Maj.
                    _ if evenement.unicode == 'à' as u32 => Some(0),
                    _ => None,
                };
                if let Some(neuf) = neuf {
                    TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                    if neuf != zoom && crate::gui::atelier::reglages::personnalise(&alloc::format!("zoom={neuf}")) {
                        degats.tout();
                        sale = true;
                    }
                    continue;
                }
            }
            // BOUCHAUD_ALT_TAB_V1 : Alt+Tab passe a la fenetre visible juste sous
            // celle du dessus ; repete, il alterne entre les deux dernieres
            // (ordre d'usage). Les fenetres reduites sont sautees : le Dock
            // sert a les rappeler.
            if evenement.modificateurs.alt && k == Key::Tab && !menu_open && !centre_ouvert {
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                if let Some(i) = (0..wins.len().saturating_sub(1)).rev().find(|&i| !wins[i].min) {
                    let cadre_perdu = widgets::indice_focus(&wins).map(|p| cadre_fenetre(&wins[p]));
                    let index = remonte_fenetre(&mut wins, i);
                    for (rect, cible) in transition::focus_transfere(
                        cadre_perdu, cadre_fenetre(&wins[index]), barre_taches_rect()).iter() {
                        degats.ajoute(origine_de(cible), rect);
                    }
                    sale = true;
                }
                continue;
            }
            // Le lanceur montre un champ de recherche : y taper suffit, sans
            // cliquer dessus d'abord. La touche est servie juste apres.
            if menu_open && window::lanceur() && !window::recherche_ouverte() && matches!(k, Key::Char(c) if c > b' ')
                && !evenement.modificateurs.ctrl && !evenement.modificateurs.alt
            {
                ferme_menu(&mut menu_open, &mut degats);
                ouvre_recherche(&mut menu_open, &mut degats);
            }
            if menu_open && window::recherche_ouverte() && k != Key::Other {
                crate::gui::atelier::effets::acheve(crate::gui::atelier::effets::CLE_MENU);
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                let mut ouvrir = None;
                if let Some(etat) = crate::gui::recherche::etat() {
                    match k {
                        Key::Up => etat.monte(),
                        Key::Down => etat.descend(),
                        Key::Enter => ouvrir = etat.resultats.get(etat.choix).cloned(),
                        _ => {
                            if let Some(g) = apps::geste(&evenement) {
                                etat.saisit(g, evenement.modificateurs.ctrl);
                            }
                        }
                    }
                }
                degats.ajoute(Origine::Menu, empreinte_menu());
                if let Some(entree) = ouvrir {
                    ferme_menu(&mut menu_open, &mut degats);
                    ouvre_resultat(&mut wins, home, &mut degats, entree);
                }
                sale = true;
                continue;
            }
            if k == Key::Other && centre_ouvert {
                // Echap ferme d'abord le centre de controle, et rien d'autre.
                bascule_centre(&mut centre_ouvert, false, &mut degats);
                sale = true;
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if k == Key::Other && (menu_open || !client_actif) {
                sale = true;
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
                if menu_open {
                    ferme_menu(&mut menu_open, &mut degats);
                } else {
                    use crate::gui::atelier::session::{action_echap, EchapSansMenu};
                    // Un client recoit Echap lui-meme : le bureau n'en fait rien.
                    let prise = client_actif;
                    match action_echap(prise, !wins.is_empty()) {
                        EchapSansMenu::PrisParApplication => {}
                        EchapSansMenu::FermerFenetre => {
                            if !ferme_fenetre_du_dessus(&mut wins, &mut degats) {
                                crate::serial_println!("BOUCHAUD_ATELIER_ECHAP_IGNOREE raison=aucune_fenetre_fermable");
                            }
                        }
                        EchapSansMenu::Ignorer => {
                            // Aucun arrêt implicite du bureau sur Echap.
                            crate::serial_println!("BOUCHAUD_ATELIER_ECHAP_IGNOREE raison=bureau_vide");
                        }
                    }
                }                continue;
            }
            if let Some(index) = actif {
                if let Some(client) = wins[index].app.client_mut() {
                    envoie_touche(client, evenement);
                    TOUCHES_VERS_CLIENT.fetch_add(1, Ordering::Relaxed);
                    derniere_entree = maintenant;
                    note_entree_bureau(&mut veilleur, maintenant);
                    continue;
                }
                // Les vues de diagnostic du noyau ne lisent pas le clavier.
                TOUCHES_VERS_BUREAU.fetch_add(1, Ordering::Relaxed);
            }
        }

        // ---- Souris ----
        mouvement_ns = mouvement_ns.or(crate::drivers::mouse::prend_mouvement());
        let (mut mxu, mut myu) = mouse::pos();
        let mut wheel = mouse::take_wheel();
        // Lu une seule fois : un bouton relache entre deux lectures serait un
        // clic pour le bureau, et rien pour l'application.
        let mut boutons_lus = mouse::buttons() as u32;
        if reveil_tenu {
            reveil_tenu = boutons_lus & 1 != 0;
            boutons_lus &= !1;
            appuis_vus = mouse::appuis_gauche();
        }
        let mut left = boutons_lus & 1 != 0;
        // BOUCHAUD_CLIC_PERDU_V1 : un clic entier tombe entre deux tours (trame
        // longue) ; il est rejoue ici pour un tour, relache au tour suivant.
        let appuis = mouse::appuis_gauche();
        let appui_rejoue = politique::appui_a_rejouer(appuis, appuis_vus, left, prev_left);
        if appui_rejoue || (left && !prev_left) {
            appuis_vus = appuis;
        }
        left |= appui_rejoue;
        let droit = boutons_lus & 2 != 0;
        let droit_avant = derniers_boutons & 2 != 0;
        let appuis_droit = mouse::appuis_droit();
        let droit_rejoue = politique::appui_a_rejouer(appuis_droit, appuis_droit_vus, droit, droit_avant);
        if droit_rejoue || (droit && !droit_avant) {
            appuis_droit_vus = appuis_droit;
        }
        // BOUCHAUD_RENDU_VERIF_V1 : le banc de composition conduit le pointeur.
        if let Some((x, y, appui)) = banc_rendu.as_mut().and_then(|b| b.etape(&wins)) {
            (mxu, myu, left) = (x, y, appui);
        }
        let mx = mxu as i32;
        let my = myu as i32;
        if (mx, my) != DERNIERE_POSITION.swap_pair(mx, my) || wheel != 0 || left {
            note_activite();
        }
        let (molette_prise, repeindre) = crate::gui::question::souris(mx, my, wheel as i32);
        if molette_prise { wheel = 0; }
        if repeindre {
            degats.ajoute(Origine::BarreHaute, zone_question());
            sale = true;
        }
        // BOUCHAUD_GUI_FRONT_PENDANT_GLISSEMENT_V1
        //
        // Un front montant alors qu'un glissement est DEJA ouvert ne peut pas
        // etre un nouvel appui : le glissement ne survit pas au relachement,
        // il est repris juste en dessous. Si le bureau voit malgre tout le
        // bouton remonter, c'est son ETAT qui a vacille -- pas la main de
        // l'utilisateur. Le compter pour un clic rearmait le detecteur de
        // double-clic a chaque tour, et maintenir une barre de titre basculait
        // le plein ecran au lieu de deplacer la fenetre.
        let glissement_en_cours = drag.is_some() || icon_drag.is_some();
        let click = left && !prev_left && !glissement_en_cours;
        // BOUCHAUD_NOTIFICATIONS_V1 : un appui sur une notification est a elle,
        // de l'appui au relachement ; la fenetre dessous n'en sait rien.
        if click && crate::gui::question::clic(mx, my, maintenant) {
            appui_notification = true;
            degats.ajoute(Origine::BarreHaute, zone_question());
            sale = true;
        } else if click {
            if let Some(cible) = crate::gui::notifications::clic(mx, my, maintenant) {
                appui_notification = true;
                ouvre_cible(&mut wins, home, &mut degats, cible);
                sale = true;
            }
        }
        if !left { appui_notification = false; }
        let click = click && !appui_notification;
        let release = !left && prev_left;
        prev_left = left;
        // La position part au client quand le curseur bouge **ou** quand un
        // bouton change d'etat. Ne suivre que le mouvement laissait le client
        // croire que le bouton etait reste enfonce : sans deplacement entre
        // l'appui et le relachement, aucun message ne portait le relachement, et
        // le clic suivant n'avait plus de front montant a montrer. Un seul clic
        // fonctionnait, puis plus aucun.
        let boutons = boutons_lus | appui_rejoue as u32 | (droit_rejoue as u32) << 1;
        let flux = crate::net::diag_distant::VUE.active();
        if (mxu, myu) != derniere_souris || boutons != derniers_boutons || flux != flux_brdp {
            // Une vue qui s'ouvre sur un bureau immobile attend aussi les
            // fenetres que le GPU pose.
            if flux && !flux_brdp { crate::gui::composition::vue_due(); }
            flux_brdp = flux;
            tire_curseur(mxu as i32, myu as i32, boutons & 1 != 0, centre_ouvert, &mut curseur_tenu, &mut degats);
            // Une bulle ou une question garde son clic : ni les widgets ni la barre, dessous, ne le voient.
            let decouvert = !menu_open && !centre_ouvert && !crate::gui::question::visible()
                && !appui_notification && !crate::gui::notifications::sous(mx, my);
            if let Some(client) = widgets_visuels.as_mut() {
                let (x, y) = (mxu as i32, myu as i32);
                let nu = decouvert && !wins.iter().any(|w| !w.min && x >= w.x && x < w.x + w.w && y >= w.y && y < w.y + w.h);
                let (wx, wy, _, _) = widgets::widget_rect();
                crate::gui::visuels_widgets::pointeur(client, x - wx as i32, y - wy as i32, boutons, nu);
            }
            smooth.pointeur(mxu as i32, myu as i32, boutons, decouvert);
            // Clic droit sur une application de la barre : le menu de sa fenetre.
            if boutons & 2 != 0 && derniers_boutons & 2 == 0 && crate::gui::smooth::prete() && !menu_open && !centre_ouvert {
                use crate::gui::atelier::dock::Cible;
                let fenetre = widgets::cible_dock(&wins, mx, my).and_then(|cible| match cible {
                    Cible::Epingle(k) => widgets::fenetre_epinglee(&wins, k),
                    Cible::Fenetre(j) => widgets::fenetre_autre(&wins, j),
                    Cible::Applications => None,
                });
                if let Some(i) = fenetre {
                    if widgets::indice_focus(&wins) != Some(i) {
                        handle_click(mx, my, maintenant, &mut title_clicks, &mut wins, &mut menu_open, &mut centre_ouvert,
                            &mut drag, &mut quit, home, &mut icon_drag, &mut degats);
                    }
                    let agrandie = widgets::indice_focus(&wins).is_some_and(|i|
                        wins[i].placement == crate::gui::windowing::WindowPlacement::Maximized);
                    window::regle_menu_fenetre(Some((mx - 20, agrandie)));
                    menu_open = true;
                    anime_menu(true);
                    degats.ajoute(Origine::Menu, empreinte_menu());
                    sale = true;
                }
            }
            let avant = if derniere_souris.0 == usize::MAX {
                None // premier tour : rien n'a encore ete dessine
            } else {
                Some((derniere_souris.0 as i32, derniere_souris.1 as i32))
            };
            // Curseur materiel : un message sur sa propre file, aucun degat. S'il cesse d'etre
            // disponible (scanout rendu), retour au curseur logiciel.
            let materiel = crate::drivers::virtio_gpu::curseur_materiel_pose(mxu, myu)
                || crate::drivers::dcn_curseur::pose(mxu,myu);
            let ancien_gpu = CURSEUR_MATERIEL.swap(materiel, core::sync::atomic::Ordering::Relaxed);
            if materiel != ancien_gpu {
                crate::serial_println!("BOUCHAUD_CURSEUR_MATERIEL actif={}", materiel as u8);
            }
            let traces = transition::empreintes_logicielles(
                avant.filter(|_| !ancien_gpu), (!materiel).then_some((mx, my)),
            );
            for (rect, cible) in traces.iter() {
                degats.ajoute(origine_de(cible), rect);
            }
            crate::gui::atelier::loupe::vise(mxu, myu);
            if crate::gui::atelier::loupe::active() {
                // La vue suit : un point suffit a la faire represente toute entiere.
                degats.ajoute(Origine::Curseur, crate::gui::protocole::Rect { x: mx, y: my, largeur: 1, hauteur: 1 });
            }
            derniere_souris = (mxu, myu);
            derniers_boutons = boutons;
            sale = true;
            derniere_entree = maintenant;
            note_entree_bureau(&mut veilleur, maintenant);
            transmet_position(&mut wins, mx, my, if appui_notification { 0 } else { boutons });
            let new_hover = hovered_button_rect(&wins, mx, my);
            if new_hover != hover_button {
                if let Some(rect) = hover_button { degats.ajoute(Origine::Fenetre, rect); }
                if let Some(rect) = new_hover { degats.ajoute(Origine::Fenetre, rect); }
                hover_button = new_hover;
            }
        }
        // BOUCHAUD_GUI_DAMAGE_ORIGIN_V1
        //
        // Ce qui etait ici : `click || release || wheel != 0` -> plein ecran.
        // Le meme defaut que le clavier, par une autre porte. Un clic dans une
        // page ne change rien au BUREAU : le client recoit l'evenement et
        // annoncera son degat s'il repeint. Un cran de molette encore moins.
        //
        // L'entree reste notee -- elle pilote la cadence de recomposition d'un
        // client muet -- mais elle ne salit plus rien par elle-meme. Ce sont
        // `handle_click` et `handle_wheel` qui disent ce qu'ils ont change.
        if click || release || wheel != 0 {
            derniere_entree = maintenant;
            note_entree_bureau(&mut veilleur, maintenant);
        }

        if left {
            if let Some(d) = drag {
                // Deplacer ou redimensionner ne salit que l'union de la
                // position quittee et de celle atteinte. Le fond redecouvert
                // est dans la premiere, le cadre nouveau dans la seconde.
                let avant = wins.last().map(cadre_fenetre).unwrap_or_default();
                if let Some(w) = wins.last_mut() {
                    match d {
                        Drag::Move(ox, oy) => {
                            // BOUCHAUD_TITRE_CLIC_V1 : une fenetre agrandie ou aimantee ne
                            // se rend qu'une fois TIREE, jamais sur un simple clic.
                            let mut ox = ox;
                            if w.placement != crate::gui::windowing::WindowPlacement::Normal
                                && crate::gui::windowing::tire_assez(depart_glissement, (mx, my))
                            {
                                let id = w.id;
                                if route_window_command(w, crate::gui::windowing::WindowCommand::Restore(id)) {
                                    ox = w.w / 2; // la fenetre rendue se tient par son milieu
                                    drag = Some(Drag::Move(ox, oy));
                                }
                            }
                            if w.placement == crate::gui::windowing::WindowPlacement::Normal {
                                w.x = mx - ox; w.y = my - oy;
                                clamp_win(w);
                            }
                        }
                        Drag::Resize(edge) => {
                            use crate::gui::windowing::ResizeEdge::*;
                            w.placement = crate::gui::windowing::WindowPlacement::Normal;
                            if matches!(edge, Left | NorthWest | SouthWest) {
                                let right = w.x + w.w; w.x = mx.min(right - MIN_W); w.w = right - w.x;
                            }
                            if matches!(edge, Right | NorthEast | SouthEast) { w.w = (mx - w.x).max(MIN_W); }
                            if matches!(edge, Top | NorthWest | NorthEast) {
                                let bottom = w.y + w.h; w.y = my.min(bottom - MIN_H); w.h = bottom - w.y;
                            }
                            if matches!(edge, Bottom | SouthWest | SouthEast) { w.h = (my - w.y).max(MIN_H); }
                            if w.x + w.w > fb::width() as i32 { w.w = fb::width() as i32 - w.x; }
                            if w.y + w.h > fb::height() as i32 - DOCK_H as i32 { w.h = fb::height() as i32 - DOCK_H as i32 - w.y; }
                            clamp_win(w);
                        }
                    }
                }
                let apres = wins.last().map(cadre_fenetre).unwrap_or_default();
                for (rect, cible) in transition::fenetre_bougee(avant, apres).iter() {
                    degats.ajoute(origine_de(cible), rect);
                }
                sale = true;
            } else if let Some((idx, ox, oy, _, _)) = icon_drag {
                // BOUCHAUD_GUI_EMPREINTE_ICONE_V1 : le libelle deborde de
                // l'icone. C'est son empreinte, pas son rectangle, qu'il faut
                // invalider — des deux cotes du deplacement.
                let avant = widgets::empreinte_icone(idx);
                let new_x = (mx - ox).max(0);
                let new_y = (my - oy).max(BAR_H as i32);
                unsafe { window::ICON_POSITIONS[idx] = (new_x, new_y); }
                degats.ajoute(Origine::Icone, avant);
                degats.ajoute(Origine::Icone, widgets::empreinte_icone(idx));
                sale = true;
            }
        } else {
            let ended_drag = drag.take();
            if release {
                // Un appui qui a servi a TIRER n'ouvre pas un double-clic.
                // Sans cet oubli, relacher une fenetre deplacee puis
                // reappuyer sur sa barre de titre la basculait en plein ecran.
                if ended_drag.is_some() {
                    let bouge = (mx - depart_glissement.0)
                        .abs()
                        .max((my - depart_glissement.1).abs());
                    if bouge > crate::gui::windowing::DoubleClickDetector::MAX_DISTANCE {
                        title_clicks.oublie();
                    }
                }
                if matches!(ended_drag, Some(Drag::Move(..)))
                    && crate::gui::windowing::tire_assez(depart_glissement, (mx, my))
                {
                    if let Some(window) = wins.last_mut() {
                        let before = cadre_fenetre(window);
                        if mx <= crate::gui::windowing::SNAP_THRESHOLD && window.flags.snappable {
                            let id = window.id;
                            route_window_command(window, crate::gui::windowing::WindowCommand::Snap(
                                id, crate::gui::windowing::SnapZone::Left));
                        } else if mx >= fb::width() as i32 - crate::gui::windowing::SNAP_THRESHOLD && window.flags.snappable {
                            let id = window.id;
                            route_window_command(window, crate::gui::windowing::WindowCommand::Snap(
                                id, crate::gui::windowing::SnapZone::Right));
                        } else if my <= BAR_H as i32 + crate::gui::windowing::SNAP_THRESHOLD {
                            let id = window.id;
                            route_window_command(window, crate::gui::windowing::WindowCommand::Maximize(id));
                        }
                        for (rect, cible) in transition::fenetre_bougee(before, cadre_fenetre(window)).iter() {
                            degats.ajoute(origine_de(cible), rect);
                        }
                    }
                }
                if ended_drag.is_some() {
                    if let Some(window) = wins.last() {
                        journalise_geometrie(window);
                    }
                }
                if let Some((idx, _, _, smx, smy)) = icon_drag.take() {
                    let moved = (mx - smx).abs().max((my - smy).abs());
                    if moved < 6 {
                        // Clic — verifier double-clic
                        let tick = crate::kernel::timer::ticks();
                        // Fenetre de double-clic : une demi-seconde.
                        let fenetre = crate::kernel::timer::TICKS_PER_SECOND / 2;
                        let double = last_icon_tap
                            .map_or(false, |(li, lt)| li == idx && tick.wrapping_sub(lt) < fenetre);
                        if double {
                            let kind = ICONS[idx].1;
                            if kind == window::KIND_NAVIGATEUR {
                                lance_navigateur(&mut wins, home, &mut degats);
                            } else if kind == window::KIND_DOOM {
                                lance_doom(&mut wins, home, &mut degats);
                            } else if kind == window::KIND_CALCULATRICE {
                                lance_calculatrice(&mut wins, home, &mut degats);
                            } else {
                                ouvre_app_integree(&mut wins, home, &mut degats, kind);
                            }
                            // Une fenetre vient d'apparaitre : sans cela, la
                            // trame ne serait composee qu'au prochain degat.
                            sale = true;
                            last_icon_tap = None;
                        } else {
                            last_icon_tap = Some((idx, tick));
                        }
                    }
                }
            }
        }

        if click {
            #[cfg(feature = "reference-desktop")]
            crate::serial_println!(
                "BOUCHAUD_STAGE2_CLICK_DISPATCHED x={} y={} buttons={:#x}",
                mx, my, crate::drivers::mouse::buttons(),
            );
            let sans_glissement = drag.is_none();
            handle_click(mx, my, maintenant, &mut title_clicks, &mut wins, &mut menu_open,
                &mut centre_ouvert,
                &mut drag, &mut quit, home, &mut icon_drag, &mut degats);
            if sans_glissement && drag.is_some() {
                depart_glissement = (mx, my);
            }
            sale = true;
        }
        // La barre du haut nomme l'application active et le titre de sa
        // fenetre : elle n'est recomposee que si l'un des deux change.
        {
            let signature = widgets::indice_focus(&wins).map(|i| (wins[i].id.get(), wins[i].title.len()));
            if signature != signature_barre {
                signature_barre = signature;
                degats.ajoute(Origine::BarreHaute, barre_haute_rect());
                sale = true;
            }
        }
        if wheel != 0 {
            if handle_wheel(mx, my, wheel, &mut wins) {
                sale = true;
            }
        }

        // BOUCHAUD_GUI_HOVER_CONTRAT_V1
        //
        // LE BUG QUE CE BLOC CORRIGE
        // --------------------------
        // `draw_menu` met en valeur la ligne sous le pointeur : fond plus clair
        // sur toute la largeur, bordure de selection a gauche, texte blanc et
        // en gras. Cela repeint une bande de 178 x 22 pixels.
        //
        // Un deplacement de souris n'invalidait pourtant que deux empreintes de
        // curseur de 14 x 22. Passer d'une entree du menu a la suivante
        // presentait donc la nouvelle ligne — le curseur est dessus, son
        // empreinte la recoupe — mais JAMAIS l'ancienne. Deux lignes
        // apparaissaient en surbrillance, puis trois, puis toute la colonne
        // parcourue : le menu gardait la trace du chemin du pointeur.
        //
        // Entrer dans le menu et en sortir sont le meme defaut par les bords :
        // en sortant, la derniere ligne survolee n'etait invalidee par personne.
        //
        // CE QUI N'EST PAS FAIT : `degats.tout()`. Le survol change une ligne,
        // parfois deux. Repeindre l'ecran pour cela rendrait le compositeur
        // event-driven inutile a chaque pixel de deplacement dans le menu.
        //
        // Le bureau garde donc l'ancien survol, et invalide les DEUX lignes.
        // `window::ligne_menu_survolee` est la meme fonction que celle dont
        // `draw_menu` deduit ce qu'il peint : les deux ne peuvent pas diverger.
        let nouveau_survol = if menu_open {
            window::ligne_menu_survolee(mx, my)
        } else {
            None
        };
        if nouveau_survol != survol_menu {
            if window::lanceur() || window::recherche_ouverte() || window::menu_fenetre().is_some() {
                for case in [survol_menu, nouveau_survol].into_iter().flatten() {
                    degats.ajoute(Origine::Menu, window::rect_ligne_menu(case));
                }
            } else {
                let lignes = transition::survol_menu_change(
                    window::menu_proto(), survol_menu, nouveau_survol,
                );
                for (rect, cible) in lignes.iter() {
                    degats.ajoute(origine_de(cible), rect);
                }
            }
            survol_menu = nouveau_survol;
            sale = true;
        }

        // Survol du centre de controle et de son bouton : meme contrat
        // (BOUCHAUD_GUI_HOVER_CONTRAT_V1). Les boites viennent de
        // `atelier::centre`, celles que peint `draw_centre` et que lit le clic.
        // Le bouton n'est mesure que pres de la barre : sa largeur depend du
        // libelle reseau, qu'on ne recalcule pas a chaque tour pour rien.
        let pres_barre = my >= fb::height() as i32 - DOCK_H as i32 && window::barre_haute_visible();
        if pres_barre || survol_bouton_centre {
            let survole = pres_barre && widgets::bouton_centre().hit(mx, my);
            if survole != survol_bouton_centre {
                survol_bouton_centre = survole;
                degats.ajoute(Origine::BarreHaute, barre_haute_rect());
                sale = true;
            }
        }
        // Survol du dock. Mesure seulement pres du bas de l'ecran (ou si une
        // cellule etait survolee) : ailleurs, aucune cellule ne peut l'etre.
        // L'agrandissement suit le pointeur : tant qu'il bouge au-dessus du
        // dock, la bande du dock est recomposee -- et rien d'autre.
        let pres_dock = my >= fb::height() as i32 - crate::gui::atelier::dock::HAUTEUR_ZONE as i32;
        // Le pointeur arrive : la loupe s'ouvre d'un ressort, pas d'un coup.
        let sous_loupe = pres_dock && window::dock_visible() && window::sous_loupe(mx, my);
        if sous_loupe && !loupe_ouverte {
            crate::gui::atelier::effets::loupe_entre(vers_boite(barre_taches_rect()));
            sale = true;
        }
        loupe_ouverte = sous_loupe;
        if pres_dock || survol_dock.is_some() {
            let h = fb::height() as u32;
            let nouveau = if pres_dock && !menu_open && !centre_ouvert {
                widgets::infobulle_dock(&wins, mx, my).map(|(cible, bulle)| {
                    let emp = window::agencement_dock(&wins, mx, my).empreinte(h);
                    (cible, depuis_boite(emp).union(&depuis_boite(bulle)))
                })
            } else {
                None
            };
            let bouge = (mx, my) != dernier_pointeur_dock;
            let change = nouveau.map(|x| x.0) != survol_dock.map(|x| x.0);
            if change || (bouge && (nouveau.is_some() || survol_dock.is_some())) {
                if let Some((cible, zone)) = survol_dock {
                    if change {
                        crate::gui::atelier::effets::quitte(cible);
                    }
                    degats.ajoute(Origine::BarreTaches, zone);
                }
                if let Some((cible, zone)) = nouveau {
                    if change {
                        crate::gui::atelier::effets::survole(cible, vers_boite(zone));
                    }
                    degats.ajoute(Origine::BarreTaches, zone);
                }
                sale = true;
            }
            dernier_pointeur_dock = (mx, my);
            survol_dock = nouveau;
        }
        let nouveau_centre = if centre_ouvert {
            { let (l, b) = window::ancre_centre(); crate::gui::atelier::centre::action_sous(l, b, mx, my) }
        } else {
            None
        };
        if nouveau_centre != survol_centre {
            for action in [survol_centre, nouveau_centre].into_iter().flatten() {
                degats.ajoute(Origine::Menu, rect_action_centre(action));
            }
            survol_centre = nouveau_centre;
            sale = true;
        }

        // ---- Clients ring 3 ----
        //
        // Un client muet ne dit pas quand il peint : le compositeur recopie sa
        // surface sans savoir si elle a change. On ne le fait donc pas a chaque
        // tour, mais a une cadence qui suit ce qui peut faire bouger l'image —
        // pleine cadence juste apres une entree, cadence de veille sinon.
        let client_muet_visible = wins.iter().any(|w| {
            !w.min && w.app.client().map_or(false, |client| client.recompose_a_l_aveugle())
        });
        let etat_aveugle = politique::Etat {
            maintenant_ms: maintenant,
            client_muet_visible,
            dernier_aveugle_ms: dernier_aveugle,
            derniere_entree_ms: derniere_entree,
            ..Default::default()
        };
        let recompose_aveugle = politique::doit_recomposer_aveugle(&etat_aveugle);
        if recompose_aveugle {
            dernier_aveugle = maintenant;
            reveil::note_recomposition_aveugle();
        }
        // ---- Jauge de chargement ----
        //
        // BOUCHAUD_C13_JAUGE_DE_CHARGEMENT_V1
        //
        // La FIN d'une rafale de trames est un non-evenement : personne ne
        // l'annonce, il faut venir la constater. C'est ce tic qui arrete le
        // chronometre, et c'est lui aussi qui fait avancer la barre -- une
        // barre de progression est la seule chose du bureau qui bouge sans
        // qu'aucune entree ne l'ait demande.
        //
        // Il ne salit QUE la barre de titre et les trois premieres lignes du
        // contenu, et seulement quand quelque chose a change. Une jauge
        // terminee est immobile : elle ne coute plus rien jusqu'a son
        // effacement.
        let mut jauge_visible = false;
        if maintenant.wrapping_sub(derniere_jauge) >= politique::PERIODE_JAUGE_MS {
            derniere_jauge = maintenant;
            for w in wins.iter_mut() {
                if w.min || !window::est_client(w) {
                    continue;
                }
                let zone = window::zone_jauge(w);
                let Some(client) = w.app.client_mut() else { continue };
                // BOUCHAUD_P19_BROWSER_LOADING_SINGLE_OWNER_V1
                // On continue de mesurer les rafales de trames sans generer de
                // repaint OS pour la navigation : seul le demarrage a une jauge.
                let jauge_change = client.tic_jauge(maintenant);
                let demarrage = client.etat == crate::gui::client::Etat::Demarrage;
                if jauge_change && demarrage {
                    degats.ajoute(Origine::Client, zone);
                    sale = true;
                }
                jauge_visible |= demarrage && client.jauge.visible();
            }
        } else {
            jauge_visible = wins.iter().any(|w| !w.min
                && matches!(&w.app, App::Navigateur { client }
                    if client.etat == crate::gui::client::Etat::Demarrage && client.jauge.visible()));
        }

        // L'instant ou ce tour commence a lire les clients : tout `FrameReady`
        // ecrit AVANT est lu par ce tour ou par un precedent. Voir
        // `temoin_composition` plus bas.
        let pompe_t_ms = crate::kernel::timer::monotonic_ms();
        degats_routes.clear();
        let (degat_clients, perte_fenetre, gpu_sale) = pompe_clients(&mut wins, recompose_aveugle, &mut degats_routes, &mut degats);
        if !degat_clients.vide() {
            sale = true;
            degats.ajoute(Origine::Client, degat_clients);
        }
        for r in degats_routes.iter().copied() {
            if !r.vide() {
                sale = true;
                degats.ajoute(Origine::Client, r);
            }
        }
        if gpu_sale {
            sale = true;
            trame_gpu_due = true;
        }
        if perte_fenetre {
            sale = true;
        }

        // Le navigateur demarre explicitement depuis le bureau ou BRDP.
        // Le diagnostic reseau est ainsi disponible avant sa charge CPU/RAM.
        //
        // BOUCHAUD_NAVIGATEUR_ATTEND_SON_RESOLVEUR_V2
        //
        // Mais une demande faite avant le bail ne doit pas partir avant lui.
        // Le navigateur lit son resolveur UNE FOIS, a l'exec ; le releve du
        // 16 septembre montre ce que donne un depart trop tot :
        //
        //     t=5799 ms  bureau-premiere-trame
        //     t~6500 ms  le lien Ethernet monte (autonegociation cuivre)
        //     t=6799 ms  navigateur-demande -- resolveur=NON-CONFIGURE
        //
        // et la session entiere se passe sans DNS. La V1 retenait le
        // demarrage AUTOMATIQUE ; p18 a retire celui-ci, et la retenue avec
        // lui, alors qu'un clic des la premiere trame ou un `browser start`
        // BRDP enchaine apres un redemarrage reproduisent le meme depart. La
        // retenue s'applique donc maintenant a la demande : voir
        // `demarrage_navigateur::Portail`.
        //
        // L'attente est BORNEE et ne bloque rien : la boucle continue de
        // dessiner, et l'horloge la reveille chaque seconde pour reevaluer.
        // Sans carte, on n'attend pas -- un bail ne peut pas venir, et la page
        // locale n'a besoin de personne.
        if !services_initialises && derniere_trame != 0 {
            let decision = crate::gui::demarrage_navigateur::decide(
                maintenant.saturating_sub(debut_services),
                // Un bail peut encore arriver tant qu'il y a une carte
                // utilisable. Le lien qui n'est pas ENCORE monte n'est pas une
                // absence de cable : l'autonegociation cuivre dure trois
                // secondes.
                !matches!(
                    crate::net::etat_demarrage(),
                    crate::net::Demarrage::SansCarte | crate::net::Demarrage::CarteRefusee,
                ),
                matches!(crate::net::etat_demarrage(), crate::net::Demarrage::Pret),
                crate::gui::demarrage_navigateur::REPOS_BUREAU_MS,
                crate::gui::demarrage_navigateur::ATTENTE_MAXIMALE_MS,
            );
            // Aux TRANSITIONS seulement : une ligne par tour de compositeur
            // noierait le releve a soixante par seconde. `demande` dit si un
            // demarrage attendait : sans lui, « reseau-pret » se lirait comme
            // « navigateur lance ».
            if decision != derniere_decision_navigateur {
                derniere_decision_navigateur = decision;
                crate::serial_println!(
                    "BOUCHAUD_NAVIGATEUR_DEPART decision={} t_ms={} bail={} demande={}",
                    decision.nom(),
                    maintenant.saturating_sub(debut_services),
                    crate::net::bail_obtenu() as u8,
                    if portail.retient() { "retenue" } else { "aucune" },
                );
            }
            if decision.lance() {
                services_initialises = true;
            }
        }
        #[cfg(volume_rr_rust)]
        let demande = crate::gui::connexion::prend();
        #[cfg(volume_rr_rust)]
        if let Some((_, url)) = demande.as_ref().filter(|d| d.0 == crate::gui::connexion::FONDS) {
            montre_fonds(&mut wins, home, &mut degats, url);
            degats.tout();
            sale = true;
        } else if let Some((nom, url)) = demande {
            // D'abord un onglet du navigateur du bureau : l'utilisateur y est
            // deja connecte. Sinon (navigateur ferme ou plus ancien), une
            // fenêtre a part, avec son propre arbre et un profil jetable :
            // deux navigateurs ne partagent jamais une base de cookies.
            let onglet = wins.iter_mut().position(|w| match &mut w.app {
                App::Navigateur { client } => client.ouvre_onglet(&url),
                _ => false,
            });
            if let Some(i) = onglet {
                wins[i].min = false;
                remonte_fenetre(&mut wins, i);
                degats.tout();
                sale = true;
                crate::serial_println!("CONNEXION_ONGLET fournisseur={}", nom);
            }
            let comptes = wins.iter().filter(|w| matches!(&w.app, App::Application { client }
                if client.image == client::CHEMIN_NAVIGATEUR)).count();
            let titre = alloc::format!("{} · {}", nom, window::TITRE_NAVIGATEUR);
            let env = [alloc::format!("BOUCHAUD_M9_URL={}", url),
                String::from(client::ENV_CONNEXION),
                String::from("BOUCHAUD_LADYBIRD_EPHEMERAL=1"),
                String::from("BOUCHAUD_DISABLE_DISK_CACHE=1"),
                String::from("BOUCHAUD_DISABLE_SQL=1")];
            if onglet.is_some() {
                // Rien d'autre a ouvrir.
            } else if comptes < 3 && lance_application_zone_env(&mut wins, home, &mut degats,
                client::CHEMIN_NAVIGATEUR, &titre, (NAV_LARGEUR, NAV_HAUTEUR), &env) {
                if let Some(w) = wins.last_mut() {
                    w.x += (comptes as i32 - 1) * 128;
                    w.y += comptes as i32 * 60;
                    clamp_win(w);
                }
                degats.tout();
                sale = true;
            } else {
                crate::serial_println!("CONNEXION_REFUSEE fournisseur={}", nom);
            }
        }
        let commande_lue = crate::gui::services::prend_commande();
        let vue = match commande_lue {
            0 => crate::gui::demarrage_navigateur::Commande::Aucune,
            crate::gui::services::DEMARRER => crate::gui::demarrage_navigateur::Commande::Demarrer,
            crate::gui::services::ARRETER => crate::gui::demarrage_navigateur::Commande::Arreter,
            _ => crate::gui::demarrage_navigateur::Commande::Autre,
        };
        let mut service_action = match portail.filtre(vue, services_initialises) {
            crate::gui::demarrage_navigateur::Commande::Aucune => 0,
            crate::gui::demarrage_navigateur::Commande::Demarrer => crate::gui::services::DEMARRER,
            crate::gui::demarrage_navigateur::Commande::Arreter => crate::gui::services::ARRETER,
            crate::gui::demarrage_navigateur::Commande::Autre => commande_lue,
        };
        if vue == crate::gui::demarrage_navigateur::Commande::Demarrer && service_action == 0 {
            crate::serial_println!(
                "BOUCHAUD_NAVIGATEUR_DEMANDE_RETENUE decision={} t_ms={}",
                derniere_decision_navigateur.nom(),
                maintenant.saturating_sub(debut_services),
            );
        }
        // P18_CHILD_RECOVERY_V1. Une commande STOP/RESTART explicite est
        // prioritaire. Le bureau ne repart qu'apres le delai de grace du
        // courtier et seulement si une fenetre Ladybird est encore ouverte.
        if service_action == 0 && wins.iter().any(|w| matches!(&w.app, App::Navigateur { .. }))
            && crate::gui::services::relance_enfant_si_necessaire(
                crate::kernel::timer::monotonic_ns())
        {
            service_action = crate::gui::services::REDEMARRER;
        }

        // BOUCHAUD_P0_REMOTE_CONTROL_V1_2_TWO_PHASE_RESTART
        // Le releve physique du 25/09/2026 a prouve STOP seul et START seul,
        // mais le V1.1 les enchainait dans le meme tour du WM et rendait BRDP
        // indisponible pendant la relance. Un restart est maintenant deux phases:
        // ce tour detruit l'ancien arbre puis programme DEMARRER; prend_commande()
        // ayant deja eu lieu, le start ne peut etre consomme qu'au tour suivant.
        if service_action == crate::gui::services::REDEMARRER {
            for w in wins.iter_mut() {
                if let App::Navigateur { client } = &mut w.app { client.termine(); }
            }
            wins.retain(|w| !matches!(&w.app, App::Navigateur { .. }));
            crate::gui::services::arrete();
            degats.tout();
            sale = true;
            crate::serial_println!(
                "BOUCHAUD_REMOTE_BROWSER_RESTART phase=stopped next=start t_ms={}",
                crate::kernel::timer::monotonic_ms(),
            );
            crate::gui::services::demande(crate::gui::services::DEMARRER);
        } else if service_action == crate::gui::services::ARRETER {
            for w in wins.iter_mut() {
                if let App::Navigateur { client } = &mut w.app { client.termine(); }
            }
            wins.retain(|w| !matches!(&w.app, App::Navigateur { .. }));
            crate::gui::services::arrete();
            degats.tout(); sale = true;
        } else if service_action == crate::gui::services::DEMARRER
            && !wins.iter().any(|w| matches!(&w.app, App::Navigateur { .. })) {
            // Lu AVANT le lancement, qui consomme l'URL. Le demarrage de
            // service reste reduit au Dock ; une ouverture d'URL se montre.
            let revient = crate::gui::services::prend_revient_visible();
            let montrer = crate::gui::services::url_en_attente() || revient;
            lance_navigateur(&mut wins, home, &mut degats);
            if let Some(w) = wins.last_mut() {
                if let App::Navigateur { client } = &mut w.app {
                    client.envoie_configuration(false);
                    w.min = !montrer;
                }
            }
            // LE DERNIER POINT DE LA CHRONOLOGIE, ET IL DIT LE RESULTAT.
            //
            // `navigateur-demande` dit qu'on a demande ; celui-ci dit ce qu'on
            // a obtenu. Une fenetre cliente presente veut dire que le
            // navigateur a demarre ; son absence veut dire qu'il a echoue --
            // binaire manquant, par exemple -- et la chronologie doit le
            // porter plutot que d'annoncer un lancement qui n'a pas eu lieu.
            //
            // Dans les deux cas l'amorcage est FINI : ce qui suit -- un clic
            // sur « Demarrer Ladybird », un relancement -- appartient a la vie
            // du systeme. Sans cette fermeture, chaque clic reposait un point
            // d'amorcage, ecrasait le `delta_ms` du suivant et faisait accuser
            // « navigateur-lance » par l'ecran de faute des heures plus tard.
            let demarre = wins.iter().any(|w| matches!(&w.app, App::Navigateur { .. }));
            crate::platform::pc::ecran_faute::point(if demarre {
                "navigateur-lance"
            } else {
                "navigateur-echec"
            });
            crate::platform::pc::ecran_faute::amorcage_clos();
            sale = true;
        }

        // BOUCHAUD_VISUELS_WIDGETS_V2 : lance une fois, puis releve ses trames.
        if !widgets_visuels_tente {
            widgets_visuels_tente = true;
            widgets_visuels = crate::gui::visuels_widgets::lance(home);
        }
        if let Some(client) = widgets_visuels.as_mut() {
            let avant = widgets::widget_rect();
            let (image, reglage) = crate::gui::visuels_widgets::pompe(client);
            if let Some(r) = reglage { crate::gui::reglage_demande::demande_reglage_de(r, "Vous, dans les widgets du bureau"); }
            if image {
                for (x, y, l, h) in [avant, widgets::widget_rect()] {
                    degats.ajoute(Origine::Icone, Rect::neuf(x as i32, y as i32, l as u32, h as u32));
                }
                sale = true;
            }
        }

        // BOUCHAUD_SMOOTH_V1 : la barre, dessinee en anneau 3.
        if smooth.tour(&wins, home, crate::kernel::timer::monotonic_ms()) {
            degats.ajoute(Origine::BarreTaches, barre_taches_rect());
            sale = true;
        }

        // L'etat des radios, du son et de l'ecran change sans geste.
        let t = crate::kernel::timer::monotonic_ms();
        if centre_ouvert && t.saturating_sub(releve_centre) >= 250 {
            releve_centre = t;
            if widgets::centre_a_change() {
                degats.ajoute(Origine::Menu, empreinte_centre());
                sale = true;
            }
        }
        // Les Reglages (fenetre ordinaire) demandent les memes reglages.
        let des_reglages = wins.iter_mut().find_map(|w| {
            let client = w.app.client_mut()?;
            let r = match client.image.as_str() {
                CHEMIN_REGLAGES => (crate::gui::reglage_demande::lit_reglage(&client.titre)?, "Vous, dans les Réglages"),
                CHEMIN_PERSONNALISATION => (crate::gui::reglage_demande::lit_personnalisation(&client.titre)?, "Vous, dans Personnalisation"),
                _ => return None,
            };
            client.titre.clear();
            Some(r)
        });
        for (r, ou) in des_reglages.into_iter().chain(crate::gui::reglage_demande::prends_reglages()) {
            if matches!(r, crate::gui::reglage_demande::Reglage::Fonds) {
                lance_par_kind(&mut wins, home, &mut degats, window::KIND_FONDS);
                sale = true;
            } else if let crate::gui::reglage_demande::Reglage::Panneau { bluetooth } = r {
                ouvre_panneau_radio(&mut wins, home, &mut degats, bluetooth);
                sale = true;
            } else if applique_reglage(r, ou) {
                sale = true;
                degats.tout();
            }
        }
        crate::kernel::historique::tour(t);
        crate::kernel::pourquoi::tour(t);
        if crate::gui::atelier::reglages::tour_choix(t) {
            sale = true;
            degats.tout();
        }

        // Logiciels non natifs : la fenetre « Logiciels » (et elle seule) demande
        // d'ouvrir un logiciel installe par le titre « x11:COMMANDE ». La commande
        // doit etre un fichier de /usr/bin sans espace ni « .. » : le pont X11 la
        // lance telle quelle.
        let demande_x11 = wins.iter_mut().find_map(|w| {
            let client = w.app.client_mut()?;
            if client.image != CHEMIN_LOGICIELS {
                return None;
            }
            let cmd = client.titre.strip_prefix("x11:").map(alloc::string::String::from)?;
            client.titre = String::from("Logiciels");
            Some(cmd)
        });
        #[cfg(volume_rr)]
        let demande_x11 = {
            use crate::fs::volume_rr;
            let clic = demande_x11.as_deref() == Some("rustrover");
            if clic {
                volume_rr::demande();
            }
            // Identifier la fenêtre par le PID lancé ici, jamais par son titre.
            let index = wins.iter().position(|w| w.app.client().is_some_and(|c|
                c.image == CHEMIN_XBRIDGE && Some(c.pid) == pont_rr));
            if index.is_none() {
                pont_rr = None;
            }
            if volume_rr::ouverture() {
                if let Some(i) = index {
                    if wins[i].min {
                        let id = wins[i].id;
                        route_window_command(&mut wins[i], crate::gui::windowing::WindowCommand::Restore(id));
                    }
                    if let Some(c) = wins[i].app.client_mut() {
                        c.abime_tout();
                    }
                    remonte_fenetre(&mut wins, i);
                    degats.tout();
                } else {
                    let (w, h) = window::zone_maximale();
                    let env = [
                        #[cfg(volume_rr_rust)]
                        String::from("CARGO_HOME=/usr/lib/rust/cargo-home"),
                        // RustRover interroge la copie de std hors du projet et de
                        // son .cargo/config.toml, avec --filter-platform cible.json.
                        #[cfg(volume_rr_rust)]
                        String::from("CARGO_UNSTABLE_JSON_TARGET_SPEC=true"),
                        #[cfg(volume_rr_rust)]
                        String::from("BROWSER=/usr/bin/xdg-open"),
                        // Terminal de l'IDE et outil Bash de Claude Code.
                        #[cfg(volume_rr_rust)]
                        String::from("SHELL=/usr/bin/bash"),
                        #[cfg(volume_rr_rust)]
                        String::from("CARGO_PROFILE_DEV_DEBUG=0"),
                        #[cfg(volume_rr_rust)]
                        String::from("CARGO_INCREMENTAL=0"),
                        String::from("GIT_SSL_CAINFO=/etc/ssl/certs/ca-certificates.crt"),
                        // Le volume IDE fournit fsnotifier statique et le noyau inotify.
                        // SDL des applications du terminal doit dessiner dans Xvfb.
                        String::from("SDL_VIDEODRIVER=x11"),
                        String::from("SDL_RENDER_DRIVER=software"),
                        String::from("BO_XBRIDGE_NOM=RustRover"),
                        String::from("BO_XBRIDGE_CMD=/usr/lib/jvm/java-25-openjdk/bin/java -Xshare:off -Xmx1g -Djava.awt.headless=false -Dsun.java2d.opengl=false @/rustrover.args"),
                    ];
                    if lance_application_zone_env(&mut wins, home, &mut degats, CHEMIN_XBRIDGE,
                            "RustRover", (w.min(1280) as i32, h.min(900) as i32), &env) {
                        pont_rr = wins.last().and_then(|w| w.app.client()).map(|c| c.pid);
                    }
                }
                sale = true;
            }
            for c in wins.iter_mut().filter_map(|w| w.app.client_mut()) {
                if c.image == CHEMIN_LOGICIELS {
                    c.etat_rustrover(volume_rr::etat(pont_rr.is_some()));
                }
            }
            if clic { None } else { demande_x11 }
        };
        if demande_x11.as_deref() == Some("doom") {
            lance_doom(&mut wins, home, &mut degats);
            sale = true;
        } else if let Some(cmd) = demande_x11 {
            if cmd.starts_with("/usr/bin/") && !cmd.contains("..") && !cmd.contains(' ') {
                let nom = nom_affiche(&cmd);
                let env = [alloc::format!("BO_XBRIDGE_CMD={}", cmd), alloc::format!("BO_XBRIDGE_NOM={}", nom)];
                lance_application_zone_env(&mut wins, home, &mut degats, CHEMIN_XBRIDGE, &nom, (800, 540), &env);
                sale = true;
            } else {
                crate::serial_println!("LOGICIELS_DEMANDE_REFUSEE commande={}", cmd);
            }
        }
        // BOUCHAUD_TACHES_FENETRES_V1 : la liste des fenetres, pour le
        // Gestionnaire de taches (`/proc/bouchaud/fenetres`).
        crate::gui::fenetres_publiees::publie(&wins);

        // BOUCHAUD_NOTES_OUVRIR_V1 : une application a demande d'ouvrir un
        // fichier dans Notes.
        if let Some(chemin) = apps::prends_demande_notes() {
            ouvre_dans_notes(&mut wins, home, &mut degats, &chemin);
            sale = true;
        }
        if let Some(chemin) = apps::prends_demande_native() {
            ouvre_native(&mut wins, home, &mut degats, &chemin);
            sale = true;
        }
        if let Some(chemin) = crate::kernel::native::partage::a_ouvrir() {
            if !ouvre_native(&mut wins, home, &mut degats, &chemin) { crate::kernel::native::partage::renonce(&chemin); }
            sale = true;
        }
        for w in wins.iter_mut() {
            if let Some(client) = w.app.client_mut() { client.recoit_partages(); client.recoit_gestes(); }
        }
        // ---- Animations (BOUCHAUD_ATELIER_EFFETS_V1) ----
        // Registre vide : rien n'est ajoute, la cadence est celle d'avant. Une
        // animation en cours salit sa zone (ancienne et nouvelle position) ; la
        // trame reste soumise a `PERIODE_TRAME_MS` comme toute autre.
        if crate::gui::atelier::effets::tour(
            maintenant,
            |cle| wins.iter().find(|w| w.id.get() == cle && !w.min)
                .map(|w| vers_boite(empreinte_fenetre(w))),
            |b| degats.ajoute(Origine::Fenetre, depuis_boite(b)),
        ) {
            sale = true;
        }

        // ---- Fond vivant ----
        // Le champ n'avance que si son fond est visible ; sinon il se fige la
        // ou il est, sans echeance.
        let panneau = if menu_open { Some(empreinte_menu()) } else { centre_ouvert.then(empreinte_centre) };
        let fond_actif = fond_voulu
            && crate::gui::atelier::reglages::animations() == crate::gui::atelier::animations::Mode::Normal
            && !fb::userland_owns_display()
            && fond_visible(&wins, panneau, &mut fond_zones, &mut fond_n);
        if fond_voulu && crate::gui::atelier::fond_frame::tour(maintenant, (fb::width(), fb::height()), fond_actif) {
            degats.ajoute(Origine::Fenetre, Rect::neuf(0, 0, fb::width() as u32, fb::height() as u32));
            sale = true;
        }
        if fond_actif {
            // Seulement quand la trame part a ce tour-ci : un champ avance
            // sans etre peint laisserait deux moments du fond a l'ecran.
            // Qu'autre chose la fasse partir n'y change rien : l'exclure
            // figeait le fond tant que la souris bougeait.
            if cadence.due(maintenant_ns)
                && crate::gui::atelier::fond::anime(maintenant_ns, (mxu, myu), fond_cout_ns,
                    (source_cadence == "dcn-otg").then_some(cadence.periode_ns())) {
                sale = true;
            } else {
                fond_n = 0;
            }
        } else {
            fond_n = 0;
        }
        let fond_avance = fond_actif.then_some(fond_n != 0);

        // ---- Rendu ----
        // L'horloge est la SEULE animation permanente du bureau : elle change
        // sans que rien puisse l'annoncer. Voir `politique::PERIODE_HORLOGE_MS`.
        // On note si le degat de ce tour ne vient QUE d'elle, pour que la mesure
        // d'inactivite puisse distinguer « le bureau dort » de « le bureau se
        // reveille pour rien ».
        let mut horloge_seule = false;
        // Ce qui change a la SECONDE : le compteur de trames (diagnostic) et les
        // fenetres qui montrent des statistiques vivantes. Sans cela, la barre
        // (HH:MM, lien) ne change qu'a la minute ou quand le lien change.
        let besoin_seconde = crate::gui::atelier::reglages::diagnostic();
        if besoin_seconde && periode_horloge != PERIODE_HORLOGE_MS {
            periode_horloge = PERIODE_HORLOGE_MS;
        }
        if maintenant.wrapping_sub(derniere_horloge) >= periode_horloge {
            derniere_horloge = maintenant;
            let dt = crate::arch::x86_64::rtc::maintenant_lisse();
            let lien = widgets::etat_reseau();
            let signature = (dt.minute, dt.hour, lien as u8,
                crate::net::qualite_lien().vitesse_mbps as u32);
            let change = besoin_seconde || signature != signature_horloge;
            let minute_change = (signature.0, signature.1) != (signature_horloge.0, signature_horloge.1);
            signature_horloge = signature;
            periode_horloge = if besoin_seconde {
                PERIODE_HORLOGE_MS
            } else {
                // Reveil au plus tard a la minute pleine, sinon controle du lien.
                let avant_minute = (60u64.saturating_sub(dt.second as u64)) * 1000 + 50;
                avant_minute.clamp(PERIODE_HORLOGE_MS, politique::PERIODE_LIEN_MS)
            };
            // Seulement si une valeur affichee a change : une machine au repos
            // ne se repeint pas.
            if widgets::releve_occupation() && window::dock_visible() {
                use crate::gui::atelier::ilots::Ilot;
                for i in [Ilot::Processeur, Ilot::Memoire] {
                    degats.ajoute(Origine::BarreHaute, empreinte_ilot(&window::ilot(i)));
                }
                sale = true;
            }
            if change {
                horloge_seule = !sale;
                sale = true;
                if minute_change {
                    let (wx, wy, ww, wh) = widgets::widget_rect();
                    degats.ajoute(Origine::Icone, Rect::neuf(wx as i32, wy as i32, ww as u32, wh as u32));
                }
                // BOUCHAUD_GUI_TOPBAR_DAMAGE_V1 : la barre du HAUT. Voir
                // `barre_haute_rect`. La barre du bas n'a rien qui bouge tout seul.
                for (rect, cible) in transition::tic_horloge(fb::width() as u32, fb::height() as u32).iter() {
                    degats.ajoute(origine_de(cible), rect);
                }
            }
            // BOUCHAUD_ATELIER_VERSION_V1 : releve relu au plus toutes les
            // 5 s, repeint seulement s'il a change (aucune boucle en plus).
            if widgets::version_a_change(maintenant) {
                degats.ajoute(Origine::BarreTaches, depuis_widget(widgets::indicateur_version()));
                if centre_ouvert {
                    degats.ajoute(Origine::Menu, empreinte_centre());
                }
            }
        }
        let (bulles_changent, date_bulles) = crate::gui::notifications::avance(maintenant);
        if bulles_changent {
            degats.ajoute(Origine::BarreHaute, zone_notifications());
            sale = true;
        }
        crate::gui::choix::regle_actif(fenetre_active(&wins).and_then(|i| wins[i].app.client()).map_or(0, |c| c.pid));
        let (question_change, date_question) = crate::gui::question::avance(maintenant);
        if question_change {
            degats.ajoute(Origine::BarreHaute, zone_question());
            sale = true;
        }
        // BOUCHAUD_CLE_USB_V1 : monter, ecrire, ejecter -- dans son propre fil.
        let date_cles = crate::fs::cle_usb::tour().map(|dans| maintenant + dans);
        // BOUCHAUD_PLEIN_ECRAN_V1 : une barre apparait ou disparait.
        let (haut_change, dock_change) = window::regle_barres(&wins, menu_open || centre_ouvert, my);
        if haut_change { degats.ajoute(Origine::BarreHaute, barre_haute_rect()); }
        if dock_change {
            crate::gui::atelier::effets::barre_bouge(!window::dock_visible(), vers_boite(zone_barre()));
        }
        if dock_change { degats.ajoute(Origine::BarreTaches, barre_taches_rect()); }
        sale |= haut_change || dock_change;
        if sale && !cadence.due(maintenant_ns) {
            reveil::note_trame_differee();
            trame_differee = true;
        }
        if sale && cadence.due(maintenant_ns) {
            // BOUCHAUD_GUI_DAMAGE_REGION_V2
            //
            // Une trame peut maintenant porter plusieurs rectangles eloignes.
            // Pour chaque rectangle, le MEME clip borne le dessin et la copie :
            // aucun pixel de backbuffer perime ne peut etre presente.
            // BOUCHAUD_GUI_CURSEUR_ADAPTATIF_V1
            //
            // Derniere regle avant de composer, et elle doit l'etre : le
            // curseur choisit sa couleur d'apres le pixel sous son point chaud.
            // Tout degat qui repeint ce pixel change donc la fleche ENTIERE, y
            // compris les parties qu'il ne couvre pas. On l'ajoute une fois que
            // les degats de ce tour sont connus, jamais avant.
            if !CURSEUR_MATERIEL.load(core::sync::atomic::Ordering::Relaxed) {
                let recoloration = transition::recoloration_curseur(degats.regions(), (mx, my));
                for (rect, cible) in recoloration.iter() {
                    degats.ajoute(origine_de(cible), rect);
                }
            }

            // BOUCHAUD_RENDU_SUIVI_V1 : le Dock et son infobulle suivent le
            // pointeur. Ce qui va etre peint est compare a ce qui l'a ete.
            {
                let (etat, emp) = widgets::etat_dock(&wins, menu_open, mx, my);
                suivi_dock.observe(Origine::BarreTaches, Some((etat, depuis_boite(emp))), &mut degats);
                let bulle = (!menu_open && !centre_ouvert)
                    .then(|| widgets::infobulle_dock(&wins, mx, my))
                    .flatten()
                    .map(|(_, b)| {
                        let r = depuis_boite(b);
                        (crate::gui::degats::mele(r.x as u64, r.largeur as i64),
                            disposition::empreinte_fenetre_peinte(r))
                    });
                suivi_infobulle.observe(Origine::BarreTaches, bulle, &mut degats);
            }

            // Le verre floute ce qu'il y a dessous : un degat qui le touche le
            // recompose en entier (voir `Degats::etend_aux`).
            {
                let (l, b) = window::ancre_centre();
                let mut zones = [Rect::default(); 5];
                if window::barre_haute_visible() { zones[0] = depuis_boite(window::ilots().cadre()); }
                if window::dock_visible() {
                    zones[1] = depuis_boite(window::agencement_dock(&wins, mx, my).cadre);
                }
                if !centre_ouvert {
                    let (wx, wy, ww, wh) = widgets::widget_rect();
                    if ww != 0 { zones[4] = Rect::neuf(wx as i32 + 10, wy as i32 + 2, ww as u32 - 20, wh as u32 - 20); }
                }
                if menu_open { zones[2] = depuis_widget(menu_rect()); }
                if centre_ouvert { zones[3] = depuis_boite(crate::gui::atelier::centre::cadre(l,b)); }
                degats.etend_aux(&zones);
            }
            if matches!(GUI_RENDER_DIAGNOSTIC_MODE, 1 | 3) { degats.tout(); }
            if !degats.vide() || trame_gpu_due || fond_n != 0 {
                trame_gpu_due = false;
                cadence.note_trame(maintenant_ns, core::mem::take(&mut trame_differee));
                crate::gui::frame_clock::note_cadence(cadence.periode_ns(), cadence.bilan());
                crate::kernel::timer::frame_start();
                crate::gui::degats::note_trame(&degats);

                // BOUCHAUD_GUI_SCENE_CULLING_V1
                //
                // Le plan est construit UNE fois par trame, pas une fois par
                // rectangle : ses bornes ne dependent pas du rectangle.
                let t_trame = crate::kernel::timer::monotonic_ns();
                profil_trames::debut_trame();
                crate::gui::atelier::effets::debut_trame(maintenant);
                plan_de_scene(&wins, menu_open, centre_ouvert, (mxu, myu), &mut calques);
                // BOUCHAUD_GPU_COMPOSITION_V2 : quelles fenetres le GPU pose.
                // Une fenetre qui QUITTE le GPU est repeinte par le processeur
                // (la memoire du scanout ne contient pas son contenu).
                let plan_gpu = crate::gui::composition::planifie_si(fb::trame_possible(), &wins, &calques,
                    crate::drivers::composition_gpu::R::neuf(0, 0, fb::width() as i32, fb::height() as i32));
                for ancienne in plan_gpu_precedent.fenetres.iter().flatten() {
                    if plan_gpu.de(ancienne.id).is_none() {
                        if let Some(w) = wins.iter().find(|w| w.id.get() == ancienne.id) {
                            degats.ajoute(Origine::Client, window::zone_utile(w));
                        }
                    }
                }
                crate::gui::composition::quittes(&plan_gpu_precedent, &plan_gpu,
                    |z| degats.ajoute(Origine::Client, z));
                // Le fond que le GPU ne peint plus : l'image du bureau ne l'a pas.
                let fond_avant = fond_gpu;
                fond_gpu.1 = crate::gui::atelier::fond::confie_au_gpu(
                    calques.iter().filter(|c| !matches!(c.element, Element::Fond | Element::Widget)).map(en_r),
                    calques.iter().find(|c| c.element == Element::Widget).map(en_r), &mut fond_gpu.0, fond_n != 0);
                for z in &fond_avant.0[..fond_avant.1] {
                    let mut reste = [crate::drivers::composition_gpu::R::default(); 64];
                    let n = crate::drivers::composition_gpu::soustrait(*z, &fond_gpu.0[..fond_gpu.1], &mut reste)
                        .unwrap_or_else(|| { reste[0] = *z; 1 });
                    reste[..n].iter().for_each(|m| degats.ajoute(Origine::Fenetre,
                        Rect::neuf(m.x, m.y, m.l as u32, m.h as u32)));
                }
                let fond_cpu = reste_du_fond(&fond_zones[..fond_n], &fond_gpu.0[..fond_gpu.1]);
                crate::gui::composition::publie(&plan_gpu);
                crate::gui::composition::en_trame(true);
                // BOUCHAUD_VIRTIO_GPU_TRAME_V1 (P10+.3b) : sous `gpu-trame on`,
                // les regions de la trame partent d'un bloc a `fin_trame`.
                let mut t_fond = crate::kernel::timer::monotonic_ns();
                let nombre_degats = degats.regions().len();
                crate::net::diag_distant::VUE.debut_trame();
                fb::debut_trame();
                for (rang, region) in degats.regions().iter().chain(&fond_cpu).copied().enumerate() {
                    if rang == nombre_degats {
                        t_fond = crate::kernel::timer::monotonic_ns();
                    }
                    let present = proto_rect_ecran(region);
                    if present.vide() {
                        continue;
                    }

                    fb::set_clip(
                        present.x as usize, present.y as usize,
                        present.largeur as usize, present.hauteur as usize,
                    );

                    // Deux regles, dans cet ordre : on part du premier calque
                    // opaque qui recouvre entierement la zone -- tout ce qui est
                    // dessous est invisible --, puis on ecarte ceux qui ne la
                    // touchent pas.
                    let debut = if matches!(GUI_RENDER_DIAGNOSTIC_MODE, 2 | 3) {
                        0
                    } else { scene::premier_calque(&calques, &present) };
                    let mut dessines = 0usize;
                    for calque in &calques[debut..] {
                        if !scene::doit_dessiner(calque, &present) {
                            continue;
                        }
                        let t_calque = crate::kernel::timer::monotonic_ns();
                        let px_calque = fb::pixels_dessines();
                        if calque.element == Element::Fond && !matches!(GUI_RENDER_DIAGNOSTIC_MODE, 2 | 3)
                            && present.largeur as u64 * present.hauteur as u64 >= 65536 {
                            fond_decoupe(&calques,present);
                        } else {
                            dessine_calque(calque, &wins, menu_open, centre_ouvert, (mxu, myu), mx, my);
                        }
                        if derniere_trame != 0 {
                            profil_trames::note(calque.element,
                                crate::kernel::timer::monotonic_ns().saturating_sub(t_calque),
                                fb::pixels_dessines().saturating_sub(px_calque));
                        }
                        dessines += 1;
                    }
                    reveil::note_culling(calques.len(), debut, dessines);
                    fb::reset_clip();

                    let t_present = crate::kernel::timer::monotonic_ns();
                    fb::present_rect(
                        present.x as usize, present.y as usize,
                        present.largeur as usize, present.hauteur as usize,
                    );
                    if derniere_trame != 0 {
                        profil_trames::note_presentation(
                            crate::kernel::timer::monotonic_ns().saturating_sub(t_present),
                            present.largeur as u64 * present.hauteur as u64);
                    }
                    crate::gui::degats::note_presentation(present);
                }
                if fond_n != 0 {
                    // Meme trame, sans un pixel du processeur.
                    for z in &fond_gpu.0[..fond_gpu.1] {
                        fb::present_rect(z.x as usize, z.y as usize, z.l as usize, z.h as usize);
                    }
                    fond_cout_ns = crate::kernel::timer::monotonic_ns().saturating_sub(t_fond);
                    fond_n = 0;
                }
                if let Some(banc) = banc_rendu.as_mut() {
                    banc.controle(
                        || {
                            for calque in &calques {
                                dessine_calque(calque, &wins, menu_open, centre_ouvert, (mxu, myu), mx, my);
                            }
                        },
                        || {
                            let dt = crate::arch::x86_64::rtc::maintenant_lisse();
                            (dt.minute, dt.hour) == (signature_horloge.0, signature_horloge.1)
                        },
                    );
                }
                let t_presentation = crate::kernel::timer::monotonic_ns();
                repli_cpu_du = ferme_trame(&mut wins, plan_gpu, &mut plan_gpu_precedent, &mut degats,
                    &mut trame_gpu_due);
                crate::gui::composition::en_trame(false);
                crate::net::diag_distant::VUE.fin_trame();
                crate::gui::atelier::effets::fin_trame();
                {
                    let fin = crate::kernel::timer::monotonic_ns();
                    crate::gui::composition::note_trame(
                        t_presentation.saturating_sub(t_trame), fin.saturating_sub(t_presentation),
                        (!repli_cpu_du).then(|| plan_gpu_precedent.nombre() != 0));
                }

                if source_cadence == "dcn-otg" {
                    crate::gui::frame_clock::presentation_dcn();
                    if let Some(front) = crate::drivers::dcn_cadence::front_recent(cadence.periode_ns()) {
                        cadence.recale(front);
                    }
                }
                crate::kernel::timer::mark_frame();
                ressenti.trame(maintenant_ns, crate::kernel::timer::monotonic_ns(), cadence.periode_ns(),
                    fond_avance, mouvement_ns.take());
                profil_trames::ouverture_presentee();
                if derniere_trame != 0 {
                    profil_trames::fin_trame(crate::kernel::timer::monotonic_ns().saturating_sub(t_trame),
                        cadence.periode_ns(), cadence.bilan().creneaux_manques);
                }
                reveil::note_trame(horloge_seule);
                if wins.iter().any(|w| matches!(&w.app, App::Navigateur { .. })) {
                    temoin_composition(pompe_t_ms);
                }
            }

            // LE DEMARRAGE NE S'ARRETE PAS AU BUREAU.
            //
            // L'ecran de demarrage se ferme a `bureau`, parce qu'y laisser une
            // barre de progression la repeindrait par-dessus les fenetres.
            // Mais l'attente de l'utilisateur, elle, continue : la premiere
            // trame, puis le demarrage du navigateur cinq cents millisecondes
            // plus tard. Sans marqueur, ce temps-la n'appartenait a aucune
            // etape et « le demarrage est trop long » restait sans adresse.
            //
            // `point` n'ecrit plus a l'ecran une fois l'ecran ferme ; il ne
            // fait que poser la ligne `BOUCHAUD_BOOT_POINT` avec son
            // `delta_ms`. La chronologie va donc jusqu'au navigateur.
            if derniere_trame == 0 {
                crate::platform::pc::ecran_faute::point("bureau-premiere-trame");
                BUREAU_OUVERT.store(true, core::sync::atomic::Ordering::Release);
                journalise_demarrer(window::fenetres_autres(&wins).count());
            }
            derniere_trame = maintenant;
            sale = false;
            degats.efface();
            if core::mem::take(&mut repli_cpu_du) {
                // Revue de la PR #287 : sans cela, l'ecran entier promis au
                // CPU apres le refus du GPU etait efface ici, avant d'etre
                // peint ; un client immobile restait perime.
                degats.tout();
                sale = true;
            }
        }

        if let Some(r) = ressenti.passe(maintenant_ns, cadence.periode_ns(), fond_actif) {
            crate::gui::ressenti::publie(&r);
            if r.gestes != 0 || r.indice < 95 {
                crate::serial_println!("[RESSENTI] indice={} cause={} gestes={} trames={} avances={} trou_us={} main_us={} main_max_us={}",
                    r.indice, r.cause.nom(), r.gestes, r.trames, r.avances, r.trou_us, r.main_us, r.main_max_us);
            }
        }
        {
            let n = crate::drivers::mouse::mouvements();
            ressenti.gestes((n - core::mem::replace(&mut mouvements_vus, n)) as u32);
        }

        if maintenant.wrapping_sub(dernier_releve) >= PERIODE_RELEVE_MS {
            let periode = if dernier_releve == 0 {
                PERIODE_RELEVE_MS
            } else {
                maintenant.wrapping_sub(dernier_releve)
            };
            dernier_releve = maintenant;
            releve_charge(&mut wins, periode);
        }

        // BOUCHAUD_GUI_CHAINE_ENTREE_LFB_V1
        //
        // Une seule ligne par episode, et seulement quand la chaine est
        // reellement rompue. Voir `gui::chaine` pour pourquoi ce n'est ni une
        // trace par mouvement ni un simple « le bureau ne repond plus ».
        match veilleur.examine(maintenant, reveil::chaine(), politique::DELAI_VEILLE_MS) {
            Verdict::Rupture(maillon) => {
                let (demandes, copies, pixels, userland, tampon, lfb, vide, ns) =
                    fb::trace_present();
                let (px, py, pw, ph) = fb::dernier_present_rect();
                crate::serial_println!(
                    "[GUI-CHAIN] BROKEN at={} hint=\"{}\" \
                     kernel_alive=1 wm_heartbeat={} loops={} \
                     input_events={} damages={} frames_composed={} \
                     present_calls={} lfb_copies={} lfb_pixels={} \
                     backbuffer_generation={} \
                     refused_userland={} refused_backbuffer={} refused_lfb={} \
                     refused_empty_rect={} last_present_rect={},{},{},{} \
                     last_present_ns={} now_ns={}",
                    maillon.nom(), maillon.piste(),
                    task::wm_heartbeat(), reveil::tours(),
                    reveil::entrees(), crate::gui::degats::total_degats(),
                    reveil::trames_composees(),
                    demandes, copies, pixels,
                    fb::pixels_dessines(),
                    userland, tampon, lfb, vide,
                    px, py, pw, ph, ns,
                    crate::kernel::timer::monotonic_ns(),
                );
            }
            Verdict::Retabli(maillon) => {
                crate::serial_println!(
                    "[GUI-CHAIN] RECOVERED at={} lfb_copies={}",
                    maillon.nom(),
                    fb::lfb_present_generation(),
                );
            }
            Verdict::Rien => {}
        }

        task::nettoie_zombies();

        // BOUCHAUD_GUI_EVENT_DRIVEN_V1
        //
        // CE QUI A CHANGE, ET POURQUOI CE N'EST PAS UN SLEEP PLUS LONG
        // -----------------------------------------------------------
        // Avant : `sleep_ticks(4 ou 16)`. Le bureau se reveillait entre quinze
        // et soixante fois par seconde pour CONSTATER qu'il n'y avait rien a
        // faire. Allonger ce delai n'aurait rien change au fond : c'est encore
        // du polling, seulement plus lent -- et cela aurait ajoute de la
        // latence a la premiere frappe.
        //
        // Maintenant : le bureau dort jusqu'a ce qu'un producteur signale, ou
        // jusqu'a la prochaine echeance REELLE. Sans horloge affichee, sans
        // client muet et sans degat en attente, `prochaine_echeance` rend
        // `None` et le sommeil n'a pas de fin.
        //
        // L'echeance du releve de charge existe toujours : elle n'affiche rien,
        // elle ecrit dans le journal, et c'est elle qui garantit qu'on ne perd
        // jamais totalement la trace d'un bureau endormi.
        let etat = politique::Etat {
            maintenant_ms: maintenant,
            // BOUCHAUD_ATELIER_EFFETS_V1 : une animation en cours EST une trame
            // due, meme si celle-ci vient d'etre composee. Sans cela, le bureau
            // dormait jusqu'au prochain evenement et une ouverture ne montrait
            // qu'une image. Registre vide : `sale` seul, comme avant.
            // BOUCHAUD_ATELIER_CADENCE_PHASE_V1 : l'echeance de trame vient
            // de `cadence`, en nanosecondes ; la politique garde les autres.
            sale: false,
            client_muet_visible,
            horloge_visible: true,
            derniere_trame_ms: derniere_trame,
            derniere_horloge_ms: derniere_horloge,
            periode_horloge_ms: periode_horloge,
            dernier_releve_ms: dernier_releve,
            dernier_aveugle_ms: dernier_aveugle,
            derniere_entree_ms: derniere_entree,
            jauge_visible,
            derniere_jauge_ms: derniere_jauge,
        };

        // Pas de traitement particulier du glisser. Il serait tentant de
        // reboucler sans dormir tant que le bouton est enfonce -- « la fenetre
        // doit suivre le curseur ». Ce serait une attente active : sans paquet
        // PS/2, le curseur n'a pas bouge, et il n'y a donc rien a suivre. Le
        // moindre mouvement produit un paquet, donc un signal, donc un reveil.
        // BOUCHAUD_CLIC_PERDU_V1 : un appui rejoue se relache au tour suivant,
        // tout de suite, sans attendre un autre evenement.
        if appui_rejoue || droit_rejoue {
            continue;
        }
        let autres_ns = politique::avec_scrutation_usb(
            politique::prochaine_echeance(&etat), maintenant,
            crate::drivers::xhci_active::fil_hid_actif(),
            crate::drivers::xhci_active::hid_polling(),
            crate::drivers::xhci_active::surveille_branchements(),
        ).map(|date| date.saturating_mul(1_000_000));
        // BOUCHAUD_DCN_MODE_V1 : changement de mode, confirmation ou retour,
        // hors trame. La cadence suit la nouvelle frequence MESUREE.
        if crate::drivers::dcn_mode::sert(maintenant_ns) && source_cadence != "BO_ATELIER_HZ" {
            crate::drivers::dcn_cadence::oublie();
            crate::drivers::dcn_cadence::amorce();
            source_cadence = "defaut";
            degats.tout();
            sale = true;
        }
        // BOUCHAUD_DCN_CADENCE_V1 : second repere, une fois, au repos (jamais
        // pendant une trame due) : la cadence prend la frequence de l'ecran.
        if !sale && source_cadence == "defaut" {
            if let Some(mhz) = crate::drivers::dcn_cadence::mesure_si_prete(maintenant_ns) {
                let (min, max) = (crate::gui::cadence::HZ_MIN as u64 * 1000,
                    crate::gui::cadence::HZ_MAX as u64 * 1000);
                if (min..=max).contains(&mhz) {
                    cadence.regle_periode(crate::gui::cadence::periode_ns_mhz(mhz));
                    cadence.synchronise(crate::drivers::dcn_cadence::dernier_front_ns(),
                        crate::kernel::timer::monotonic_ns());
                    source_cadence = "dcn-otg";
                    crate::gui::frame_clock::note_cadence(cadence.periode_ns(), cadence.bilan());
                    crate::serial_println!(
                        "BOUCHAUD_ATELIER_CADENCE_PHASE_V1 periode_ns={} source={} ecran_hz={}.{:03}",
                        cadence.periode_ns(), source_cadence, mhz / 1000, mhz % 1000,
                    );
                }
            }
        }
        // Une trame due (degat en attente ou animation) se reveille sur son
        // creneau exact ; due maintenant : reboucler.
        let trame_ns = (sale || crate::gui::atelier::effets::actif())
            .then(|| cadence.echeance_ns(crate::kernel::timer::monotonic_ns()).unwrap_or(0))
            .or_else(|| fond_actif.then(|| crate::gui::atelier::fond::prochaine_anime_ns()
                .max(cadence.echeance_ns(crate::kernel::timer::monotonic_ns()).unwrap_or(0))));
        let echeance = match (autres_ns, trame_ns) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let echeance = [echeance, crate::drivers::dcn_mode::echeance_ns(), crate::gui::composition::vue_echeance_ns(),
            date_bulles.map(|ms| ms * 1_000_000), date_question.map(|ms| ms * 1_000_000), date_cles.map(|ms| ms * 1_000_000)].into_iter().flatten().min();
        match echeance {
            // Echeance deja atteinte : reboucler tout de suite plutot que de
            // payer deux changements de contexte pour un sommeil nul.
            Some(echeance_ns) if echeance_ns <= crate::kernel::timer::monotonic_ns() => {}
            Some(echeance_ns) => {
                let cpu = crate::arch::x86_64::smp::cpu_index();
                let fin=INTERFACE.attends(billet, echeance_ns);
                if source_cadence=="dcn-otg" { crate::gui::frame_clock::reveil_dcn(cpu,echeance_ns,fin); }
            }
            None => {
                // Rien ne changera tout seul : le sommeil n'a pas de fin, seul
                // un signal en sortira.
                //
                // CE CHEMIN N'EST PAS ATTEINT AUJOURD'HUI, et il faut le dire :
                // `horloge_visible` vaut toujours `true` ci-dessus, parce que la
                // barre des taches est toujours affichee. L'architecture le
                // permet, la configuration actuelle non.
                //
                // Deux choses devront changer avant : une barre des taches
                // masquable, et un chien de garde (`task::watchdog_from_timer`)
                // qui sache distinguer un bureau VOLONTAIREMENT endormi d'un
                // bureau bloque -- il crie aujourd'hui apres deux secondes sans
                // battement. Le compteur est la pour que le jour ou ce chemin
                // s'ouvre, on le voie.
                reveil::note_sommeil_sans_fin();
                let _ = INTERFACE.attends(billet, u64::MAX);
            }
        }
    }

    crate::gui::power_screen::bureau_peint(false);
    ferme_tous_les_clients(&mut wins);
    crate::gui::atelier::effets::oublie_tout();
    fb::leave();
    crate::serial_println!("[gui] window manager ferme");
}

fn en_r(c: &Calque) -> crate::drivers::composition_gpu::R {
    let b = c.bornes_dessin;
    crate::drivers::composition_gpu::R::neuf(b.x, b.y, b.largeur as i32, b.hauteur as i32)
}

/// `zones` moins ce que le GPU peint : la part du processeur.
fn reste_du_fond(zones: &[Rect], gpu: &[crate::drivers::composition_gpu::R]) -> Vec<Rect> {
    use crate::drivers::composition_gpu::{soustrait, R};
    let mut parts = Vec::with_capacity(zones.len() + 8);
    for z in zones {
        let mut reste = [R::default(); 64];
        let base = R::neuf(z.x, z.y, z.largeur as i32, z.hauteur as i32);
        match soustrait(base, gpu, &mut reste) {
            Some(n) => parts.extend(reste[..n].iter().map(|m| Rect::neuf(m.x, m.y, m.l as u32, m.h as u32))),
            None => parts.push(*z),
        }
    }
    parts
}

/// Les morceaux du fond vivant a repeindre : sa bande mobile moins les
/// fenetres, et les widgets et le panneau ouvert entiers (leur verre floute ce
/// qu'il couvre).
fn fond_visible(wins: &[Win], panneau: Option<Rect>, zones: &mut [Rect; fond_anime::ZONES_MAX + 2], n: &mut usize) -> bool {
    let coins = |r: Rect| (r.x, r.y, r.x + r.largeur as i32, r.y + r.hauteur as i32);
    let (l, h) = (fb::width() as i32, fb::height() as i32);
    // La scene bouge jusqu'aux bords, sous la barre et le Dock compris ; la soie
    // est immobile dans ses marges.
    let bande = if crate::gui::atelier::fond_frame::active() { (0, 0, l, h) } else {
        (0, fond_anime::MARGE_HAUT as i32, l, h - fond_anime::MARGE_BAS as i32)
    };
    let (wx, wy, ww, wh) = widgets::widget_rect();
    let widget = Rect::neuf(wx as i32, wy as i32, ww as u32, wh as u32);
    let fenetres = || wins.iter().filter(|w| !w.min)
        .map(|w| coins(proto_from_window_rect(render_geometry(w).opaque)));
    *n = 0;
    let Some((morceaux, combien)) = fond_anime::visibles(bande, fenetres().chain([coins(widget)]).chain(panneau.map(coins))) else {
        return false;
    };
    crate::gui::atelier::fond_frame::regle_ecart(fond_anime::ecart_ms(&morceaux[..combien], l as i64 * h as i64));
    for m in &morceaux[..combien] {
        zones[*n] = Rect::neuf(m.0, m.1, (m.2 - m.0) as u32, (m.3 - m.1) as u32);
        *n += 1;
    }
    if fond_anime::visibles(coins(widget), fenetres().chain(panneau.map(coins))).is_none_or(|(_, v)| v != 0) {
        zones[*n] = widget;
        *n += 1;
    }
    if let Some(p) = panneau {
        zones[*n] = p;
        *n += 1;
    }
    *n != 0
}

/// Les programmes derriere les fenetres ouvertes.
fn clients_ouverts(wins: &[Win]) -> Vec<u32> { wins.iter().filter_map(|w| w.app.client()).map(|c| c.pid).collect() }

/// Ecrit dans le journal qui consomme le processeur et la memoire.
///
/// Un gestionnaire des taches tient dans une ligne : le nom, le pid, la part de
/// processeur sur la periode et la taille de l'espace d'adressage. Le
/// Le denominateur est le temps mur du timer. L'idle n'est donc plus
/// redistribue artificiellement aux processus : la somme peut etre inferieure
/// a 100 %, ce qui represente du vrai idle ou du travail noyau.
fn releve_charge(wins: &mut Vec<Win>, periode_ms: u64) {
    // BOUCHAUD_SMP_NG2_LOAD_LOG_V1
    task::log_smp_load();
    // BOUCHAUD_GPU_COMPOSITION_V2 : ce que le GPU a compose, ce que le
    // processeur a encore recopie des clients.
    let trames_clients: u64 = wins.iter().filter_map(|w| w.app.client()).map(|c| c.trames).sum();
    crate::gui::composition::releve(periode_ms, trames_clients);

    // BOUCHAUD_UX_KEY_DAMAGE_V1 : la preuve que la frappe ne repeint plus le
    // bureau. Taper du texte dans une page doit faire monter `vers_client`
    // seul ; `plein_ecran` ne bouge que sur une fermeture de fenetre ou de
    // menu. Une ligne par releve, pas une par touche.
    let (touches_client, touches_bureau, degats_pleins) = stats_entree();
    crate::serial_println!(
        "[GUI-INPUT] touches_client={} touches_bureau={} degats_plein_ecran={}",
        touches_client, touches_bureau, degats_pleins,
    );

    // BOUCHAUD_GUI_DAMAGE_ORIGIN_V1 : d'ou viennent les degats, et ce que la
    // composition finit par copier. Une ligne par releve, jamais par evenement.
    let (par_origine, trames, pixels) = crate::gui::degats::stats_degats();
    let (rects, demandes, boite_gate0, fusions, debordements) =
        crate::gui::degats::stats_regions();
    let evites = boite_gate0.saturating_sub(pixels);
    crate::serial_println!(
        "[GUI-DAMAGE] full={} window={} cursor={} client={} taskbar={} menu={} icon={} topbar={} presents={} rects={} presented_pixels={} requested_pixels={} gate0_bbox_pixels={} saved_pixels={} merges={} overflows={} drawn_pixels={} text_pixels={}",
        par_origine[0], par_origine[1], par_origine[2], par_origine[3],
        par_origine[4], par_origine[5], par_origine[6], par_origine[7],
        trames, rects, pixels,
        demandes, boite_gate0, evites, fusions, debordements, fb::pixels_dessines(),
        // BOUCHAUD_GFX_TEXTE_SEGMENT_V1 : la depense qui n'apparaissait nulle
        // part. `blend_rgb` ne comptait rien, donc le rendu du texte etait le
        // seul chemin de dessin invisible aux metriques -- et c'est celui que
        // le compositeur repayait a CHAQUE rectangle de degat.
        fb::pixels_texte(),
    );
    // BOUCHAUD_GFX_PRESENT_TRACE_V1
    //
    // Le dernier maillon, sans lequel tout le reste ment. `present_calls` monte
    // meme quand `present_rect` refuse ; seul `lfb_copies` prouve que des pixels
    // ont atteint l'ecran. Si `present_calls` avance et `lfb_copies` non, le
    // motif de refus est dans les quatre compteurs suivants.
    let (demandes, copies, pixels_lfb, userland, tampon, lfb, vide, dernier_ns) =
        fb::trace_present();
    let (px, py, pw, ph) = fb::dernier_present_rect();
    let maintenant_ns = crate::kernel::timer::monotonic_ns();
    crate::serial_println!(
        "[GUI-PRESENT] debit_mio_s={} pat_coeurs={}/{} present_calls={} lfb_copies={} lfb_pixels={} \
         backbuffer_generation={} refused_userland={} refused_backbuffer={} \
         refused_lfb={} refused_empty_rect={} last_present_rect={},{},{},{} \
         last_present_ns={} since_last_present_ms={}",
        // LE DEBIT, qui dit si le framebuffer est combinable ou non.
        crate::drivers::gfx::debit_framebuffer_mio_s(),
        // ET LE COMPTE DE COEURS, qui dit s'il l'est POUR TOUS.
        //
        // La PAT est par coeur. Un coeur oublie verrait la meme page non
        // cachable la ou les autres la voient combinable -- et le manuel
        // declare INDEFINI le melange de types memoire pour une meme page.
        // Le compte etait releve avant le demarrage des coeurs secondaires,
        // donc il ne prouvait rien.
        crate::arch::x86_64::pat::coeurs_configures(),
        crate::arch::x86_64::smp::schedulable_cpus(),
        demandes, copies, pixels_lfb,
        fb::pixels_dessines(),
        userland, tampon, lfb, vide,
        px, py, pw, ph,
        dernier_ns,
        if dernier_ns == 0 { 0 } else { maintenant_ns.saturating_sub(dernier_ns) / 1_000_000 },
    );

    // BOUCHAUD_VIRTIO_GPU_2D_V1 : quand l'ecran est le scanout virtio-gpu 2D,
    // chaque presentation coute deux commandes au peripherique (transfert +
    // flush). Ce qu'elles coutent se lit ici, au rythme du releve.
    let (presents_ok, presents_echec, pixels_virtio, ns_virtio) =
        crate::drivers::virtio_gpu::compteurs();
    if presents_ok + presents_echec > 0 {
        let (sautes, cedes, non_cedables) = crate::drivers::virtio_gpu::compteurs_verrou();
        // BOUCHAUD_VIRTIO_GPU_IRQ_V1 : l'attente par interruption, au meme rythme.
        let i = crate::drivers::virtio_gpu::compteurs_irq();
        let t = crate::drivers::gfx::compteurs_tampon();
        let tr = crate::drivers::gfx::compteurs_trame();
        crate::serial_println!(
            "[GUI-VIRTIO-GPU] presents_ok={} presents_echec={} pixels_transferes={} ns_total={} us_par_present={} actif={} sautes={} cedes={} non_cedables={} \
             irq_armee={} irq_voulue={} irq={} irq_sans_progres={} dormantes={} sommeils={} reveils_sans_progres={} vus_par_relecture={} echues={} \
             tampon={} octets_copies={} octets_directs={} acces_en_transfert={} trame={} trames={} regions_differees={}",
            presents_ok, presents_echec, pixels_virtio, ns_virtio,
            ns_virtio / presents_ok.max(1) / 1000,
            crate::drivers::virtio_gpu::actif() as u8,
            sautes, cedes, non_cedables,
            i.armee as u8, i.voulue as u8, i.irq, i.irq_sans_progres, i.attentes_dormantes, i.sommeils,
            i.reveils_sans_progres, i.vus_par_relecture, i.echues,
            // BOUCHAUD_VIRTIO_GPU_TAMPONS_V1 (P10+.2b) : la composition et ses copies.
            if t.1 { "direct" } else { "copie" }, t.2, t.3, t.4,
            // BOUCHAUD_VIRTIO_GPU_TRAME_V1 (P10+.3b) : les trames soumises d'un bloc.
            if tr.0 { "on" } else { "off" }, tr.1, tr.2,
        );
    }

    // BOUCHAUD_GUI_EVENT_DRIVEN_V1 : ce que le compositeur a reellement fait,
    // et surtout ce qu'il n'a PAS fait. Une ligne par releve.
    crate::gui::reveil::publie();
    {
        let (succes, echecs) = crate::gui::atelier::matiere::stats_cache_flou();
        crate::serial_println!("[GUI-FLOU] cache_succes={} cache_echecs={}", succes, echecs);
    }

    let (mesures, total) = task::mesure_processus();
    crate::gui::services::observe(&mesures, total);
    // LES INDICATEURS DU REGISTRE, AU MEME RYTHME QUE LE RELEVE EXISTANT.
    //
    // Aucune mesure neuve n'est prise ici : la publication RASSEMBLE sous des
    // identifiants communs des compteurs qui existaient deja, chacun chez son
    // sous-systeme. C'est ce qui permet a la fenetre, a la ligne de commande
    // et a la boite noire de lire le meme chiffre.
    crate::kernel::services::publie_les_indicateurs();
    if total > 0 {
        let mut ligne = String::new();
        let sample_ns = crate::kernel::timer::monotonic_ns();
        for mesure in mesures.iter() {
            if mesure.ticks == 0 && mesure.rss_octets < 1024 * 1024 {
                continue; // rien a dire d'un processus qui n'a rien fait
            }
            if !ligne.is_empty() {
                ligne.push_str(" | ");
            }
            let online = crate::arch::x86_64::smp::schedulable_cpus();
            let mut cpu_map = String::from("[");
            for cpu in 0..online {
                if cpu != 0 { cpu_map.push(','); }
                cpu_map.push_str(&alloc::format!(
                    "{}",
                    mesure.cpu_map_ns[cpu].saturating_mul(100) / total,
                ));
            }
            cpu_map.push(']');
            crate::serial_println!(
                "[PROC-SAMPLE] v=1 t_ns={} pid={} name={} cpu_pct={} cpu_map={} ctx_delta={} mig_delta={} runnable_threads={} threads={} rss={} vss={}",
                sample_ns,
                mesure.pid,
                mesure.nom,
                mesure.ticks.saturating_mul(100) / total,
                cpu_map,
                mesure.context_switches,
                mesure.migrations,
                mesure.runnable_threads,
                mesure.taches,
                mesure.rss_octets,
                mesure.vss_octets,
            );
            ligne.push_str(&alloc::format!(
                "{} pid={} cpu {}% cpu_map={} rss {} Mio vss {} Mio thr={} ctx={} mig={}",
                mesure.nom,
                mesure.pid,
                mesure.ticks * 100 / total,
                cpu_map,
                mesure.rss_octets / (1024 * 1024),
                mesure.vss_octets / (1024 * 1024),
                mesure.taches,
                mesure.context_switches,
                mesure.migrations,
            ));
        }
        if !ligne.is_empty() {
            crate::serial_println!("[ps] {}", ligne);
        }
        crate::kernel::native::activite::journalise_stats();

        // ResourceGroup est une vue d'agrégation, pas une contrainte scheduler.
        // Un groupe multithread/multiprocessus peut utiliser tous les CPU.
        let mut groups: Vec<(u32, String, u64, u64, usize, u64, u64)> = Vec::new();
        for mesure in mesures.iter() {
            if let Some(group) = groups.iter_mut().find(|g| g.0 == mesure.resource_group_id) {
                group.2 = group.2.saturating_add(mesure.ticks);
                group.3 = group.3.saturating_add(mesure.rss_octets);
                group.4 = group.4.saturating_add(1);
                group.5 = group.5.saturating_add(mesure.context_switches);
                group.6 = group.6.saturating_add(mesure.migrations);
            } else {
                groups.push((mesure.resource_group_id, mesure.resource_group_name.clone(),
                    mesure.ticks, mesure.rss_octets, 1, mesure.context_switches, mesure.migrations));
            }
        }
        for (id, name, cpu_ns, rss, processes, ctx, migrations) in groups {
            crate::serial_println!(
                "[APP-SAMPLE] v=1 t_ns={} id={} name={} cpu_pct={} rss={} processes={} ctx_delta={} mig_delta={}",
                sample_ns, id, name, cpu_ns.saturating_mul(100) / total,
                rss, processes, ctx, migrations,
            );
        }
    }


    let sched = task::diagnostic_ordonnanceur();
    crate::serial_println!(
        "[sched] switches={} irq-preempt={} deferred={} wm-age={} ms ready={}/{}",
        sched.switches,
        sched.irq_preemptions,
        sched.deferred_preemptions,
        sched.wm_age_ms,
        sched.ready,
        sched.live
    );
    let clavier = keyboard::stats();
    crate::serial_println!(
        "[kbd] irq={} attente={} perdus={} last={:#04x} status={:#04x} cfg={:#04x} PIC1={:#04x} ACK(F6/F4)={:#04x}/{:#04x}",
        clavier.irq,
        clavier.pending,
        clavier.dropped,
        clavier.last_scancode,
        clavier.controller_status,
        clavier.controller_config,
        clavier.pic_master_mask,
        clavier.ack_defaults,
        clavier.ack_enable
    );

    crate::serial_println!(
        "[USB-HID-V3] xhci={} ports={} devices={} keyboards={} mice={} \
polling={} scrutations_par_s={} replis_en_quarantaine={} repli_tours={} repli_servis={}",
        crate::drivers::xhci_active::is_active() as u8,
        crate::drivers::xhci_active::connected_ports(),
        crate::drivers::xhci_active::usb_devices(),
        crate::drivers::xhci_active::hid_keyboards(),
        crate::drivers::xhci_active::hid_mice(),
        crate::drivers::xhci_active::hid_polling() as u8,
        // LE CHIFFRE QUI A NOMME LE DEFAUT.
        //
        // Il valait 3 sur la machine de reference, et il a fallu extraire
        // l'enregistreur de vol pour le lire. Il se lit maintenant ici.
        crate::drivers::xhci_active::cadence_scrutation(),
        crate::drivers::xhci_active::replis_en_quarantaine(),
        // LE PONT EP0 A SON PROPRE FIL : ces deux chiffres le disent.
        //
        // `repli_tours` doit suivre la milliseconde, et `repli_servis` rester
        // tres en dessous -- un point servi par tour au plus. S'ils se
        // rejoignent, c'est que tous les points sont muets et que le pont
        // porte toute l'entree ; s'ils tombent tous les deux, le fil est mort.
        crate::drivers::xhci_active::repli_ep0_compteurs().0,
        crate::drivers::xhci_active::repli_ep0_compteurs().1,
    );

    // LE CHIEN DE GARDE DES POINTS HID.
    //
    // Le releve du 13 septembre montre une souris qui produit 692 evenements
    // puis se tait pour le reste de la session, sans que rien ne le dise :
    // vu du compteur d'evenements, une souris immobile et une souris morte se
    // ressemblent trait pour trait. Ces quatre nombres les separent.
    // `hors_service` a zero et `reprises` a zero : tout va bien. `reprises`
    // qui monte : un point s'arrete et on le remet en route. `hors_service`
    // non nul : le transport Interrupt-IN d'un peripherique est perdu et
    // c'est le pont EP0 qui le porte.
    let (reprises, reussies, hors_service, evenements_perdus) =
        crate::drivers::xhci_active::chien_de_garde_hid();
    crate::serial_println!(
        "[USB-HID-VEILLE] reprises={} reussies={} hors_service={} evenements_perdus={}",
        reprises, reussies, hors_service, evenements_perdus,
    );

    // UN ETAT PAR POINT DE TERMINAISON.
    //
    // Les compteurs globaux additionnent des points qui n'ont pas le meme
    // sort. Le releve du 15 septembre annonce `keyboards=2 mice=1` et
    // `clavier=0` : deux claviers enumeres, zero touche. Sur le MEME
    // peripherique, le point souris marchait et le point clavier non -- la
    // somme cachait exactement le fait qui nomme le defaut.
    //
    // Lecture : `evenements=0` avec `etat=1` et `deq == attendu` veut dire que
    // le controleur n'a jamais consomme notre TD. Un clavier au repos est dans
    // cet etat legitimement (il NAK tant qu'aucune touche n'est frappee) ;
    // un clavier sur lequel on tape ne devrait pas y rester.
    let (temoins_poses, temoins_refuses) =
        crate::drivers::xhci_active::temoins_clavier();
    crate::serial_println!(
        "[USB-HID-TEMOINS] poses={} refuses={} sondes_ep0_utiles={}",
        temoins_poses,
        temoins_refuses,
        crate::drivers::xhci_active::sondes_ep0_utiles(),
    );
    crate::drivers::xhci_active::pour_chaque_point_hid(|point| {
        crate::serial_println!(
            "[USB-HID-POINT] slot={} dci={} genre={} if={} proto={} mps={} periode_ms={} evenements={} silence_ms={} etat={} deq={:#x} attendu={:#x} quarantaine={} interrupt_casse={} echecs={}",
            point.slot,
            point.dci,
            match point.genre {
                1 => "clavier",
                2 => "souris",
                _ => "autre",
            },
            point.interface,
            point.protocole,
            point.max_paquet,
            point.periode_ms,
            point.evenements,
            point.silence_ms,
            point.etat_contexte,
            point.defilement,
            point.trb_attendu,
            point.en_quarantaine as u8,
            point.interrupt_casse as u8,
            point.echecs_repli,
        );
    });
    if crate::drivers::xhci_active::hid_ready() {
        crate::serial_println!("BOUCHAUD_INPUT_GREEN keyboard=1 mouse=1");
    }

    for w in wins.iter_mut() {
        if let Some(client) = w.app.client_mut() {
            crate::serial_println!("[gui] client {}", client.etat_journal(periode_ms));
            client.remet_compteurs();
        }
    }
}

// --- Clients -----------------------------------------------------------------

/// Indice de la fenetre active (celle du dessus, non minimisee).
fn fenetre_active(wins: &[Win]) -> Option<usize> {
    wins.iter().rposition(|w| !w.min)
}

/// Consulte tous les clients : trames recues, processus morts.
///
/// Rend `true` si l'ecran doit etre recompose.
/// Rend le degat accumule et **si une fenetre a disparu**.
///
/// Les deux ne se deduisent pas l'un de l'autre : un degat peut etre vide
/// alors qu'une fenetre vient de se fermer, et c'est precisement ce cas qui
/// exige que le bureau redessine ce qu'elle couvrait. Rendre un plein ecran
/// ici, comme avant, obligeait l'appelant a le subir sans savoir pourquoi.
/// BOUCHAUD_GUI_COMPOSITION_DATEE_V1
///
/// Le banc de mire (tools/ci/surface_declencheur.py) doit savoir quand l'ECRAN
/// porte une trame du navigateur, pas seulement quand le navigateur l'a remise.
/// `[LB:FRAME] onglet=N seq=N t=T` est ecrit par le navigateur APRES son
/// `FrameReady` ; ce tour-ci a commence a lire les clients a `pompe_t_ms`. Si
/// `pompe_t_ms > T`, le `FrameReady` de N a ete lu par ce tour ou un precedent,
/// et cette composition -- qui recopie tout degat en attente -- a laisse sur le
/// framebuffer la trame N ou une plus recente. Les deux horloges sont la meme :
/// `clock_gettime(CLOCK_MONOTONIC)` rend `timer::monotonic_ns()`.
///
/// Emis seulement quand une fenetre de navigateur existe, et au plus quatre
/// fois par seconde : le temoin n'a pas a dater chaque composition, il suffit
/// qu'une composition posterieure finisse par l'etre. Au-dela de 2048 lignes,
/// une toutes les dix secondes, pour qu'une longue session ne noie pas la
/// console.
fn temoin_composition(pompe_t_ms: u64) {
    // BOUCHAUD_M12_MEGA_V1 : auparavant >2000 lignes par session.
    // Compteur exhaustif, emission 1/10s, sans allocation ni spam serie.
    use core::sync::atomic::{AtomicU64, Ordering};
    static DERNIER_MS: AtomicU64 = AtomicU64::new(0);
    static VUES: AtomicU64 = AtomicU64::new(0);
    static DERNIERE_VUE: AtomicU64 = AtomicU64::new(0);
    let vues = VUES.fetch_add(1, Ordering::Relaxed) + 1;
    let maintenant = crate::kernel::timer::monotonic_ms();
    let dernier = DERNIER_MS.load(Ordering::Relaxed);
    if dernier != 0 && maintenant.saturating_sub(dernier) < 10_000 {
        return;
    }
    DERNIER_MS.store(maintenant, Ordering::Relaxed);
    let precedent = DERNIERE_VUE.swap(vues, Ordering::Relaxed);
    crate::serial_println!(
        "[M12-GUI-COMPOSITION] total={} depuis_dernier={} pompe_t_ms={} fin_t_ms={}",
        vues, vues.saturating_sub(precedent), pompe_t_ms, maintenant,
    );
}

/// BOUCHAUD_GPU_COMPOSITION_V2 : ferme la trame ouverte par `fb::debut_trame`.
/// Avec des fenetres composees par le GPU, la trame part avec elles
/// (`fb::fin_trame_gpu`) ; sinon le chemin d'avant (`fb::fin_trame`). Si le GPU
/// renonce, tout est repeint par le processeur a la trame suivante.
#[inline(never)]
fn ferme_trame(
    wins: &mut [Win],
    plan_gpu: alloc::boxed::Box<crate::gui::composition::Plan>,
    plan_gpu_precedent: &mut alloc::boxed::Box<crate::gui::composition::Plan>,
    degats: &mut Degats,
    trame_gpu_due: &mut bool,
) -> bool {
    if plan_gpu.nombre() == 0 && crate::drivers::amd::bureau::zones().1 == 0 {
        *plan_gpu_precedent = plan_gpu;
        fb::fin_trame();
        return false;
    }
    let mut couches: Vec<crate::drivers::virtio_gpu::CoucheGpu> = Vec::new();
    for f in plan_gpu.fenetres.iter().flatten() {
        let Some(w) = wins.get(f.index) else { continue };
        let Some(c) = w.app.client() else { continue };
        let z = window::zone_utile(w);
        let neuve = plan_gpu_precedent.de(f.id).is_none();
        let d = c.degat_gpu;
        use crate::drivers::composition_gpu::R;
        couches.push(crate::drivers::virtio_gpu::CoucheGpu {
            noeud: c.surface.node,
            frames: c.surface.frames(),
            largeur: c.surface.largeur as u32,
            hauteur: c.surface.hauteur as u32,
            pas: c.surface.pas as u32,
            octets: c.surface.octets() as u32,
            tampons: c.surface.tampons as u32,
            face: c.face() as u32,
            // Une fenetre qui ENTRE dans le GPU : texture entiere a monter.
            sale: if neuve {
                R::neuf(0, 0, c.surface.largeur as i32, c.surface.hauteur as i32)
            } else {
                R::neuf(d.x, d.y, d.largeur as i32, d.hauteur as i32)
            },
            origine: (z.x, z.y),
            visibles: &f.visibles[..f.n],
        });
    }
    let repli = !fb::fin_trame_gpu(&couches);
    if repli {
        crate::drivers::amd::bureau::suspend();
        crate::gui::composition::publie(&crate::gui::composition::Plan::vide());
        **plan_gpu_precedent = crate::gui::composition::Plan::vide();
        degats.tout();
        *trame_gpu_due = true;
    } else {
        *plan_gpu_precedent = plan_gpu;
        crate::gui::composition::vue_due();
    }
    for w in wins.iter_mut() {
        if let Some(c) = w.app.client_mut() { c.degat_gpu = Rect::default(); }
    }
    // BOUCHAUD_GPU_REPLI_SURVIT_A_LA_TRAME_V1 : l'appelant doit garder ce
    // repli au-dela de son nettoyage de fin de trame (revue de la PR #287).
    repli
}

/// BOUCHAUD_FENETRE_A_LA_TAILLE_V1 : une fenetre prend la taille que son
/// programme propose, centree sur l'ancienne. Jamais si la personne l'a agrandie,
/// ancree ou retaillee : son choix prime, definitivement.
fn accorde_taille(w: &mut Win) -> bool {
    let normale = w.window.placement == crate::gui::windowing::WindowPlacement::Normal && !w.window.min;
    let zone = zone_utile(w);
    let Some(client) = w.app.client_mut() else { return false };
    let Some((l, h)) = client.taille_demandee.take() else { return false };
    let actuelle = (zone.largeur.max(0) as u32, zone.hauteur.max(0) as u32);
    if !normale || client.taille_accordee.is_some_and(|a| a != actuelle) {
        return false;
    }
    let travail = window::zone_de_travail();
    let (max_l, max_h) = window::zone_maximale();
    let place = travail.height.saturating_sub(TITLE_H as u32).min(max_h as u32);
    let (l, h) = (l.clamp(320, (travail.width - 2).min(max_l as u32).max(320)), h.clamp(200, place.max(200)));
    let (nl, nh) = window::fenetre_pour_zone(l as i32, h as i32);
    let (vl, vh) = (w.window.w, w.window.h);
    let bas = travail.y + travail.height as i32;
    let x = (w.window.x + (vl - nl) / 2).clamp(0, (travail.width as i32 - nl).max(0));
    let y = (w.window.y + (vh - nh) / 3).clamp(travail.y, (bas - nh).max(travail.y));
    w.window.set_rect(crate::gui::windowing::Rect::new(x, y, nl as u32, nh as u32));
    let accordee = zone_utile(w);
    if let Some(client) = w.app.client_mut() {
        client.taille_accordee = Some((accordee.largeur.max(0) as u32, accordee.hauteur.max(0) as u32));
    }
    true
}

/// BOUCHAUD_PLEIN_ECRAN_CLIENT_V1 : une video, un jeu. Le `Configure` qui suit
/// part du chemin commun, avec la nouvelle zone utile.
/// BOUCHAUD_AVIS_V1 : une application previent. Le nom est celui que le systeme
/// lui connait, pas celui qu'elle se donne.
fn transmet_avis(w: &mut Win) {
    use crate::gui::{bibliotheque, notifications::{pose, Cible, Icone}};
    let Some((avis, image)) = w.app.client_mut().filter(|c| !c.avis.is_empty())
        .map(|c| (core::mem::take(&mut c.avis), c.image.clone())) else { return };
    let nom = if image.ends_with(bibliotheque::NATIVE) { bibliotheque::nom_natif(&image) } else { &w.window.title };
    for dit in &avis { pose(Icone::Application(image.clone()), nom, dit, Cible::Fenetre(w.id.get())); }
}

fn accorde_plein_ecran(w: &mut Win) -> bool {
    let Some(actif) = w.app.client_mut().and_then(|c| c.plein_ecran_demande.take()) else { return false };
    if !actif { return w.window.quitte_plein_ecran(); }
    if w.window.min || w.window.plein_ecran() || !w.window.flags.maximizable { return false; }
    w.window.entre_plein_ecran(window::rect_maximise(), TITLE_H as u32);
    true
}

fn pompe_clients(wins: &mut Vec<Win>, recompose_aveugle: bool,
    degats_routes: &mut Vec<Rect>, degats: &mut Degats) -> (Rect, bool, bool) {
    let mut degat_ecran = Rect::default();
    let mut gpu_sale = false;
    let mut morts: Vec<usize> = Vec::new();
    // BOUCHAUD_C14_SURFACE_ALLOUEE_AU_MAXIMUM_V1
    //
    // Le `Configure` d'un redimensionnement part d'ICI, et non de chaque
    // endroit qui deplace une fenetre. Il y en a six -- maximiser, restaurer,
    // ancrer a gauche, ancrer a droite, tirer un bord, double-cliquer le
    // titre -- et il en apparaitra d'autres. Instrumenter les six, c'est
    // s'engager a instrumenter le septieme, et c'est le septieme qu'on oublie.
    //
    // `zone_utile` est deja lue a chaque tour pour convertir les degats : la
    // comparer a ce que le client croit posseder ne coute rien de plus, et
    // aucun chemin ne peut y echapper puisque c'est la geometrie EFFECTIVE de
    // la fenetre qui est lue, pas l'intention de celui qui l'a bougee.
    let focus = crate::gui::widgets::indice_focus(wins);
    for (index, w) in wins.iter_mut().enumerate() {
        transmet_avis(w);
        if accorde_plein_ecran(w) | accorde_taille(w) {
            // L'ancien cadre, le neuf et leurs ombres.
            degats.tout();
        }
        let zone_fenetre = zone_utile(w);
        let visible = !w.window.min;
        let navigateur = matches!(w.app, App::Navigateur { .. });
        let a_le_focus = focus == Some(index);
        let application = matches!(w.app, App::Application { .. });
        if let Some(client) = w.app.client_mut() {
            // Le presse-papiers suit le FOYER, et le foyer est connu ici et
            // nulle part ailleurs. C'est aussi le seul endroit qui voit tous
            // les clients a chaque tour : le brancher plus pres du clavier
            // obligerait a instrumenter chaque chemin qui donne le foyer, et
            // il y en a six.
            client.synchronise_presse_papiers(a_le_focus);
            if client.redimensionne(
                zone_fenetre.largeur.max(0) as usize,
                zone_fenetre.hauteur.max(0) as usize,
                a_le_focus,
            ) {
                // La fenetre a change de taille : ce qu'elle montrait a
                // l'ancienne ne vaut plus, et le fond doit couvrir la bande
                // que le client n'a pas encore peinte.
                degat_ecran = degat_ecran.union(&zone_fenetre);
            }
            if client.verifie_silence() {
                degat_ecran = degat_ecran.union(&zone_fenetre);
                // BOUCHAUD_GPU_TEXTURE_SUIT_L_AVEUGLE_V1 (revue de la PR #287)
                client.degat_gpu = client.surface_entiere();
                gpu_sale = true;
            }
            // Un client qui n'annonce pas ses trames est recompose « a
            // l'aveugle » : on ne sait pas quand il peint, seulement qu'il
            // peint. La cadence de cette recopie est decidee par l'appelant —
            // voir `REACTIVITE_MUETTE_MS`. La declarer ici a chaque tour
            // revenait a recopier 1100x604 pixels soixante fois par seconde
            // devant une image immobile.
            if recompose_aveugle && client.recompose_a_l_aveugle() && visible {
                client.abime_tout();
                degat_ecran = degat_ecran.union(&zone_fenetre);
                // BOUCHAUD_GPU_TEXTURE_SUIT_L_AVEUGLE_V1 : un client qui
                // n'annonce pas ses trames peint quand meme ; sa texture GPU
                // doit etre remontee, sinon le GPU recopie une image figee.
                client.degat_gpu = client.surface_entiere();
                gpu_sale = true;
            }
            if client.pompe() {
                // Le degat est consomme meme si la fenetre est minimisee :
                // l'accumuler pour rien ferait grossir un rectangle que
                // personne ne lit, et la restauration recompose de toute facon.
                let degat = client.prend_degat();
                if visible && !degat.vide() {
                    client.degat_gpu = client.degat_gpu.union(&degat);
                    let ecran = Rect::neuf(
                        zone_fenetre.x.saturating_add(degat.x),
                        zone_fenetre.y.saturating_add(degat.y),
                        degat.largeur,
                        degat.hauteur,
                    );
                    // BOUCHAUD_GPU_COMPOSITION_V2 : fenetre composee par le
                    // GPU -- le processeur ne repeint que ce qui est SOUS un
                    // calque superieur ; le reste part en texture.
                    // BOUCHAUD_GPU_COMPOSITION_V2 : la part du processeur
                    // (hors GPU, hors calques opaques superieurs).
                    gpu_sale |= crate::gui::composition::route_degat(w.window.id.get(), ecran, degats_routes);
                }
            }
            if client.fermeture_demandee || !client.vivant() {
                // Le navigateur et Doom ont leur propre reprise.
                if application { client.explique_sa_fin(&w.window.title); }
                if navigateur && !client.fermeture_demandee { crate::gui::services::mort_visible(visible); }
                morts.push(index);
            }
        }
    }
    // A l'envers : retirer une fenetre decale celles qui suivent.
    let perte = !morts.is_empty();
    for index in morts.into_iter().rev() {
        ferme_fenetre(wins, index, degats);
    }
    (degat_ecran, perte, gpu_sale)
}

fn proto_rect_ecran(rect: Rect) -> Rect {
    crate::gui::protocole::rogne_degat(rect, fb::width() as u32, fb::height() as u32)
}

/// Ferme une fenetre, en terminant son client s'il y en a un.
fn ferme_fenetre(wins: &mut Vec<Win>, index: usize, degats: &mut Degats) {
    if index >= wins.len() {
        return;
    }
    // BOUCHAUD_ATELIER_EFFETS_V1 : l'instantane de fermeture est pris ICI,
    // fenetre encore dans la liste et client encore vivant. Apres `remove`,
    // plus rien ne lit sa surface. Un client mort disparait sans animation :
    // ce n'est pas un geste de l'utilisateur.
    let vivant = match &mut wins[index].app {
        App::Navigateur { client } | App::Doom { client } | App::Application { client } => client.vivant(),
    };
    let actif = widgets::indice_focus(wins) == Some(index);
    if vivant && !wins[index].min {
        let w = &wins[index];
        crate::gui::atelier::effets::ferme(w.id.get(), vers_boite(cadre_fenetre(w)),
            crate::gui::theme::RADIUS_WINDOW, || widgets::draw_fenetre(w, actif));
    }
    let mut w = wins.remove(index);
    let empreinte = (!w.min).then(|| empreinte_fenetre(&w));
    let nouveau_focus = if actif {
        widgets::indice_focus(wins).map(|i| empreinte_fenetre(&wins[i]))
    } else {
        None
    };
    for (rect, cible) in transition::fenetre_ajoutee_ou_retiree(
        empreinte, nouveau_focus, barre_taches_rect(),
    ).iter() {
        degats.ajoute(origine_de(cible), rect);
    }
    // BOUCHAUD_ATELIER_GEOMETRIE_V1 : la fermeture laisse une trace, et le
    // bouton Demarrer (dont la place depend du nombre de fenetres) se republie.
    crate::serial_println!("BOUCHAUD_ATELIER_FENETRE_FERMEE titre={}", w.window.title);
    journalise_demarrer(window::fenetres_autres(&wins).count());
    if let Some(client) = w.app.client_mut() {
        // BOUCHAUD_GPU_COMPOSITION_V2 : la texture rend la surface AVANT
        // que le client ne disparaisse.
        crate::drivers::virtio_gpu::oublie_surface(client.surface.node);
        client.termine();
    }
}

/// Ferme la fenetre du dessus. Rend `false` s'il n'y en avait aucune.
fn ferme_fenetre_du_dessus(wins: &mut Vec<Win>, degats: &mut Degats) -> bool {
    match wins.len() {
        0 => false,
        n => {
            ferme_fenetre(wins, n - 1, degats);
            true
        }
    }
}

fn ferme_tous_les_clients(wins: &mut Vec<Win>) {
    // Le bureau s'en va : plus personne ne composera ces surfaces. Laisser les
    // clients vivre les laisserait peindre dans le vide — et surtout empecherait
    // le fil noyau du bureau de se terminer, puisqu'il attend que plus aucune
    // tache ne soit executable.
    for w in wins.iter_mut() {
        if let Some(client) = w.app.client_mut() {
            client.termine();
        }
    }
    wins.clear();
}

/// Ouvre le navigateur dans une vraie fenetre du bureau.
///
/// Le processus est lance sans attendre : la fenetre existe immediatement, avec
/// son ecran de demarrage, et se remplira a la premiere trame du client.
// BOUCHAUD_GUI_OUVERTURE_DAMAGE_V1
//
// LE DEFAUT QUE CE HELPER SUPPRIME
// --------------------------------
// Ouvrir une application par DOUBLE-CLIC sur une icone du bureau poussait la
// fenetre dans `wins` et n'annoncait RIEN : ni degat, ni `sale`. Le chemin par
// le menu Demarrer, lui, appelait `degats.tout()`.
//
// Consequence exacte, et c'est celle qu'on a vue a l'ecran : la fenetre et son
// bouton de barre des taches n'existaient que dans l'etat. Ils n'apparaissaient
// qu'au moment ou un AUTRE degat passait par la — le curseur qu'on promene par
// exemple, d'ou « la barre des taches n'affiche Fichiers que si je passe la
// souris dessus ».
//
// L'ouverture invalide l'empreinte peinte, le focus precedent et la barre
// des taches. Le registre des effets ajoute les zones de l'animation.
//
// Pousser directement dans `wins` est desormais interdit ailleurs qu'ici :
// `tools/verifie-ouverture-fenetre.py` echoue si un `wins.push` reapparait hors
// de cette fonction. Le contrat ne peut donc plus etre oublie a un appelant.

/// Ajoute une fenetre au bureau ET annonce ce que son apparition change.
/// BOUCHAUD_OTA_V1 : instant (horloge monotone, ms) de la derniere entree de
/// l'utilisateur -- clavier, deplacement, molette, bouton. L'agent OTA ne
/// redemarre JAMAIS pendant une session active : sa fenetre de redemarrage
/// automatique (option) exige une inactivite minimale.
static DERNIERE_ACTIVITE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

struct PositionPrecedente(core::sync::atomic::AtomicU64);
impl PositionPrecedente {
    fn swap_pair(&self, x: i32, y: i32) -> (i32, i32) {
        let v = ((x as u32 as u64) << 32) | (y as u32 as u64);
        let a = self.0.swap(v, core::sync::atomic::Ordering::Relaxed);
        ((a >> 32) as u32 as i32, a as u32 as i32)
    }
}
static DERNIERE_POSITION: PositionPrecedente = PositionPrecedente(core::sync::atomic::AtomicU64::new(0));

fn note_activite() {
    DERNIERE_ACTIVITE_MS.store(crate::kernel::timer::monotonic_ns() / 1_000_000, core::sync::atomic::Ordering::Relaxed);
}

/// Millisecondes depuis la derniere entree (depuis le demarrage s'il n'y en a eu aucune).
pub fn inactif_depuis_ms() -> u64 {
    let maintenant = crate::kernel::timer::monotonic_ns() / 1_000_000;
    maintenant.saturating_sub(DERNIERE_ACTIVITE_MS.load(core::sync::atomic::Ordering::Relaxed))
}

/// La premiere trame est posee : le bureau ecoute les clics.
pub(crate) static BUREAU_OUVERT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// BOUCHAUD_LIVRAISON_V1 : la geometrie REELLE du bouton Demarrer (elle
/// depend du nombre de fenetres) et des lignes du menu, telle que l'Atelier
/// la calcule. Le test de l'image de livraison clique dessus avec la souris
/// de QEMU au lieu de deviner des coordonnees.
pub(crate) fn journalise_demarrer(n: usize) {
    let r = window::start_btn(n);
    crate::serial_println!("BOUCHAUD_ATELIER_DEMARRER fenetres={} x={} y={} w={} h={}", n, r.x, r.y, r.w, r.h);
}

/// BOUCHAUD_ATELIER_GEOMETRIE_V1 : ou est une fenetre et son bouton Fermer,
/// tels que l'Atelier les calcule, a l'ouverture et a la fin d'un geste
/// (deplacement, redimensionnement). Un banc les vise avec la souris de QEMU
/// au lieu de les deviner. Le titre en dernier : il peut contenir des espaces.
fn journalise_geometrie(w: &Win) {
    let outer = w.rect();
    let fermer = crate::gui::windowing::close_button_rect(outer, crate::gui::windowing::WINDOW_CHROME);
    crate::serial_println!("BOUCHAUD_ATELIER_FENETRE_GEOMETRIE x={} y={} w={} h={} fermer_x={} fermer_y={} titre={}",
        w.x, w.y, w.w, w.h, fermer.x + fermer.width as i32 / 2, fermer.y + fermer.height as i32 / 2,
        w.window.title);
}

fn journalise_menu() {
    for (i, (libelle, _)) in window::MENU.iter().enumerate() {
        let r = window::rect_ligne_menu(i);
        crate::serial_println!("BOUCHAUD_ATELIER_MENU_LIGNE libelle={} x={} y={} w={} h={}", libelle, r.x, r.y, r.largeur, r.hauteur);
    }
    for (i, app) in crate::gui::bibliotheque::liste().iter().enumerate() {
        let r = window::rect_ligne_menu(window::applications() + i);
        crate::serial_println!("BOUCHAUD_LANCEUR_INSTALLEE x={} y={} w={} h={} icone={} nom={}", r.x, r.y, r.largeur, r.hauteur,
            app.icone.is_some() as u8, app.nom);
    }
}

fn ouvre_fenetre(wins: &mut Vec<Win>, fenetre: Win, degats: &mut Degats) {
    // BOUCHAUD_LIVRAISON_V1 : chaque application ouverte dans l'Atelier laisse
    // une trace (le Terminal n'en laissait aucune) : c'est ce que le test de
    // l'image de livraison exige apres un double-clic REEL sur son icone.
    crate::serial_println!("BOUCHAUD_ATELIER_FENETRE_OUVERTE titre={}", fenetre.window.title);
    profil_trames::note_ouverture();
    let empreinte = empreinte_fenetre(&fenetre);
    let ancien_focus = widgets::indice_focus(wins).map(|i| empreinte_fenetre(&wins[i]));
    crate::gui::atelier::effets::ouvre(fenetre.id.get(), vers_boite(empreinte));
    for (rect, cible) in transition::fenetre_ajoutee_ou_retiree(
        Some(empreinte), ancien_focus, barre_taches_rect(),
    ).iter() {
        degats.ajoute(origine_de(cible), rect);
    }
    journalise_geometrie(&fenetre);
    wins.push(fenetre);
    journalise_demarrer(window::fenetres_autres(&wins).count());
}

/// Remonte au premier plan une fenetre DEJA presente, et rend son nouvel index.
///
/// Ce n'est pas une apparition : la fenetre etait deja dessinee, elle etait
/// seulement partiellement recouverte. Le degat correspondant est celui du
/// focus (`transition::focus_transfere`), pas le plein ecran — d'ou une
/// fonction distincte de `ouvre_fenetre`, pour que les deux intentions ne se
/// confondent pas a la relecture.
fn remonte_fenetre(wins: &mut Vec<Win>, index: usize) -> usize {
    let fenetre = wins.remove(index);
    wins.push(fenetre);
    wins.len() - 1
}

fn lance_navigateur(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats) {
    // Une seule instance : deux navigateurs, ce sont deux surfaces de 2,6 Mio et
    // deux Qt qui demarrent en meme temps sur un cœur unique.
    if let Some(index) = wins.iter().position(|w| matches!(&w.app, App::Navigateur { .. })) {
        let w = wins.remove(index);
        // Une instance existante remonte et se demasque : meme raison qu'une
        // apparition, ce qu'elle recouvre n'a pas ete dessine sous elle.
        ouvre_fenetre(wins, w, degats);
        if let Some(w) = wins.last_mut() {
            let id = w.id;
            route_window_command(w, crate::gui::windowing::WindowCommand::Restore(id));
        }
        return;
    }

    let (largeur_fenetre, hauteur_fenetre) = window::fenetre_pour_zone(NAV_LARGEUR, NAV_HAUTEUR);
    let client = match Client::lance(
        client::CHEMIN_NAVIGATEUR,
        window::TITRE_NAVIGATEUR,
        cwd,
        (NAV_LARGEUR as usize, NAV_HAUTEUR as usize),
        window::zone_maximale(),
    ) {
        Ok(client) => client,
        Err(message) => {
            crate::gui::services::echec();
            crate::kernel::dmesg::log_fmt(format_args!("gui: navigateur : {}", message));
            return;
        }
    };

    crate::gui::services::enregistre(client.pid);
    // Publie dans TOUTE construction, plus seulement sous `reference-desktop` :
    // une ligne par lancement, et le noyau livre devient observable. Le
    // parcours E2E (BOUCHAUD_E2E_LADYBIRD_V1) joue le noyau par defaut et
    // attendait en vain ce marqueur, pendant 120 s, a chaque passage.
    crate::serial_println!(
        "BOUCHAUD_STAGE2_LADYBIRD_LAUNCHED pid={} zone={}x{}",
        client.pid,
        NAV_LARGEUR,
        NAV_HAUTEUR,
    );

    let mut w = Win::new(String::from(window::TITRE_NAVIGATEUR),
        (fb::width() as i32 - largeur_fenetre) / 2, BAR_H as i32 + 8,
        largeur_fenetre, hauteur_fenetre,
        crate::gui::windowing::WindowFlags::STANDARD,
        App::Navigateur { client: alloc::boxed::Box::new(client) });
    clamp_win(&mut w);
    ouvre_fenetre(wins, w, degats);
    if let Some(App::Navigateur { client }) = wins.last_mut().map(|w| &mut w.app) {
        client.envoie_configuration(true);
    }
    // BOUCHAUD_E2E_LADYBIRD_V1 : la zone utile de la fenetre, dans le repere
    // de l'ecran -- celui ou arrivent les clics (`window::zone_utile`, la
    // MEME definition que le routage des evenements). Un banc qui clique
    // dans la page comme un humain en a besoin ; une ligne par ouverture.
    if let Some(w) = wins.last() {
        let z = window::zone_utile(w);
        crate::serial_println!(
            "BOUCHAUD_ATELIER_FENETRE_CLIENT titre={} x={} y={} w={} h={}",
            window::TITRE_NAVIGATEUR, z.x, z.y, z.largeur, z.hauteur
        );
    }
}

/// BOUCHAUD_CALCULATRICE_RING3_V1 : la Calculatrice n'est plus dessinee ni
/// evaluee par le noyau (`gui/apps/calculator.rs`, supprime) ; c'est
/// l'application ring 3 `/bin/calculatrice-gui`, un client du protocole GUI
/// comme DOOM. Deja ouverte : elle revient au premier plan. Binaire absent :
/// l'echec est journalise, le bureau continue.
pub(crate) const CHEMIN_CALCULATRICE: &str = "/bin/calculatrice-gui";

/// L'application lancee depuis `image` est deja ouverte : sa fenetre revient
/// devant. Faux s'il faut la lancer.
fn ramene_ouverte(wins: &mut Vec<Win>, degats: &mut Degats, image: &str) -> bool {
    let Some(index) = wins.iter().position(|w| matches!(&w.app, App::Application { client } if client.image == image && !client.sorti()))
        else { return false };
    let w = wins.remove(index);
    ouvre_fenetre(wins, w, degats);
    if let Some(w) = wins.last_mut() {
        let id = w.id;
        route_window_command(w, crate::gui::windowing::WindowCommand::Restore(id));
    }
    true
}

fn lance_calculatrice(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats) {
    if ramene_ouverte(wins, degats, CHEMIN_CALCULATRICE) { return; }
    lance_application_zone(wins, cwd, degats, CHEMIN_CALCULATRICE, "Calculatrice", (320, 420));
}

/// BOUCHAUD_NOTES_RING3_V1 : Bouchaud Notes n'edite, ne dessine ni n'ecrit
/// plus le disque dans le noyau ; c'est l'application ring 3
/// `/bin/notes-gui`, client du protocole GUI comme la Calculatrice. Son
/// texte utilise la police d'Atelier publiee par le noyau
/// (`gui::atlas_police`).
pub(crate) const CHEMIN_NOTES: &str = "/bin/notes-gui";
/// BOUCHAUD_COMMANDE_RING3_V1 : le terminal et son agent
/// (`userland/apps/commande`). Lui seul demande une commande du shell
/// (`terminal_exec::demande`).
pub(crate) const CHEMIN_COMMANDE: &str = "/bin/commande-gui";
/// Le seul programme qui propose des applications a installer.
pub(crate) const CHEMIN_CATALOGUE: &str = "/usr/share/bouchaud/applications/Catalogue.bo";
const ZONE_COMMANDE: (i32, i32) = (896, 564);
/// Logiciels non natifs (ring 3) et le pont X11 qui les affiche.
pub(crate) const CHEMIN_LOGICIELS: &str = "/bin/logiciels-gui";
pub(crate) const CHEMIN_XBRIDGE: &str = "/bin/xbridge";
const ZONE_NOTES: (i32, i32) = (900, 600);

/// Ouvre `chemin` dans Notes : le fichier est confie par l'environnement.
fn ouvre_dans_notes(wins: &mut Vec<Win>, home: usize, degats: &mut Degats, chemin: &str) {
    let titre = alloc::format!("Notes \u{2014} {}", chemin.rsplit('/').next().unwrap_or(chemin));
    let env = [alloc::format!("BO_NOTES_FICHIER={}", chemin)];
    lance_application_zone_env(wins, home, degats, CHEMIN_NOTES, &titre, ZONE_NOTES, &env);
}

/// Ouvre une application de la bibliotheque, d'ou que vienne la demande : le
/// lanceur, la recherche ou la Bibliotheque.
fn lance_installee(wins: &mut Vec<Win>, home: usize, degats: &mut Degats, exec: &str, nom: &str) -> bool {
    if exec.ends_with(crate::gui::bibliotheque::NATIVE) {
        ouvre_native(wins, home, degats, exec)
    } else if let Some(programme) = crate::gui::bibliotheque::programme(exec) {
        // Lui seul sait preparer l'ecran, OpenGL ou Wine, et dire ce qui manque.
        let env = [alloc::format!("BO_LOGICIELS_OUVRE={programme}")];
        lance_application_zone_env(wins, home, degats, CHEMIN_LOGICIELS, "Logiciels", (640, 440), &env)
    } else {
        lance_application_zone(wins, home, degats, exec, nom, (700, 480))
    }
}

/// BOUCHAUD_API_NATIVE_V1 : ouvre une application native. Ce qui n'en est pas une
/// ne se lance pas d'ici, quel que soit son nom : seul le manifeste confine.
fn ouvre_native(wins: &mut Vec<Win>, home: usize, degats: &mut Degats, chemin: &str) -> bool {
    // Elle a un seul dossier a elle : deux exemplaires s'y effaceraient l'un l'autre.
    if ramene_ouverte(wins, degats, chemin) {
        crate::serial_println!("BOUCHAUD_NATIF_DEJA_OUVERTE chemin={}", chemin);
        return true;
    }
    let nom = crate::gui::bibliotheque::nom_natif(chemin);
    let noeud = crate::fs::ramfs::fs().resolve(chemin, 0);
    let lue = noeud.map(|n| crate::kernel::exec::manifeste(n).and_then(|m| {
        use crate::gui::installation::{examine, installee, Suite};
        match &m {
            Some(m) if !installee(chemin) => return examine(chemin, n, m).map(Err),
            Some(_) => crate::kernel::security::autorisations::reconnait(chemin, n)?,
            None => {}
        }
        Ok(Ok::<_, Suite>(m))
    }));
    let raison = match lue {
        Some(Ok(Err(crate::gui::installation::Suite::Propose(p)))) => { crate::gui::question::propose(p); return true; }
        Some(Ok(Err(crate::gui::installation::Suite::Ouvre(c)))) => return ouvre_native(wins, home, degats, &c),
        Some(Ok(Ok(Some(_)))) => {
            // Un fichier telecharge n'a pas le bit d'execution de POSIX. La personne
            // vient de l'ouvrir et son manifeste le confine : c'est l'accord.
            if let Some(n) = noeud {
                let mut fs = crate::fs::ramfs::fs();
                if fs.nodes[n].mode & 0o100 == 0 { fs.nodes[n].mode |= 0o100; fs.note_durable(n); }
            }
            if lance_application_zone(wins, home, degats, chemin, nom, (700, 480)) { return true; }
            String::from("Elle n'a pas démarré.")
        }
        Some(Ok(Ok(None))) => String::from("Ce fichier n'est pas une application Bouchaud."),
        Some(Err(raison)) => raison,
        None => String::from("Le fichier n'est plus là."),
    };
    if crate::gui::epreuve::revient(chemin, nom) { return false; }
    crate::gui::notifications::pose(crate::gui::notifications::Icone::Alerte, &alloc::format!("{nom} ne s'ouvre pas"),
        &raison, crate::gui::notifications::Cible::Aucune);
    false
}

/// BOUCHAUD_FICHIERS_RING3_V1 : Fichiers ne liste, ne copie, ne supprime ni ne
/// dessine plus rien dans le noyau ; c'est l'application ring 3
/// `/bin/fichiers-gui` (`userland/apps/fichiers`), avec les droits de la
/// personne. Assez large pour la barre laterale et quatre colonnes de grille.
pub(crate) const CHEMIN_FICHIERS: &str = "/bin/fichiers-gui";
const ZONE_FICHIERS: (i32, i32) = (774, 440);

/// Ouvre Fichiers sur `dossier`, a defaut sur le dossier personnel.
fn lance_fichiers(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats, dossier: Option<&str>) {
    let personnel = crate::fs::dossiers::dossier_personnel();
    // Ce qui survit au redemarrage : c'est le noyau qui le sait.
    let durables: Vec<&str> = {
        let fs = crate::fs::ramfs::fs();
        [crate::fs::persistance::RACINE, crate::fs::atelier::RACINE].into_iter()
            .filter(|r| fs.resolve(r, 0).is_some_and(|n| fs.racine_durable(n).is_some())).collect()
    };
    let env = [
        alloc::format!("BO_DOSSIER_PERSONNEL={}", personnel),
        alloc::format!("BO_DOSSIER={}", dossier.unwrap_or(&personnel)),
        alloc::format!("BO_RACINES_DURABLES={}", durables.join(":")),
        alloc::format!("BO_APPLICATIONS={}", crate::kernel::native::stockage::dossier_applications().unwrap_or_default()),
    ];
    lance_application_zone_env(wins, cwd, degats, CHEMIN_FICHIERS, "Fichiers", ZONE_FICHIERS, &env);
}

/// La fenetre de l'application `image`, si elle est ouverte, passe devant.
fn remonte_application(wins: &mut Vec<Win>, degats: &mut Degats, image: &str) -> bool {
    let Some(i) = wins.iter().position(|w| w.app.client().is_some_and(|c| c.image == image)) else { return false };
    ramene(wins, degats, i);
    true
}

/// La fenetre `i` passe devant, rouverte si elle etait rangee.
fn ramene(wins: &mut Vec<Win>, degats: &mut Degats, i: usize) {
    if wins[i].min {
        let id = wins[i].id;
        route_window_command(&mut wins[i], crate::gui::windowing::WindowCommand::Restore(id));
    }
    remonte_fenetre(wins, i);
    degats.tout();
}

/// Applique un reglage demande par une application BouchaudVisuels. Vrai s'il faut
/// tout redessiner.
const AU_CENTRE: &str = "Vous, dans le centre de contrôle";

/// Applique, et note ce qui a change : `ou` dit d'ou vient le geste.
fn applique_reglage(reglage: crate::gui::reglage_demande::Reglage, ou: &'static str) -> bool {
    let avant = crate::kernel::historique::Reglages::releve();
    let change = applique(reglage, ou);
    avant.note(ou);
    change
}

fn applique(reglage: crate::gui::reglage_demande::Reglage, ou: &'static str) -> bool {
    use crate::gui::atelier::{reglages, theme::Apparence};
    use crate::gui::reglage_demande::Reglage;
    match reglage {
        Reglage::Volume(v) => {
            crate::drivers::ac97::regle_muet(false);
            crate::drivers::ac97::regle_volume(v);
            crate::serial_println!("BOUCHAUD_VISUELS_REGLAGE volume={}", crate::drivers::ac97::volume());
            false
        }
        Reglage::Muet(m) => {
            crate::drivers::ac97::regle_muet(m);
            crate::serial_println!("BOUCHAUD_VISUELS_REGLAGE muet={}", m as u8);
            false
        }
        Reglage::Sortie(choix) => {
            let ok = crate::drivers::hda::selection(choix);
            crate::serial_println!("BOUCHAUD_VISUELS_REGLAGE sortie={} ok={}", choix.unwrap_or(0), ok as u8);
            false
        }
        Reglage::Radio(n) => {
            let lancee = crate::drivers::radio_pilotage::lance(n);
            let (radio, cle, allumee) = if n >= 15 && n < 17 { ("Wi-Fi", "wifi", n == 15) } else { ("Bluetooth", "bluetooth", n == 6) };
            if lancee && matches!(n, 6 | 15 | 16 | 17) {
                crate::kernel::historique::note(&alloc::format!("{radio} {}", if allumee { "allumé" } else { "éteint" }), ou, cle,
                    &alloc::format!("{cle}={}", !allumee as u8));
            } else if ou == crate::kernel::historique::ANNULATION {
                // La radio est deja occupee : « Annuler » reste propose.
                crate::kernel::historique::rends(cle);
            }
            crate::serial_println!("BOUCHAUD_VISUELS_REGLAGE radio={} lancee={}", n, lancee as u8);
            false
        }
        Reglage::Personnalise(d) => reglages::personnalise(&d),
        Reglage::Fonds | Reglage::Panneau { .. } => false,
        Reglage::Protege(d) => {
            crate::gui::verrou::protege::montre(d);
            true
        }
        Reglage::Annule(n) => {
            let _ = crate::kernel::historique::annule(n);
            false
        }
        Reglage::Luminosite(v) => {
            let ancien = reglages::opacite_voile();
            let change = reglages::regle_luminosite(v);
            if change {
                crate::serial_println!("BOUCHAUD_VISUELS_REGLAGE luminosite={}", v);
            }
            change && ancien != reglages::opacite_voile()
        }
        Reglage::Sombre(s) => {
            let change = reglages::regle_apparence(if s { Apparence::Sombre } else { Apparence::Claire });
            if change {
                crate::serial_println!("BOUCHAUD_VISUELS_REGLAGE sombre={}", s as u8);
            }
            change
        }
    }
}

/// BOUCHAUD_JOURNAL_RING3_V1 : le Journal ne capture, ne filtre ni ne dessine
/// plus la trace dans le noyau ; c'est l'application ring 3
/// `/bin/journal-gui`, qui lit `/proc/bouchaud/journal` (reserve a la
/// capacite DEBUG). Meme fenetre que l'ancienne : 760x460, soit cette zone
/// utile.
pub(crate) const CHEMIN_JOURNAL: &str = "/bin/journal-gui";
/// Le Gestionnaire de taches (ring 3) : applications ouvertes, processus,
/// fermeture normale ou forcee. Lit `/proc` et `/proc/bouchaud/fenetres`.
pub(crate) const CHEMIN_TACHES: &str = "/bin/taches-gui";
/// Le Moniteur systeme (ring 3).
pub(crate) const CHEMIN_MONITEUR: &str = "/bin/moniteur-gui";
/// BOUCHAUD_INSIGHTS_RING3_V1 : l'arbre des services ; seul client autorise a
/// demarrer ou arreter Nautile (`Genre::Navigateur`).
pub(crate) const CHEMIN_INSIGHTS: &str = "/bin/insights-gui";
/// BOUCHAUD_OSI_RING3_V1 : le tableau de bord du systeme, couche par couche.
pub(crate) const CHEMIN_OSI: &str = "/bin/osi-gui";
/// BOUCHAUD_USB_GESTIONNAIRE_V1 : les ports USB et ce qui y est branche ; seul
/// client autorise a demander un formatage ou une ejection (`Genre::ActionUsb`).
pub(crate) const CHEMIN_USB: &str = "/bin/usb-gui";
/// BOUCHAUD_PERMISSIONS_V1 : ce que chaque application a le droit de faire ; seul
/// client autorise a changer une reponse (`Genre::ActionPermission`).
pub(crate) const CHEMIN_PERMISSIONS: &str = "/bin/permissions-gui";
/// BOUCHAUD_ASSISTANT_V1 : la conversation avec le modele local.
pub(crate) const CHEMIN_ASSISTANT: &str = "/bin/assistant-gui";
/// BOUCHAUD_GESTION_V1 : consommation, place prise, correspondants.
pub(crate) const CHEMIN_ENERGIE: &str = "/bin/energie-gui";
pub(crate) const CHEMIN_STOCKAGE: &str = "/bin/stockage-gui";
pub(crate) const CHEMIN_CONNEXIONS: &str = "/bin/connexions-gui";
/// BOUCHAUD_PERSONNALISATION_V1 : seul client autorise a changer les choix du
/// bureau (`reglage_demande::lit_personnalisation`).
pub(crate) const CHEMIN_PERSONNALISATION: &str = "/bin/personnalisation-gui";
/// BOUCHAUD_FONDS_ECRAN_V1 : lance l'application frame-rust, ou lui demande de se
/// rouvrir, puis donne au bureau l'adresse de sa page (`connexion::demande`).
pub(crate) const CHEMIN_FONDS: &str = "/bin/fonds-ecran";

/// La fenetre des fonds, si elle est ouverte, passe devant. Sinon l'application
/// demarre ; `montre_fonds` ouvrira sa fenetre.
fn lance_fonds(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats) {
    #[cfg(volume_rr_rust)]
    if remonte_fonds(wins, degats) { return; }
    #[cfg(not(volume_rr_rust))]
    let _ = (&wins, &degats);
    let mut env = crate::kernel::exec::shell_environment();
    env.push(alloc::format!("BO_ECRAN_LARGEUR={}", fb::width()));
    env.push(alloc::format!("BO_ECRAN_HAUTEUR={}", fb::height()));
    match crate::kernel::exec::lance_detache(CHEMIN_FONDS, &[String::from(CHEMIN_FONDS)], &env, cwd, &mut |_| Vec::new()) {
        Ok(pid) => crate::serial_println!("BOUCHAUD_APP_LAUNCH chemin={} pid={}", CHEMIN_FONDS, pid),
        Err(e) => crate::serial_println!("BOUCHAUD_APP_LAUNCH_ERROR chemin={} {}", CHEMIN_FONDS, e),
    }
}

#[cfg(volume_rr_rust)]
fn remonte_fonds(wins: &mut Vec<Win>, degats: &mut Degats) -> bool {
    let Some(i) = wins.iter().position(|w| w.app.client().is_some_and(|c| c.image == CHEMIN_FONDS)) else { return false };
    wins[i].min = false;
    remonte_fenetre(wins, i);
    degats.tout();
    true
}

/// La page de l'application, dans une fenetre de Nautile sans barre d'adresse.
/// Profil jetable : la cle de la page ne sert qu'a cette session.
#[cfg(volume_rr_rust)]
fn montre_fonds(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats, url: &str) {
    if remonte_fonds(wins, degats) { return; }
    let env = [alloc::format!("BOUCHAUD_M9_URL={url}"),
        String::from(client::ENV_CONNEXION),
        String::from("BO_APPLICATION=1"),
        String::from("BOUCHAUD_LADYBIRD_EPHEMERAL=1"),
        String::from("BOUCHAUD_DISABLE_DISK_CACHE=1"),
        String::from("BOUCHAUD_DISABLE_SQL=1")];
    let (l, h) = window::zone_maximale();
    let zone = ((l * 3 / 4) as i32, (h * 3 / 4) as i32);
    if lance_application_zone_env(wins, cwd, degats, client::CHEMIN_NAVIGATEUR, crate::gui::connexion::FONDS, zone, &env) {
        if let Some(c) = wins.last_mut().and_then(|w| w.app.client_mut()) { c.image = String::from(CHEMIN_FONDS); }
    }
}
const ZONE_JOURNAL: (i32, i32) = (758, 426);
/// BOUCHAUD_VISUELS_REGLAGES_V1 : les Reglages (interface de BouchaudVisuels, anneau 3)
/// prennent la place de la vue Services, qui reste le repli sans le binaire.
pub(crate) const CHEMIN_REGLAGES: &str = "/bin/visuels-reglages";
const ZONE_REGLAGES: (i32, i32) = (800, 540);

/// Lance l'application de `kind` : meme dispatch que le menu Applications.
fn lance_par_kind(wins: &mut Vec<Win>, home: usize, degats: &mut Degats, kind: usize) {
    if kind == window::KIND_NAVIGATEUR {
        lance_navigateur(wins, home, degats);
    } else if kind == window::KIND_DOOM {
        lance_doom(wins, home, degats);
    } else if kind == window::KIND_CALCULATRICE {
        lance_calculatrice(wins, home, degats);
    } else if kind == window::KIND_FONDS {
        lance_fonds(wins, home, degats);
    } else if kind == window::KIND_VEILLE {
        crate::gui::veille::demande();
    } else {
        ouvre_app_integree(wins, home, degats, kind);
    }
}

/// Le panneau du Wi-Fi ou du Bluetooth, a cote des reglages rapides : la page
/// des Reglages, seule. Deja ouvert, il revient devant.
fn ouvre_panneau_radio(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats, bluetooth: bool) {
    let (titre, page) = if bluetooth { ("Bluetooth", "bluetooth") } else { ("Wi\u{2011}Fi", "wifi") };
    if let Some(i) = wins.iter().position(|w| w.title == titre && w.app.client().is_some_and(|c| c.image == CHEMIN_REGLAGES)) {
        wins[i].min = false;
        remonte_fenetre(wins, i);
        degats.tout();
        return;
    }
    let env = [String::from("VISUELS_PANNEAU=1"), alloc::format!("VISUELS_PAGE={}", page)];
    if !lance_application_zone_env(wins, cwd, degats, CHEMIN_REGLAGES, titre, (380, 560), &env) { return; }
    let (wx, wy, ww, _) = widgets::widget_rect();
    if let Some(w) = wins.last_mut().filter(|_| ww != 0) {
        w.x = (wx as i32 - w.w - 16).max(0);
        w.y = wy as i32;
        clamp_win(w);
    }
    degats.tout();
}

fn ouvre_app_integree(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats, kind: usize) {
    if kind == window::KIND_SERVICES
        && lance_application_zone(wins, cwd, degats, CHEMIN_REGLAGES, "Réglages", ZONE_REGLAGES)
    {
        return;
    }
    if kind == window::KIND_FICHIERS {
        lance_fichiers(wins, cwd, degats, None);
        return;
    }
    // Une seule fenetre Logiciels : elle installe.
    if kind == window::KIND_LOGICIELS && remonte_application(wins, degats, CHEMIN_LOGICIELS) {
        return;
    }
    // Applications ring 3 sans double dans le noyau : si le programme manque a
    // l'image, rien ne s'ouvre et `BOUCHAUD_APP_LAUNCH_ERROR` le dit.
    let ring3 = match kind {
        window::KIND_COMMANDE => Some((CHEMIN_COMMANDE, window::TITRE_COMMANDE, ZONE_COMMANDE)),
        window::KIND_LOGICIELS => Some((CHEMIN_LOGICIELS, "Logiciels", (640, 440))),
        window::KIND_NOTES => Some((CHEMIN_NOTES, "Notes", ZONE_NOTES)),
        window::KIND_JOURNAL => Some((CHEMIN_JOURNAL, "Journal", ZONE_JOURNAL)),
        window::KIND_TACHES => Some((CHEMIN_TACHES, "Gestionnaire de tâches", (760, 480))),
        window::KIND_OSI => Some((CHEMIN_OSI, "Tableau OSI", (1080, 700))),
        window::KIND_USB => Some((CHEMIN_USB, "Périphériques USB", (820, 560))),
        window::KIND_PERMISSIONS => Some((CHEMIN_PERMISSIONS, "Permissions", (860, 600))),
        window::KIND_ASSISTANT => Some((CHEMIN_ASSISTANT, "Assistant", (900, 680))),
        window::KIND_ENERGIE => Some((CHEMIN_ENERGIE, "Énergie", (860, 640))),
        window::KIND_STOCKAGE => Some((CHEMIN_STOCKAGE, "Stockage", (900, 620))),
        window::KIND_CONNEXIONS => Some((CHEMIN_CONNEXIONS, "Connexions", (900, 600))),
        window::KIND_PERSONNALISATION => Some((CHEMIN_PERSONNALISATION, "Personnalisation", (820, 600))),
        window::KIND_INSIGHTS => Some((CHEMIN_INSIGHTS, "Insights", (1120, 660))),
        window::KIND_MONITEUR => Some((CHEMIN_MONITEUR, "Moniteur système", (980, 660))),
        _ => None,
    };
    if let Some((chemin, titre, zone)) = ring3 {
        lance_application_zone(wins, cwd, degats, chemin, titre, zone);
        return;
    }
    crate::serial_println!("BOUCHAUD_APP_LAUNCH_ERROR kind={} inconnu", kind);
}

/// BOUCHAUD_GUI_CLIENT_GENERIQUE_V1 : lance n'importe quel programme ring 3
/// du protocole GUI dans une fenetre standard (`BO_AUTOSTART_APP=/chemin`).
fn lance_application(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats, chemin: &str) {
    let titre = chemin.rsplit('/').next().unwrap_or(chemin);
    // Les dialogues de premier lancement de l'IDE depassent 640 x 400.
    let zone = if chemin == CHEMIN_XBRIDGE {
        let (w, h) = window::zone_maximale();
        (w.min(1280) as i32, h.min(900) as i32)
    } else {
        (640, 400)
    };
    lance_application_zone(wins, cwd, degats, chemin, titre, zone);
}

fn lance_application_zone(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats, chemin: &str,
                          titre: &str, zone: (i32, i32)) -> bool {
    lance_application_zone_env(wins, cwd, degats, chemin, titre, zone, &[])
}

fn lance_application_zone_env(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats, chemin: &str,
                              titre: &str, zone: (i32, i32), env: &[String]) -> bool {
    // BOUCHAUD_ATLAS_POLICE_V1 : la police d'Atelier, publiee une fois, avant
    // la premiere application ring 3 qui pourrait la projeter.
    crate::gui::atlas_police::installe();
    // Sur un petit ecran, la fenetre reste entre la barre du haut et le Dock :
    // plus haute, son titre sortait de l'ecran et rien ne pouvait la deplacer.
    let largeur = zone.0.min(fb::width() as i32 - 24);
    let hauteur = zone.1.min(fb::height() as i32 - BAR_H as i32 - DOCK_H as i32 - TITLE_H as i32 - 2);
    let (w, h) = window::fenetre_pour_zone(largeur, hauteur);
    let client = match Client::lance_avec(chemin, titre, cwd,
        (largeur as usize, hauteur as usize), window::zone_maximale(), env) {
        Ok(client) => client,
        Err(error) => {
            crate::serial_println!("BOUCHAUD_APP_LAUNCH_ERROR chemin={} {}", chemin, error);
            return false;
        }
    };
    crate::serial_println!("BOUCHAUD_APP_LAUNCH chemin={} pid={}", chemin, client.pid);
    let mut win = Win::new(String::from(titre),
        (fb::width() as i32 - w) / 2, BAR_H as i32 + 8,
        w, h, crate::gui::windowing::WindowFlags::STANDARD,
        App::Application { client: alloc::boxed::Box::new(client) });
    crate::gui::bibliotheque::connait(chemin);
    clamp_win(&mut win);
    ouvre_fenetre(wins, win, degats);
    if let Some(last) = wins.last_mut() {
        if let Some(client) = last.app.client_mut() {
            client.envoie_configuration(true);
        }
    }
    true
}

/// `/usr/bin/app-putty` s'affiche « Putty » ; un nom qui porte deja une capitale
/// (`mGBA`) reste tel quel.
fn nom_affiche(commande: &str) -> String {
    let nom = commande.rsplit('/').next().unwrap_or(commande);
    let nom = nom.strip_prefix("app-").unwrap_or(nom);
    if nom.bytes().any(|c| c.is_ascii_uppercase()) {
        return String::from(nom);
    }
    let mut lettres = nom.chars();
    lettres.next().map_or_else(String::new, |c| c.to_uppercase().chain(lettres).collect())
}

/// DOOM: autre application ring3, independante du navigateur et du service.
fn lance_doom(wins: &mut Vec<Win>, cwd: usize, degats: &mut Degats) {
    if let Some(index) = wins.iter().position(|w| matches!(&w.app, App::Doom { .. })) {
        let w = wins.remove(index);
        ouvre_fenetre(wins, w, degats);
        if let Some(w) = wins.last_mut() {
            let id = w.id;
            route_window_command(w, crate::gui::windowing::WindowCommand::Restore(id));
        }
        return;
    }
    let (largeur, hauteur) = (640i32, 400i32);
    let (w, h) = window::fenetre_pour_zone(largeur, hauteur);
    let client = match Client::lance("/doom", "DOOM", cwd,
        (largeur as usize, hauteur as usize), window::zone_maximale()) {
        Ok(client) => client,
        Err(error) => {
            crate::serial_println!("BOUCHAUD_DOOM_LAUNCH_ERROR {}", error);
            return;
        }
    };
    crate::serial_println!("BOUCHAUD_DOOM_ATELIER_LAUNCH pid={}", client.pid);
    let mut win = Win::new(String::from("DOOM - Freedoom"),
        (fb::width() as i32 - w) / 2, BAR_H as i32 + 8,
        w, h, crate::gui::windowing::WindowFlags::STANDARD,
        App::Doom { client: alloc::boxed::Box::new(client) });
    clamp_win(&mut win);
    ouvre_fenetre(wins, win, degats);
    if let Some(last) = wins.last_mut() {
        if let Some(client) = last.app.client_mut() {
            client.envoie_configuration(true);
        }
    }
}

/// Transmet la position du curseur au client survole, s'il a le focus.
///
/// Seule la fenetre active recoit les mouvements : un client qui suivrait la
/// souris par-dessous une autre fenetre afficherait des survols fantomes.
fn transmet_position(wins: &mut Vec<Win>, mx: i32, my: i32, boutons: u32) {
    let index = match fenetre_active(wins) {
        Some(index) => index,
        None => return,
    };
    let zone = zone_utile(&wins[index]);
    if let Some(client) = wins[index].app.client_mut() {
        if let Some((x, y)) = crate::gui::protocole::vers_local(&zone, mx, my) {
            client.envoie_pointeur(x, y, boutons);
        }
    }
}

/// Transmet une transition de touche au client, appui comme relachement.
///
/// Le message porte `appui` depuis le premier jour du protocole ; ce qui
/// manquait, c'etait un pilote capable de le remplir.
fn envoie_touche(client: &mut Client, evenement: KeyEvent) {
    let (code, unicode, masque) = traduit_touche(&evenement);
    client.envoie_touche(code, unicode, masque, evenement.appui);
}

/// (code, unicode, modificateurs) d'une transition, au format du protocole
/// GUI. Partagee avec `native::entrees` (BOUCHAUD_ENTREES_RING3_V1) : une
/// touche se traduit de la meme facon pour le bureau noyau et ring 3.
pub(crate) fn traduit_touche(evenement: &KeyEvent) -> (u32, u32, u32) {
    let (code, unicode) = match evenement.logique {
        // Le caractere EXACT, pas son repli ASCII : « é » arrivait « e » dans
        // toutes les applications ring 3.
        Key::Char(octet) => (touche::CARACTERE,
            if evenement.unicode != 0 { evenement.unicode } else { octet as u32 }),
        Key::Enter => (touche::ENTREE, 0),
        Key::Backspace => (touche::RETOUR, 0),
        Key::Tab => (touche::TABULATION, 0),
        Key::Up => (touche::HAUT, 0),
        Key::Down => (touche::BAS, 0),
        Key::Left => (touche::GAUCHE, 0),
        Key::Right => (touche::DROITE, 0),
        Key::Home => (touche::DEBUT, 0),
        Key::End => (touche::FIN, 0),
        Key::PageUp => (touche::PAGE_HAUT, 0),
        Key::PageDown => (touche::PAGE_BAS, 0),
        Key::Delete => (touche::SUPPRIMER, 0),
        Key::Insert => (touche::INSERER, 0),
        Key::Fonction(numero) => (touche::FONCTION, numero as u32),
        Key::Menu => (touche::MENU, 0),
        Key::Super => (touche::SUPER, 0),
        Key::Impression => (touche::IMPRESSION, 0),
        Key::Pause => (touche::PAUSE, 0),
        Key::ArretDefil => (touche::ARRET_DEFIL, 0),
        Key::Other => (touche::ECHAP, 0),
    };
    let m = evenement.modificateurs;
    let masque = (if m.shift { modificateur::SHIFT } else { 0 })
        | (if m.ctrl { modificateur::CTRL } else { 0 })
        | (if m.alt { modificateur::ALT } else { 0 })
        | (if m.altgr { modificateur::ALTGR } else { 0 });
    (code, unicode, masque)
}

/// Route un cran de molette vers la fenetre sous le pointeur.
///
/// Chaque sortie se dit. Un cran perdu en silence ne se distingue pas d'un
/// cran jamais produit, et le defilement traverse cinq couches avant d'arriver
/// a la page : il faut pouvoir nommer celle qui l'a arrete. `delta` est deja
/// dans la convention du protocole (positif vers le haut), la conversion ayant
/// eu lieu dans `gui::mouse`.
fn handle_wheel(
    mx: i32,
    my: i32,
    delta: i32,
    wins: &mut Vec<Win>,
) -> bool {
    for i in (0..wins.len()).rev() {
        let w = &wins[i];
        if !w.min && mx >= w.x && mx < w.x + w.w && my >= w.y && my < w.y + w.h {
            let zone = zone_utile(w);
            if let Some(client) = wins[i].app.client_mut() {
                if let Some((client_x, client_y)) = crate::gui::protocole::vers_local(&zone, mx, my) {
                    // Le journal part APRES l'envoi, et porte son resultat : le
                    // canal est borne, et un client qui ne lit pas voit ses
                    // evenements abandonnes. Annoncer la transmission avant de
                    // la tenter faisait dire au bureau une chose qu'il ne
                    // savait pas encore.
                    let transmis = client.envoie_molette(delta, client_x, client_y);
                    crate::serial_println!(
                        "[GUI-WHEEL-TX] pid={} dx=0 dy={} screen_x={} screen_y={} client_x={} client_y={} transmis={} perdus={}",
                        client.pid, delta, mx, my, client_x, client_y,
                        transmis as u8, client.evenements_perdus,
                    );
                } else {
                    crate::serial_println!(
                        "[GUI-WHEEL-DROP] pid={} reason=outside-client screen_x={} screen_y={} dy={}",
                        client.pid, mx, my, delta,
                    );
                }
                // Un cran remis a un client ne salit RIEN cote bureau. Le
                // client repeindra s'il defile, et annoncera son degat ; le
                // fond, la barre et les cadres n'ont pas bouge.
                return false;
            }
            // Une vue du noyau : le cran est consomme et ne defile rien. C'est une
            // reponse a « ou est passe mon defilement », pas une panne.
            crate::serial_println!(
                "[GUI-WHEEL-APP] fenetre={} screen_x={} screen_y={} dy={}",
                i, mx, my, delta,
            );
            return false;
        }
    }
    crate::serial_println!(
        "[GUI-WHEEL-DROP] reason=no-window screen_x={} screen_y={} dy={}",
        mx, my, delta,
    );
    false
}

fn handle_click(
    mx: i32, my: i32, now_ms: u64,
    title_clicks: &mut crate::gui::windowing::DoubleClickDetector,
    wins: &mut Vec<Win>,
    menu_open: &mut bool,
    centre_ouvert: &mut bool,
    drag: &mut Option<Drag>,
    quit: &mut bool,
    home: usize,
    icon_drag: &mut Option<(usize, i32, i32, i32, i32)>,
    degats: &mut Degats,
) {
    // BOUCHAUD_GUI_DAMAGE_ORIGIN_V1
    //
    // Chaque sortie declare CE QU'ELLE A CHANGE. Le plein ecran n'est plus le
    // choix par defaut : il reste reserve a ce qui change vraiment la majorite
    // de l'image -- une fenetre qui apparait ou disparait, parce que le fond
    // qu'elle decouvre n'est connu de personne d'autre.
    // BOUCHAUD_ATELIER_CENTRE_V1
    //
    // Centre ouvert : un clic sur une action la declenche ; un clic dans le
    // panneau hors action ne fait rien ; un clic AILLEURS ferme le centre et
    // s'arrete la -- comme le menu, il ne traverse pas vers ce qui est dessous.
    if *centre_ouvert {
        use crate::gui::atelier::{animations::Mode, centre as c, reglages, theme::Apparence};
        use crate::gui::reglage_demande::Reglage;
        let (l, b) = window::ancre_centre();
        if c::dans_panneau(l, b, mx, my) {
            crate::gui::atelier::effets::acheve(crate::gui::atelier::effets::CLE_CENTRE);
        }
        match c::action_sous(l, b, mx, my) {
            Some(c::Action::VerifierMisesAJour) => {
                // Un compteur que l'agent OTA relit : ni attente, ni reseau ici.
                crate::kernel::update::ota::verifier_maintenant();
                widgets::invalide_version();
            }
            Some(c::Action::Diagnostic) => {
                crate::gui::atelier::reglages::bascule_diagnostic();
                degats.ajoute(Origine::BarreHaute, barre_haute_rect());
            }
            Some(curseur @ (c::Action::VolumePiste | c::Action::LuminositePiste)) => {
                regle_curseur(curseur, mx, degats);
            }
            Some(c::Action::VolumeMuet) => {
                let _ = crate::drivers::ac97::pret() || crate::drivers::ac97::init();
                applique_reglage(Reglage::Muet(!crate::drivers::ac97::muet()), AU_CENTRE);
            }
            Some(c::Action::TesterSon) => { crate::drivers::son_test::clic(); }
            Some(c::Action::Wifi) if widgets::wifi_pilotable() => {
                let allume = crate::drivers::radio_pilotage::wifi_allume();
                applique_reglage(Reglage::Radio(if allume { 16 } else { 15 }), AU_CENTRE);
            }
            Some(c::Action::Bluetooth) => {
                let allume = crate::drivers::radio_pilotage::bluetooth_allume();
                applique_reglage(Reglage::Radio(if allume { 17 } else { 6 }), AU_CENTRE);
            }
            Some(c::Action::Sortie) => {
                // Automatique, puis chaque prise branchee, puis de nouveau
                // automatique.
                let s = crate::drivers::hda::sorties();
                let suivante = if s.manuelle {
                    let rang = s.actives.iter().position(|a| a.0 == s.courante).map_or(0, |i| i + 1);
                    s.actives.get(rang).map(|a| a.0)
                } else {
                    s.actives.first().map(|a| a.0)
                };
                applique_reglage(Reglage::Sortie(suivante), AU_CENTRE);
            }
            // Un appui essaie l'autre vitesse, un second la garde ; sans
            // second appui, l'ecran revient seul a la precedente.
            Some(c::Action::Cadence) => { crate::drivers::dcn_mode::alterne(); }
            Some(c::Action::Apparence) => {
                // Tout change : fond, verre, fenetres.
                let sombre = reglages::apparence() == Apparence::Sombre;
                if applique_reglage(Reglage::Sombre(!sombre), AU_CENTRE) { degats.tout(); }
            }
            Some(c::Action::Animations) => {
                reglages::regle_animations(match reglages::animations() {
                    Mode::Normal => Mode::Reduit,
                    Mode::Reduit => Mode::Aucun,
                    Mode::Aucun => Mode::Normal,
                });
            }
            Some(page @ (c::Action::Wifi | c::Action::WifiPage | c::Action::BluetoothPage | c::Action::Reglages
                | c::Action::Fonds | c::Action::Energie)) => {
                bascule_centre(centre_ouvert, false, degats);
                ouvre_app_integree(wins, home, degats, match page {
                    c::Action::Fonds => window::KIND_FONDS,
                    c::Action::Energie => window::KIND_ENERGIE,
                    _ => window::KIND_SERVICES,
                });
                return;
            }
            // Les memes chemins que le menu Applications : ecrire ce que la
            // session a produit, puis couper. Ils ne reviennent jamais.
            Some(c::Action::Eteindre) => {
                crate::gui::composition::materialise(wins);
                crate::gui::power_screen::begin();
                crate::kernel::power::shutdown_avec_raison(crate::kernel::power::EXIT_OK, "centre_eteindre");
            }
            Some(c::Action::Veille) => {
                bascule_centre(centre_ouvert, false, degats);
                crate::gui::veille::demande();
                return;
            }
            Some(c::Action::Redemarrer) => {
                crate::gui::composition::materialise(wins);
                crate::gui::power_screen::begin();
                crate::kernel::power::reboot();
            }
            None => {}
        }
        if c::dans_panneau(l, b, mx, my) {
            // Une tuile en change souvent une autre (le son et sa sourdine).
            degats.ajoute(Origine::Menu, empreinte_centre());
        } else {
            bascule_centre(centre_ouvert, false, degats);
        }
        return;
    }
    // Une barre cachee ne recoit aucun clic : il est pour la fenetre dessous.
    let barre = |r: &window::Rect| window::barre_haute_visible() && r.hit(mx, my);
    if (barre(&widgets::bouton_centre())
        || (window::dock_visible() && widgets::indicateur_version().hit(mx, my)
            && widgets::cible_dock(wins, mx, my).is_none()))
        && !*menu_open
    {
        // BOUCHAUD_ATELIER_VERSION_V1 : l'indicateur de version ouvre le meme
        // panneau, dont le pied dit l'etat des mises a jour.
        bascule_centre(centre_ouvert, true, degats);
        return;
    }
    if *menu_open && window::recherche_ouverte() {
        let choix = window::ligne_menu_survolee(mx, my)
            .and_then(|i| crate::gui::recherche::etat().and_then(|e| e.resultats.get(i).cloned()));
        // Un clic dans la barre de saisie la garde ouverte.
        if choix.is_none() && window::menu_rect().hit(mx, my) {
            return;
        }
        ferme_menu(menu_open, degats);
        if let Some(entree) = choix {
            ouvre_resultat(wins, home, degats, entree);
        }
        return;
    }
    if *menu_open && window::menu_fenetre().is_some() {
        let choix = window::ligne_menu_survolee(mx, my);
        ferme_menu(menu_open, degats);
        if let Some(i) = choix {
            applique_menu_fenetre(wins, degats, crate::gui::atelier::menu_fenetre::ACTIONS[i]);
        }
        return;
    }
    if !*menu_open {
        if let Some(b) = widgets::bouton_menu_fenetre(wins).filter(|b| barre(b)) {
            let agrandie = widgets::indice_focus(wins).map_or(false, |i|
                wins[i].placement == crate::gui::windowing::WindowPlacement::Maximized);
            bascule_centre(centre_ouvert, false, degats);
            window::regle_menu_fenetre(Some((b.x, agrandie)));
            *menu_open = true;
            anime_menu(true);
            degats.ajoute(Origine::Menu, empreinte_menu());
            degats.ajoute(Origine::BarreHaute, barre_haute_rect());
            return;
        }
    }
    // Les mesures de la barre de Smooth ouvrent le Moniteur, qui les detaille.
    if !*menu_open && crate::gui::smooth::prete() {
        use crate::gui::atelier::ilots::Ilot;
        if [Ilot::Processeur, Ilot::Memoire].into_iter().any(|i| barre(&window::ilot(i))) {
            lance_par_kind(wins, home, degats, window::KIND_MONITEUR);
            return;
        }
    }
    if !*menu_open && barre(&widgets::bouton_recherche()) {
        bascule_centre(centre_ouvert, false, degats);
        ouvre_recherche(menu_open, degats);
        return;
    }
    if *menu_open && window::lanceur()
        && crate::gui::atelier::lanceur::champ(window::carte_lanceur()).contient(mx, my) {
        ferme_menu(menu_open, degats);
        ouvre_recherche(menu_open, degats);
        return;
    }
    if *menu_open {
        let mut fenetre_ouverte = false;
        // BOUCHAUD_GUI_HOVER_CONTRAT_V1
        //
        // Le clic lisait la ligne avec sa PROPRE formule :
        // `((my - mr.y - MENU_HEADER_H) / MENU_ITEM_H).max(0)`. Deux ecarts avec
        // ce que `draw_menu` met en valeur, et tous deux se voyaient :
        //
        //   * `.max(0)` ramene a la ligne 0 tout clic dans les 8 pixels
        //     d'entete, qui ne surlignent rien : on cliquait sur du vide et
        //     Ladybird se lancait ;
        //   * la bande d'accent de gauche n'etait pas exclue, alors qu'elle ne
        //     surligne rien non plus.
        //
        // Ce qui est surligne doit etre ce qui s'ouvre. Une seule definition.
        let bouton = window::lanceur().then(|| window::bouton_lanceur_sous(mx, my)).flatten();
        if let Some(row) = bouton.or_else(|| window::ligne_menu_survolee(mx, my)) {
            if bouton.is_none() && window::lanceur() && row >= window::applications() {
                // Une application de la bibliotheque (BOUCHAUD_PAQUETS_V1).
                if let Some(app) = crate::gui::bibliotheque::liste().get(row - window::applications()) {
                    crate::serial_println!("BOUCHAUD_PKG_LANCE id={} exec={}", app.id, app.exec);
                    fenetre_ouverte = lance_installee(wins, home, degats, &app.exec, &app.nom);
                }
            } else if let Some(&(_, kind)) = MENU.get(row) {
                if kind == usize::MAX {
                    crate::serial_println!("BOUCHAUD_BUREAU_FIN raison=menu_quitter");
                    *quit = true;
                }
                // ARRETER LA MACHINE, ET PAS SEULEMENT LE BUREAU.
                //
                // `Quitter` rend la main au shell ; ces deux-la ferment la
                // session pour de bon, apres avoir ecrit sur la cle ce que la
                // session a produit. Elles ne reviennent jamais.
                else if kind == window::KIND_ETEINDRE {
                    crate::gui::composition::materialise(wins);
                    crate::gui::power_screen::begin();
                    crate::kernel::power::shutdown_avec_raison(crate::kernel::power::EXIT_OK, "menu_quitter");
                }
                else if kind == window::KIND_REDEMARRER {
                    crate::gui::composition::materialise(wins);
                    crate::gui::power_screen::begin();
                    crate::kernel::power::reboot();
                }
                else if kind == window::KIND_VEILLE {
                    crate::gui::veille::demande();
                }
                else if kind == window::KIND_NAVIGATEUR {
                    lance_navigateur(wins, home, degats);
                    fenetre_ouverte = true;
                } else if kind == window::KIND_DOOM {
                    lance_doom(wins, home, degats);
                    fenetre_ouverte = true;
                } else if kind == window::KIND_CALCULATRICE {
                    lance_calculatrice(wins, home, degats);
                    fenetre_ouverte = true;
                } else {
                    ouvre_app_integree(wins, home, degats, kind);
                    fenetre_ouverte = true;
                }
            }
        }
        if !*quit { anime_menu(false); }
        *menu_open = false;
        // Le menu se referme : la zone qu'il OCCUPAIT redevient bureau -- son
        // ombre portee comprise, sans quoi la bande sombre resterait a l'ecran --
        // ET le bouton Demarrer, qui change de couleur avec l'ouverture du menu.
        for (rect, cible) in transition::menu_bascule(window::menu_proto(), barre_taches_rect()).iter() {
            degats.ajoute(origine_de(cible), rect);
        }
        degats.ajoute(Origine::BarreHaute, barre_haute_rect());
        if fenetre_ouverte {
            // `ouvre_fenetre` a deja annonce le plein ecran ; ce drapeau ne
            // sert plus qu'a documenter qu'une fenetre est apparue ici.
            debug_assert!(!degats.vide());
        }
        return;
    }
    // BOUCHAUD_ATELIER2_DOCK_V1 : un clic sur la marque de la barre du haut ouvre
    // le menu Applications SOUS elle ; sur la cellule Applications du dock,
    // AU-DESSUS de lui. Le menu garde son ancre tant qu'il est ouvert.
    let cible_dock = widgets::cible_dock(wins, mx, my);
    let depuis_marque = barre(&widgets::bouton_marque());
    if depuis_marque || cible_dock == Some(crate::gui::atelier::dock::Cible::Applications) {
        window::ancre_menu_barre(depuis_marque);
        crate::gui::bibliotheque::rafraichit();
        *menu_open = true;
        anime_menu(true);
        journalise_menu();
        for (rect, cible) in transition::menu_bascule(window::menu_proto(), barre_taches_rect()).iter() {
            degats.ajoute(origine_de(cible), rect);
        }
        degats.ajoute(Origine::BarreHaute, barre_haute_rect());
        return;
    }

    // Applications epinglees : une fenetre ouverte est activee, sinon
    // l'application se lance (et son icone rebondit).
    let mut cellule_fenetre: Option<usize> = None;
    match cible_dock {
        Some(crate::gui::atelier::dock::Cible::Epingle(k)) => match widgets::fenetre_epinglee(wins, k) {
            Some(i) => cellule_fenetre = Some(i),
            None => {
                let Some((_, kind)) = window::epingles().nth(k) else { return };
                lance_par_kind(wins, home, degats, kind);
                let emp = window::agencement_dock(wins, mx, my).empreinte(fb::height() as u32);
                crate::gui::atelier::effets::rebondit(k, emp);
                degats.ajoute(Origine::BarreTaches, depuis_boite(emp));
                return;
            }
        },
        Some(crate::gui::atelier::dock::Cible::Fenetre(j)) => cellule_fenetre = widgets::fenetre_autre(wins, j),
        _ => {}
    }

    // Dock : restaure (si minimisee) et donne le focus. La cellule de la
    // fenetre ACTIVE la reduit (BOUCHAUD_ATELIER_DOCK_SURVOL_V1) : meme chemin
    // que le bouton de la barre de titre.
    if let Some(i) = cellule_fenetre {
        if widgets::indice_focus(wins) == Some(i) && !wins[i].min && wins[i].flags.minimizable
        {
            let id = wins[i].id;
            anime_dock(wins, i, crate::gui::atelier::animations::Nature::Reduction);
            route_window_command(&mut wins[i], crate::gui::windowing::WindowCommand::Minimize(id));
            let m = wins.remove(i);
            wins.insert(0, m);
            degats.tout();
            return;
        }
        {
            // BOUCHAUD_GUI_FOCUS_DAMAGE_V1 : meme raison qu'a la remontee par
            // clic. Le bouton de la barre des taches donne aussi le focus, donc
            // il le retire aussi a quelqu'un.
            let cadre_focus_perdu = widgets::indice_focus(wins)
                .filter(|&precedent| precedent != i)
                .map(|precedent| cadre_fenetre(&wins[precedent]));
            let etait_minimisee = wins[i].min;
            let id = wins[i].id;
            route_window_command(&mut wins[i], crate::gui::windowing::WindowCommand::Restore(id));
            // Le contenu d'un client n'est pas redessine par le bureau : il est
            // recopie depuis sa surface. Apres une restauration, il faut donc
            // redemander cette recopie, sinon la fenetre reapparait vide
            // jusqu'a la prochaine trame du client — qui peut ne jamais venir
            // si la page est statique.
            if let Some(client) = wins[i].app.client_mut() {
                client.abime_tout();
            }
            // Remonter n'est pas apparaitre : on reordonne, on ne cree rien.
            let index = remonte_fenetre(wins, i);
            if etait_minimisee {
                anime_dock(wins, index, crate::gui::atelier::animations::Nature::Retour);
            }
            let bascule = transition::focus_transfere(
                cadre_focus_perdu, cadre_fenetre(&wins[index]), barre_taches_rect(),
            );
            for (rect, cible) in bascule.iter() {
                degats.ajoute(origine_de(cible), rect);
            }
            if etait_minimisee {
                // Une fenetre reapparait : ce qu'elle recouvre n'a jamais ete
                // dessine sous elle. Seul cas ou le plein ecran est justifie.
                degats.tout();
            }
            return;
        }
    }

    // Fenetres visibles, du dessus vers le dessous.
    let mut hit: Option<usize> = None;
    for i in (0..wins.len()).rev() {
        let w = &wins[i];
        if !w.min && mx >= w.x && mx < w.x + w.w && my >= w.y && my < w.y + w.h {
            hit = Some(i);
            break;
        }
    }
    if hit.is_none() && window::RACCOURCIS_BUREAU {
        // Clic sur le bureau : commence le drag d'icone (ouverture sur double-clic).
        for j in 0..ICONS.len() {
            if icon_rect(j).hit(mx, my) {
                let (ix, iy) = unsafe { window::ICON_POSITIONS[j] };
                *icon_drag = Some((j, mx - ix, my - iy, mx, my));
                return;
            }
        }
    }
    if let Some(i) = hit {
        // Remonter une fenetre ne change des pixels QUE dans son propre
        // rectangle : elle etait deja dessinee, elle etait seulement
        // partiellement recouverte. Rien ne bouge en dehors.
        let deja_au_dessus = i + 1 == wins.len();
        // BOUCHAUD_GUI_FOCUS_DAMAGE_V1
        //
        // LE MEME DEFAUT QUE L'HORLOGE ET LE SURVOL, PAR UNE TROISIEME PORTE
        // ------------------------------------------------------------------
        // `draw_window(w, focused)` ne peint pas seulement un cadre : la barre
        // de titre passe du bleu au gris, la ligne qui la separe du contenu et
        // les quatre bordures changent de couleur avec le focus. Remonter une
        // fenetre change donc des pixels dans DEUX fenetres : celle qui monte,
        // et celle qui vient de perdre le focus.
        //
        // Seule la premiere etait invalidee. L'ancienne gardait sa barre de
        // titre bleue a l'ecran jusqu'a ce qu'un autre degat passe par la —
        // deux fenetres actives en meme temps, ce qu'aucune ne peut etre.
        //
        // On note son empreinte AVANT la reorganisation : la fenetre ne bouge
        // pas, son rectangle est donc le meme apres, et on evite l'arithmetique
        // d'indices que `remove` puis `push` imposeraient.
        let cadre_focus_perdu = widgets::indice_focus(wins)
            .filter(|&precedent| precedent != i)
            .map(|precedent| cadre_fenetre(&wins[precedent]));
        let index = remonte_fenetre(wins, i);
        if !deja_au_dessus {
            let bascule = transition::focus_transfere(
                cadre_focus_perdu, cadre_fenetre(&wins[index]), barre_taches_rect(),
            );
            for (rect, cible) in bascule.iter() {
                degats.ajoute(origine_de(cible), rect);
            }
        }
        let top = wins.last_mut().unwrap();
        let cadre_avant = cadre_fenetre(top);
        let region = crate::gui::windowing::hit_test(top.rect(),
            crate::gui::windowing::Point { x: mx, y: my },
            crate::gui::windowing::WINDOW_CHROME, top.flags.resizable && !top.plein_ecran());
        if region == crate::gui::windowing::HitRegion::Close && top.flags.closable {
            // Fermeture : un client a le droit d'etre prevenu et de refuser
            // (une page qui demande confirmation). Il est termine de force si
            // sa fenetre disparait de toute facon a l'iteration suivante.
            if let Some(client) = wins[index].app.client_mut() {
                client.demande_fermeture();
            } else {
                ferme_fenetre(wins, index, degats);
            }
        } else if region == crate::gui::windowing::HitRegion::Maximize {
            let command = if top.placement == crate::gui::windowing::WindowPlacement::Maximized {
                crate::gui::windowing::WindowCommand::Restore(top.id)
            } else { crate::gui::windowing::WindowCommand::Maximize(top.id) };
            if route_window_command(top, command) {
                // Maximiser ou restaurer : l'ancienne empreinte peinte et la nouvelle.
                let mouvement = transition::fenetre_bougee(
                    cadre_avant, cadre_fenetre(&wins[index]),
                );
                for (rect, cible) in mouvement.iter() {
                    degats.ajoute(origine_de(cible), rect);
                }
            }
        } else if region == crate::gui::windowing::HitRegion::Minimize && top.flags.minimizable {
            anime_dock(wins, index, crate::gui::atelier::animations::Nature::Reduction);
            let top = &mut wins[index];
            route_window_command(top, crate::gui::windowing::WindowCommand::Minimize(top.id));
            let m = wins.pop().unwrap();
            wins.insert(0, m);
            // Elle s'efface : ce qui etait dessous doit reapparaitre.
            degats.tout();
        } else if let Some(edge) = hit_resize_edge(region) {
            if top.flags.resizable { *drag = Some(Drag::Resize(edge)); }
        } else if region == crate::gui::windowing::HitRegion::Titlebar {
            if title_clicks.click(top.id, 1, crate::gui::windowing::Point { x: mx, y: my }, now_ms) {
                let command = if top.placement == crate::gui::windowing::WindowPlacement::Maximized {
                    crate::gui::windowing::WindowCommand::Restore(top.id)
                } else { crate::gui::windowing::WindowCommand::Maximize(top.id) };
                if route_window_command(top, command) {
                    for (rect, cible) in transition::fenetre_bougee(cadre_avant, cadre_fenetre(top)).iter() {
                        degats.ajoute(origine_de(cible), rect);
                    }
                }
                return;
            }
            *drag = Some(Drag::Move(mx - top.x, my - top.y));
        } else {
            let zone = zone_utile(top);
            match &mut wins[index].app {
                App::Navigateur { client } | App::Doom { client } | App::Application { client } => {
                    if let Some((x, y)) = crate::gui::protocole::vers_local(&zone, mx, my) {
                        client.envoie_pointeur(x, y, 1);
                    }
                    // Un clic remis a un client ne salit rien : il repeindra
                    // s'il en a besoin, et annoncera lui-meme son degat.
                }
            }
        }
    }
}

fn hit_resize_edge(region: crate::gui::windowing::HitRegion)
    -> Option<crate::gui::windowing::ResizeEdge> {
    use crate::gui::windowing::{HitRegion as H, ResizeEdge as E};
    match region {
        H::Left => Some(E::Left), H::Right => Some(E::Right), H::Top => Some(E::Top),
        H::Bottom => Some(E::Bottom), H::NorthWest => Some(E::NorthWest),
        H::NorthEast => Some(E::NorthEast), H::SouthWest => Some(E::SouthWest),
        H::SouthEast => Some(E::SouthEast), _ => None,
    }
}

fn hovered_button_rect(wins: &[Win], mx: i32, my: i32) -> Option<Rect> {
    use crate::gui::windowing::{close_button_rect, hit_test, maximize_button_rect,
        minimize_button_rect, HitRegion, Point, WINDOW_CHROME};
    let window = wins.iter().rev().find(|window| !window.min && window.rect().contains(Point { x: mx, y: my }))?;
    let rect = match hit_test(window.rect(), Point { x: mx, y: my }, WINDOW_CHROME,
        window.flags.resizable) {
        HitRegion::Close => close_button_rect(window.rect(), WINDOW_CHROME),
        HitRegion::Maximize => maximize_button_rect(window.rect(), WINDOW_CHROME),
        HitRegion::Minimize => minimize_button_rect(window.rect(), WINDOW_CHROME),
        _ => return None,
    };
    Some(Rect::neuf(rect.x, rect.y, rect.width, rect.height))
}

/// Lance l'effet genie entre la fenetre `i` et sa cellule du dock.
fn anime_dock(wins: &mut [Win], i: usize, nature: crate::gui::atelier::animations::Nature) {
    use crate::gui::atelier::dock;
    let Some(w) = wins.get(i) else { return };
    let cible = match window::epingle_de(w) {
        Some(k) => dock::Cible::Epingle(k),
        None => dock::Cible::Fenetre(window::fenetres_autres(wins).position(|j| j == i).unwrap_or(0)),
    };
    let agencement = window::agencement_dock(wins, -1, -1);
    let place = dock::rang(window::contenu_dock(wins), cible)
        .map(|r| agencement.icone(r, 0, fb::height() as u32))
        .unwrap_or_else(|| agencement.cellule(0));
    // La photo se prend fenetre visible, meme au retour (elle est deja restauree).
    let reduite = wins[i].min;
    wins[i].min = false;
    let w = &wins[i];
    crate::gui::atelier::effets::deplace(w.id.get(), nature, vers_boite(cadre_fenetre(w)),
        place, window::rayon(w), || widgets::draw_fenetre(w, true));
    wins[i].min = reduite;
}

/// Runtime adapter: the legacy event loop now emits the same explicit command
/// model as the policy tests while `Win::window` remains the sole state owner.
fn route_window_command(window: &mut Win, command: crate::gui::windowing::WindowCommand) -> bool {
    use crate::gui::windowing::{SnapZone, WindowCommand, WindowPlacement};
    // Toute commande de la personne met fin au plein ecran du programme.
    window.quitte_plein_ecran();
    // Un changement de taille s'anime : l'image d'avant glisse vers le cadre
    // d'apres (la photo doit etre prise AVANT de changer la fenetre).
    let arrivee = match command {
        WindowCommand::Maximize(id) if id == window.id && window.flags.maximizable
            && !window.min => Some(window::rect_maximise()),
        WindowCommand::Restore(id) if id == window.id && !window.min => window.restore_rect,
        WindowCommand::Snap(id, zone) if id == window.id && window.flags.snappable && !window.min => {
            let work = crate::gui::windowing::WorkArea(window::zone_de_travail());
            Some(match zone { SnapZone::Left => work.snap_left(), SnapZone::Right => work.snap_right() })
        }
        _ => None,
    };
    if let Some(r) = arrivee {
        let vers = crate::gui::atelier::dock::Boite {
            x: r.x, y: r.y, w: r.width as i32, h: r.height as i32,
        };
        crate::gui::atelier::effets::deplace(window.id.get(),
            crate::gui::atelier::animations::Nature::Zoom, vers_boite(cadre_fenetre(window)),
            vers, window::rayon(window), || widgets::draw_fenetre(window, true));
    }
    match command {
        WindowCommand::Close(id) if id == window.id => window.flags.closable,
        WindowCommand::Minimize(id) if id == window.id && window.flags.minimizable => {
            window.min = true; true
        }
        WindowCommand::Maximize(id) if id == window.id && window.flags.maximizable => {
            if window.placement == WindowPlacement::Normal { window.restore_rect = Some(window.rect()); }
            window.set_rect(window::rect_maximise());
            window.placement = WindowPlacement::Maximized; true
        }
        WindowCommand::Restore(id) if id == window.id => {
            if window.min { window.min = false; return true }
            if let Some(rect) = window.restore_rect.take() { window.set_rect(rect); }
            window.placement = WindowPlacement::Normal; true
        }
        WindowCommand::Snap(id, zone) if id == window.id && window.flags.snappable => {
            if window.placement == WindowPlacement::Normal { window.restore_rect = Some(window.rect()); }
            let work = crate::gui::windowing::WorkArea(window::zone_de_travail());
            match zone { SnapZone::Left => { window.set_rect(work.snap_left()); window.placement=WindowPlacement::SnappedLeft; }
                SnapZone::Right => { window.set_rect(work.snap_right()); window.placement=WindowPlacement::SnappedRight; } }
            true
        }
        _ => false,
    }
}

/// BOUCHAUD_PERF_TRAMES_V1 : cout des trames composees en regime, par genre
/// de calque, publie toutes les 64 trames. Une trame immobile n'existe pas
/// (le bureau ne compose que ce qui change) : ce sont des trames d'interaction.
mod profil_trames {
    use crate::gui::scene::Element;
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static NS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
    static PX: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
    static PIXELS: AtomicU64 = AtomicU64::new(0);
    static TRAMES: AtomicU64 = AtomicU64::new(0);
    static TOTAL: AtomicU64 = AtomicU64::new(0);
    static PIRE: AtomicU64 = AtomicU64::new(0);
    // BOUCHAUD_PERF_ES_PAR_TRAME_V1 : E/S faites PENDANT les trames (acces de
    // configuration PCI, lectures CMOS). Le dessin n'en a aucun besoin ; sous
    // WHPX chacune est une sortie de la VM.
    static PCI_DEBUT: AtomicU64 = AtomicU64::new(0);
    static FEN_DEBUT: AtomicU64 = AtomicU64::new(0);
    static PRES_DEBUT: AtomicU64 = AtomicU64::new(0);
    static CMOS_DEBUT: AtomicU64 = AtomicU64::new(0);
    static PCI: AtomicU64 = AtomicU64::new(0);
    static CMOS: AtomicU64 = AtomicU64::new(0);
    // BOUCHAUD_PERF_TRAMES_QUANTILES_V1 : les 64 durees de la fenetre de
    // publication, pour p50/p95/p99 (une moyenne cache les trames lentes).
    // Ecrit par le seul fil du bureau.
    static DUREES: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
    const NOMS: [&str; 11] = ["fond", "filigrane", "icones", "barre", "fenetres", "menu", "centre",
        "dock", "curseur", "presentation", "widgets"];
    fn rang(e: Element) -> usize {
        match e {
            Element::Fond => 0,
            Element::Filigrane => 1,
            Element::Icone(_) => 2,
            Element::Widget => 10,
            Element::Voile => 8,
            Element::BarreHaute => 3,
            Element::Fenetre(_) | Element::Fantome(_) => 4,
            Element::Menu => 5,
            Element::Centre => 6,
            Element::BarreTaches | Element::Infobulle | Element::Notifications | Element::Question => 7,
            Element::Curseur => 8,
        }
    }
    pub fn note(e: Element, ns: u64, pixels: u64) {
        NS[rang(e)].fetch_add(ns, Relaxed);
        PX[rang(e)].fetch_add(pixels, Relaxed);
    }
    pub fn note_presentation(ns: u64, pixels: u64) {
        NS[9].fetch_add(ns, Relaxed);
        PIXELS.fetch_add(pixels, Relaxed);
    }
    /// BOUCHAUD_LATENCE_OUVERTURE_V1 : latence d'ouverture mesuree DANS la VM,
    /// du changement de bouton (chemin d'entree) a l'ouverture de la fenetre,
    /// puis a la fin de la premiere trame presentee qui la contient. Un banc
    /// hote ne mesure que son propre geste (appui tenu, scrutation du journal).
    static OUVERTURE_BOUTON_NS: AtomicU64 = AtomicU64::new(0);
    static OUVERTURE_NS: AtomicU64 = AtomicU64::new(0);
    static TOUCHE_NS: AtomicU64 = AtomicU64::new(0);
    pub fn note_touche() { TOUCHE_NS.store(crate::kernel::timer::monotonic_ns(), Relaxed); }
    pub fn note_ouverture() {
        let bouton = crate::drivers::mouse::dernier_bouton_ns();
        let maintenant = crate::kernel::timer::monotonic_ns();
        // Une ouverture au clavier n'a pas de clic : la derniere touche dit
        // laquelle des deux entrees l'a causee. Un premier chargement peut
        // durer plus d'une seconde, et c'est justement lui qu'il faut mesurer.
        if bouton == 0 || bouton < TOUCHE_NS.load(Relaxed) || maintenant.saturating_sub(bouton) > 20_000_000_000 {
            return;
        }
        OUVERTURE_BOUTON_NS.store(bouton, Relaxed);
        OUVERTURE_NS.store(maintenant, Relaxed);
    }
    pub fn ouverture_presentee() {
        let bouton = OUVERTURE_BOUTON_NS.swap(0, Relaxed);
        if bouton == 0 {
            return;
        }
        let ouverte = OUVERTURE_NS.load(Relaxed);
        let fin = crate::kernel::timer::monotonic_ns();
        crate::serial_println!("BOUCHAUD_ATELIER_OUVERTURE_LATENCE bouton_a_ouverture_us={} bouton_a_presentation_us={}",
            ouverte.saturating_sub(bouton) / 1000, fin.saturating_sub(bouton) / 1000);
    }
    pub fn debut_trame() {
        FEN_DEBUT.store(NS[4].load(Relaxed), Relaxed);
        PRES_DEBUT.store(NS[9].load(Relaxed), Relaxed);
        PCI_DEBUT.store(crate::arch::x86_64::pci::acces_config(), Relaxed);
        CMOS_DEBUT.store(crate::arch::x86_64::rtc::lectures_cmos(), Relaxed);
    }
    pub fn fin_trame(ns: u64, periode: u64, manques: u64) {
        TOTAL.fetch_add(ns, Relaxed);
        PIRE.fetch_max(ns, Relaxed);
        let pci = crate::arch::x86_64::pci::acces_config().saturating_sub(PCI_DEBUT.load(Relaxed));
        let cmos = crate::arch::x86_64::rtc::lectures_cmos().saturating_sub(CMOS_DEBUT.load(Relaxed));
        PCI.fetch_add(pci, Relaxed);
        CMOS.fetch_add(cmos, Relaxed);
        if crate::gui::atelier::reglages::perf_trame() {
            // Horodatee en ms monotones : le banc decoupe ses phases avec.
            crate::serial_println!("BOUCHAUD_PERF_TRAME t_ms={} us={} fenetres_us={} presentation_us={} pci_acces={} cmos_lectures={}",
                crate::kernel::timer::monotonic_ns() / 1_000_000, ns / 1000,
                NS[4].load(Relaxed).saturating_sub(FEN_DEBUT.load(Relaxed)) / 1000,
                NS[9].load(Relaxed).saturating_sub(PRES_DEBUT.load(Relaxed)) / 1000, pci, cmos);
        }
        let n = TRAMES.fetch_add(1, Relaxed) + 1;
        DUREES[((n - 1) % 64) as usize].store(ns, Relaxed);
        crate::gui::mesures_sortie::reference::note(ns, manques);
        if n % 64 != 0 {
            return;
        }
        let mut durees = [0u64; 64];
        for (d, s) in durees.iter_mut().zip(DUREES.iter()) {
            *d = s.load(Relaxed);
        }
        durees.sort_unstable();
        // Rang le plus proche (nearest-rank) sur 64 echantillons.
        let quantile = |q: usize| durees[(q * 64).div_ceil(100).clamp(1, 64) - 1] / 1000;
        let total = TOTAL.swap(0, Relaxed);
        let mut ligne = alloc::format!("BOUCHAUD_PERF_TRAMES n=64 moy_us={} pire_us={} p50_us={} p95_us={} p99_us={} pci_acces={} cmos_lectures={} kpix_presentes={}",
            total / 64 / 1000, PIRE.swap(0, Relaxed) / 1000, quantile(50), quantile(95), quantile(99),
            PCI.swap(0, Relaxed), CMOS.swap(0, Relaxed), PIXELS.swap(0, Relaxed) / 1000);
        static DERNIERS: AtomicU64 = AtomicU64::new(0);
        let pertes = manques.saturating_sub(DERNIERS.swap(manques,Relaxed));
        let mut dominant = ("aucun",0);
        for (i, nom) in NOMS.iter().enumerate() {
            let cout = NS[i].swap(0, Relaxed) / 64 / 1000;
            if cout > dominant.1 { dominant = (*nom,cout); }
            ligne.push_str(&alloc::format!(" {}_us={}", nom, cout));
            if i != 9 {
                ligne.push_str(&alloc::format!("/{}kpx", PX[i].swap(0, Relaxed) / 64 / 1000));
            }
        }
        crate::gui::mesures_sortie::journal(n, periode, quantile(95), pertes);
        crate::serial_println!("{}", ligne);
        crate::serial_println!("BOUCHAUD_GFX_64 t_ms={} ecran_millihz={} budget_us={} hors_budget={} au_dela_8333us={} creneaux_manques={} dominant={} cout_moy_us={}",
            crate::kernel::timer::monotonic_ns()/1_000_000,
            crate::drivers::dcn_cadence::frequence_mhz_mesuree().unwrap_or(0),
            periode/1000,durees.iter().filter(|&&d| d>periode).count(),
            durees.iter().filter(|&&d| d>8_333_333).count(),pertes,dominant.0,dominant.1);
    }
}
