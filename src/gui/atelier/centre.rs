//! Reglages rapides : geometrie PURE du panneau que l'ilot d'etat ouvre
//! (BOUCHAUD_ILOTS_V1).
//!
//! Une seule carte de verre : quatre grandes tuiles, deux curseurs epais, huit
//! petites tuiles, un pied. Chaque bouton commande quelque chose de reel ; ce
//! que le systeme ne sait pas faire n'y figure pas.
//!
//! Le peintre (`widgets::draw_centre`), le test de clic et l'invalidation du
//! survol lisent les MEMES boites (BOUCHAUD_GUI_HOVER_CONTRAT_V1) : ce qui est
//! surligne est ce qui se declenche, et le harnais hote le verifie sans ecran.

use super::dock::Boite;

pub const LARGEUR: u32 = 368;
/// Marge entre la carte et le bord droit de l'ecran.
pub const MARGE_DROITE: i32 = 8;
/// Ecart entre le repere haut et la carte.
pub const ECART_BARRE: i32 = 6;
/// Marge interieure de la carte.
pub const REMBOURRAGE: i32 = 16;
/// Ecart entre deux tuiles.
pub const ECART: i32 = 8;
pub const RAYON: u32 = 28;
/// Debord de l'ombre de la carte, sur les quatre cotes.
pub const OMBRE: i32 = 26;

const UTILE: i32 = LARGEUR as i32 - 2 * REMBOURRAGE;
/// Une grande tuile.
pub const TUILE_L: i32 = (UTILE - ECART) / 2;
pub const TUILE_H: i32 = 60;
/// Partie gauche d'une grande tuile : son rond, qui allume ou eteint.
pub const ROND: i32 = 52;
pub const CURSEUR_H: i32 = 38;
/// Une petite tuile.
pub const PETITE_L: i32 = (UTILE - 3 * ECART) / 4;
pub const PETITE_H: i32 = 64;
pub const PIED_H: i32 = 36;
/// Sous le pied.
pub const MARGE_PIED: i32 = 12;

const Y_CURSEURS: i32 = REMBOURRAGE + 2 * (TUILE_H + ECART) + 4;
const Y_PETITES: i32 = Y_CURSEURS + 2 * (CURSEUR_H + ECART) + 4;
const Y_PIED: i32 = Y_PETITES + 2 * (PETITE_H + ECART) + 4;

/// Ce qu'un clic dans le panneau peut declencher. Rien d'autre n'est cliquable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Le rond allume ou eteint la radio ; le reste de la tuile ouvre Reglages.
    Wifi, WifiPage,
    Bluetooth, BluetoothPage,
    /// Passe a la sortie audio suivante.
    Sortie,
    /// Essaie l'autre vitesse de l'ecran, puis la garde.
    Cadence,
    LuminositePiste,
    VolumePiste,
    VolumeMuet,
    /// Bascule entre clair et sombre.
    Apparence,
    /// Mouvement des fenetres : normal, reduit, aucun.
    Animations,
    TesterSon,
    /// Compteur de trames dans la pastille.
    Diagnostic,
    /// Demande a l'agent OTA une verification immediate : aucune installation,
    /// aucun redemarrage.
    VerifierMisesAJour,
    Fonds,
    Energie,
    Reglages,
    Veille,
    Redemarrer,
    Eteindre,
}

/// Les petites tuiles, dans l'ordre de lecture.
pub const PETITES: [Action; 8] = [
    Action::VolumeMuet, Action::Apparence, Action::Animations, Action::TesterSon,
    Action::Fonds, Action::Energie, Action::VerifierMisesAJour, Action::Diagnostic,
];

/// Les boutons du pied, de gauche a droite.
pub const PIED: [Action; 4] = [Action::Reglages, Action::Veille, Action::Redemarrer, Action::Eteindre];

pub const ACTIONS: [Action; 20] = [
    Action::Wifi, Action::WifiPage, Action::Bluetooth, Action::BluetoothPage,
    Action::Sortie, Action::Cadence, Action::LuminositePiste, Action::VolumePiste,
    Action::VolumeMuet, Action::Apparence, Action::Animations, Action::TesterSon,
    Action::Fonds, Action::Energie, Action::VerifierMisesAJour, Action::Diagnostic,
    Action::Reglages, Action::Veille, Action::Redemarrer, Action::Eteindre,
];

pub const fn hauteur() -> u32 { (Y_PIED + PIED_H + MARGE_PIED) as u32 }

