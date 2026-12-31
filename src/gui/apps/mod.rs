//! Applications natives du bureau et aiguillage des événements.
//!
//! Il n'en reste que deux dans le noyau, des vues de diagnostic : Services et
//! Insights. Tout le reste, Bouchaud Commande comprise, tourne en anneau 3.

pub(crate) mod releve;
pub mod insights;
pub mod services;
pub(crate) mod terminal_exec;

use crate::gui::window::{App, Win, TITLE_H};

// ── Demandes d'ouverture ──────────────────────────────────────────────────────
//
// BOUCHAUD_NOTES_OUVRIR_V1 : le Terminal et Fichiers demandent qu'un fichier
// s'ouvre dans Notes.
// Une application n'a pas acces a la liste des fenetres : elle depose la
// demande, le bureau la prend a son prochain tour et ouvre la fenetre.

static DEMANDE_NOTES: crate::kernel::sync::SpinLock<Option<alloc::string::String>> =
    crate::kernel::sync::SpinLock::new(None);

pub(crate) fn demande_notes(chemin: alloc::string::String) {
    *DEMANDE_NOTES.lock() = Some(chemin);
}

pub(crate) fn prends_demande_notes() -> Option<alloc::string::String> {
    DEMANDE_NOTES.lock().take()
}

/// BOUCHAUD_API_NATIVE_V1 : Fichiers demande d'ouvrir une application `.bo`.
static DEMANDE_NATIVE: crate::kernel::sync::SpinLock<Option<alloc::string::String>> =
    crate::kernel::sync::SpinLock::new(None);

pub(crate) fn demande_native(chemin: alloc::string::String) { *DEMANDE_NATIVE.lock() = Some(chemin); }

pub(crate) fn prends_demande_native() -> Option<alloc::string::String> { DEMANDE_NATIVE.lock().take() }

/// La touche vue par un champ de saisie du bureau. Le caractere est celui du
/// clavier, accents compris, et non son repli ASCII.
pub(crate) fn geste(e: &crate::gui::event::KeyEvent) -> Option<crate::gui::atelier::saisie::Geste> {
    use crate::gui::atelier::saisie::Geste;
    use crate::gui::event::Key;
    Some(match e.logique {
        Key::Char(c) => Geste::Caractere(char::from_u32(e.unicode).filter(|_| e.unicode != 0).unwrap_or(c as char)),
        Key::Backspace => Geste::Retour,
        Key::Delete => Geste::Supprimer,
        Key::Left => Geste::Gauche,
        Key::Right => Geste::Droite,
        Key::Home => Geste::Debut,
        Key::End => Geste::Fin,
        _ => return None,
    })
}

// ── Souris : clic ─────────────────────────────────────────────────────────────

pub(crate) fn app_click(w: &mut Win, mx: i32, my: i32, _home: usize) {
    let (x, y) = (mx - w.window.x - 3, my - w.window.y - TITLE_H - 2);
    match &mut w.app {
        App::Services => services::click(x, y),
        _ => {}
    }
}

// ── Rendu ─────────────────────────────────────────────────────────────────────

pub(crate) fn draw_app(w: &Win) {
    let bx = w.x.max(0) as usize + 3;
    let by = w.y.max(0) as usize + TITLE_H as usize + 2;
    let bw = w.w as usize - 6;
    let bh = w.h as usize - TITLE_H as usize - 4;
    // BOUCHAUD_GFX_CULLING_AMONT_V1
    //
    // Le compositeur rappelle ce peintre pour CHAQUE rectangle de degat qui
    // touche la fenetre -- y compris un degat limite a la barre de titre, a une
    // bordure ou a l'ombre. Les peintres d'application ne se contentent pas de
    // poser des pixels : le moniteur lit l'horloge par ports d'E/S et prend les verrous
    // du tas et de l'ordonnanceur -- le tout sous le gros verrou du noyau.
    //
    // La decoupe jetait les pixels ; elle ne pouvait rien contre le travail qui
    // les produit. Ce test le peut.
    //
    // Le rectangle teste est `zone_utile`, pas la boite passee aux peintres :
    // `compose_client` recopie la surface d'un client sur la zone utile
    // ENTIERE, qui deborde de deux pixels a gauche et a droite et d'un en haut
    // et en bas. Tester la boite la plus etroite ecarterait les degats limites
    // a cette bordure, et personne ne la repeindrait.
    let visible = crate::gui::window::zone_utile(w);
    if !crate::gui::framebuffer::decoupe_touche(
        visible.x.max(0) as usize, visible.y.max(0) as usize,
        visible.largeur as usize, visible.hauteur as usize,
    ) {
        return;
    }
    match &w.app {
        App::Services                       => services::draw(bx, by, bw, bh),
        App::Insights                       => insights::draw(bx, by, bw, bh),
        // Le contenu d'un client ring 3 n'est pas dessine : il est *compose*.
        // Les pixels existent deja, dans la surface partagee.
        App::Navigateur { client }          => crate::gui::widgets::compose_client(w, client),
        App::Doom { client }                => crate::gui::widgets::compose_client(w, client),
        App::Application { client }         => crate::gui::widgets::compose_client(w, client),
    }
}
