//! Le menu « Fenetre » de la barre (BOUCHAUD_VISUELS_MENU_FENETRE_V1) :
//! geometrie PURE. Chaque ligne est une commande reelle sur la fenetre active.

use super::dock::Boite;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Reduire,
    /// Agrandir, ou restaurer une fenetre deja agrandie.
    Agrandir,
    MoitieGauche,
    MoitieDroite,
    Fermer,
}

pub const ACTIONS: [Action; 5] = [Action::Reduire, Action::Agrandir, Action::MoitieGauche,
    Action::MoitieDroite, Action::Fermer];

pub fn libelle(action: Action, agrandie: bool) -> &'static str {
    match action {
        Action::Reduire => "Réduire",
        Action::Agrandir if agrandie => "Restaurer",
        Action::Agrandir => "Agrandir",
        Action::MoitieGauche => "Placer à gauche",
        Action::MoitieDroite => "Placer à droite",
        Action::Fermer => "Fermer la fenêtre",
    }
}

pub const LARGEUR: i32 = 210;
pub const LIGNE: i32 = 30;
pub const MARGE: i32 = 6;

/// Le panneau deroule sous le titre place en `x`, barre haute de `barre`.
pub fn panneau(x: i32, barre: i32) -> Boite {
    Boite { x, y: barre + 4, w: LARGEUR, h: ACTIONS.len() as i32 * LIGNE + 2 * MARGE }
}

pub fn ligne(x: i32, barre: i32, i: usize) -> Boite {
    let p = panneau(x, barre);
    Boite { x: p.x + MARGE, y: p.y + MARGE + i as i32 * LIGNE, w: p.w - 2 * MARGE, h: LIGNE }
}

/// La ligne sous le pointeur. LA definition du survol et du clic.
pub fn ligne_sous(x: i32, barre: i32, px: i32, py: i32) -> Option<usize> {
    (0..ACTIONS.len()).find(|&i| ligne(x, barre, i).contient(px, py))
}