/// Cadre du panneau dont le bord droit est a `l - MARGE_DROITE`, sous `barre`.
pub fn cadre(l: u32, barre: u32) -> Boite {
    let x = (l as i32 - LARGEUR as i32 - MARGE_DROITE).max(0);
    Boite { x, y: barre as i32 + ECART_BARRE, w: LARGEUR.min(l) as i32, h: hauteur() as i32 }
}

/// Tout ce que le panneau peut peindre, ombre comprise. Bornes du calque et
/// des degats : une seule definition.
pub fn empreinte(l: u32, barre: u32) -> Boite {
    let c = cadre(l, barre);
    let x = (c.x - OMBRE).max(0);
    let y = (c.y - OMBRE).max(0);
    Boite { x, y, w: (c.x + c.w + OMBRE - x).max(0), h: (c.y + c.h + OMBRE - y).max(0) }
}

/// Grande tuile de rang `rang` : reseau, Bluetooth, son, ecran.
pub fn tuile(l: u32, barre: u32, rang: i32) -> Boite {
    let c = cadre(l, barre);
    Boite {
        x: c.x + REMBOURRAGE + (rang % 2) * (TUILE_L + ECART),
        y: c.y + REMBOURRAGE + (rang / 2) * (TUILE_H + ECART),
        w: TUILE_L, h: TUILE_H,
    }
}

/// Le pied : l'etat du systeme a gauche, `PIED` a droite.
pub fn pied(l: u32, barre: u32) -> Boite {
    let c = cadre(l, barre);
    Boite { x: c.x + REMBOURRAGE, y: c.y + Y_PIED, w: UTILE, h: PIED_H }
}

/// Boite cliquable d'une action.
pub fn boite_action(l: u32, barre: u32, action: Action) -> Boite {
    let c = cadre(l, barre);
    let gauche = |t: Boite| Boite { w: ROND, ..t };
    let reste = |t: Boite| Boite { x: t.x + ROND, w: t.w - ROND, ..t };
    let curseur = |rang: i32| Boite {
        x: c.x + REMBOURRAGE, y: c.y + Y_CURSEURS + rang * (CURSEUR_H + ECART), w: UTILE, h: CURSEUR_H,
    };
    match action {
        Action::Wifi => gauche(tuile(l, barre, 0)),
        Action::WifiPage => reste(tuile(l, barre, 0)),
        Action::Bluetooth => gauche(tuile(l, barre, 1)),
        Action::BluetoothPage => reste(tuile(l, barre, 1)),
        Action::Sortie => tuile(l, barre, 2),
        Action::Cadence => tuile(l, barre, 3),
        Action::LuminositePiste => curseur(0),
        Action::VolumePiste => curseur(1),
        Action::Reglages | Action::Veille | Action::Redemarrer | Action::Eteindre => {
            let rang = PIED.iter().position(|x| *x == action).unwrap_or(0) as i32;
            let p = pied(l, barre);
            Boite { x: p.x + p.w - (PIED.len() as i32 - rang) * (PIED_H + 4) + 4, y: p.y, w: PIED_H, h: PIED_H }
        }
        _ => {
            let rang = PETITES.iter().position(|x| *x == action).unwrap_or(0) as i32;
            Boite {
                x: c.x + REMBOURRAGE + (rang % 4) * (PETITE_L + ECART),
                y: c.y + Y_PETITES + (rang / 4) * (PETITE_H + ECART),
                w: PETITE_L, h: PETITE_H,
            }
        }
    }
}

/// Marge de la valeur a chaque bout d'un curseur : son bout est rond.
pub const POIGNEE: i32 = CURSEUR_H / 2;

/// Valeur 0..=100 d'un clic a l'abscisse `x` sur la piste `p` (bornee).
pub fn valeur_piste(p: Boite, x: i32) -> u8 {
    let utile = (p.w - 2 * POIGNEE).max(1);
    let d = (x - p.x - POIGNEE).clamp(0, utile);
    (d * 100 / utile) as u8
}

/// Abscisse du bout du curseur pour une valeur 0..=100.
pub fn x_poignee(p: Boite, valeur: u8) -> i32 {
    let utile = (p.w - 2 * POIGNEE).max(1);
    p.x + POIGNEE + utile * valeur.min(100) as i32 / 100
}

/// L'action sous le pointeur, ou `None`. LA definition du survol et du clic.
pub fn action_sous(l: u32, barre: u32, x: i32, y: i32) -> Option<Action> {
    ACTIONS.iter().copied().find(|a| boite_action(l, barre, *a).contient(x, y))
}

/// Le pointeur est-il dans le panneau (ombre exclue) ?
pub fn dans_panneau(l: u32, barre: u32, x: i32, y: i32) -> bool {
    cadre(l, barre).contient(x, y)
}
