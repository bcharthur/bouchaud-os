//! Ce que les applications demandent au bureau. Aucune n'est dans le noyau.

pub(crate) mod releve;
pub(crate) mod terminal_exec;

use crate::gui::window::Win;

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

// ── Rendu ─────────────────────────────────────────────────────────────────────

pub(crate) fn draw_app(w: &Win) {
    // BOUCHAUD_GFX_CULLING_AMONT_V1 : le compositeur rappelle cette fonction pour
    // CHAQUE rectangle de degat qui touche la fenetre, meme limite a sa barre de
    // titre ou a son ombre. La decoupe jetterait les pixels, pas la recopie.
    let visible = crate::gui::window::zone_utile(w);
    if !crate::gui::framebuffer::decoupe_touche(
        visible.x.max(0) as usize, visible.y.max(0) as usize,
        visible.largeur as usize, visible.hauteur as usize,
    ) {
        return;
    }
    // Le contenu d'une application n'est pas dessine : il est *compose*. Les
    // pixels existent deja, dans la surface partagee.
    if let Some(client) = w.app.client() { crate::gui::widgets::compose_client(w, client); }
}
