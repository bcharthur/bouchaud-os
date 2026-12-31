//! Une touche et une fenetre d'application, telles que le bureau les traite.

use crate::gui::window::Win;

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
