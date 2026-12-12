//! Centre Atelier : geometrie PURE du centre de controle
//! (BOUCHAUD_ATELIER_CENTRE_V1).
//!
//! # Ce que le centre a le droit de montrer
//!
//! Uniquement ce que le systeme sait faire ou sait dire. Chaque bloc correspond
//! a une information lue au runtime (reseau, affichage) ou a une action qui
//! existe deja ailleurs (redemarrer, eteindre, quitter le bureau -- les memes
//! chemins que le menu Applications). Ce qui n'a pas de pilote -- Wi-Fi, son,
//! theme sombre -- n'a PAS de bouton : une ligne dit qu'il est indisponible.
//! Un interrupteur qui ne commande rien serait un mensonge a l'ecran.
//!
//! # Pourquoi un module sans dessin
//!
//! Le peintre (`widgets::draw_centre`), le test de clic et l'invalidation du
//! survol lisent les MEMES boites. C'est la regle deja appliquee au menu
//! (BOUCHAUD_GUI_HOVER_CONTRAT_V1) et au dock : ce qui est surligne est ce qui
//! se declenche, et le harnais hote le verifie sans framebuffer.

use super::dock::Boite;

// BOUCHAUD_VISUELS_CENTRE_V1 : la grille Tahoe de BouchaudVisuels (`shell/src/central.rs`,
// `T_W`, `T_G`, `T_CAP`) -- des pilules et des ronds de verre poses
// directement sur le bureau, quatre colonnes.

/// Largeur du panneau.
pub const LARGEUR: u32 = 320;
/// Marge entre le panneau et le bord droit de l'ecran.
pub const MARGE_DROITE: i32 = 8;
/// Ecart entre la barre du haut et le panneau.
pub const ECART_BARRE: i32 = 6;
/// Rembourrage autour de la grille (place de l'ombre des tuiles).
pub const REMBOURRAGE: i32 = 10;
/// Ecart entre deux tuiles.
pub const ECART: i32 = 12;
/// Largeur d'une colonne.
pub const COLONNE: i32 = (LARGEUR as i32 - 2 * REMBOURRAGE - 3 * ECART) / 4;
/// Hauteur d'une rangee.
pub const RANGEE: i32 = 64;
/// Nombre de rangees.
const RANGEES: i32 = 7;
/// Rayon des grandes cartes ; les pilules et les ronds prennent la demi-hauteur.
pub const RAYON: u32 = 22;
/// Debord de l'ombre des tuiles, sur les quatre cotes.
pub const OMBRE: i32 = 8;

/// Les tuiles de la grille.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bloc {
    Reseau,
    /// BOUCHAUD_ATELIER_VERSION_V1 : version demarree et etat des mises a jour.
    Systeme,
    /// Etat du Bluetooth, lu du pilote.
    SansFil,
    /// Apparence : deux ronds (BOUCHAUD_ATELIER2_THEME_V1).
    Apparence,
    Animations,
    Diagnostic,
    Alimentation,
    /// Luminosite de l'affichage (logicielle) : curseur.
    Luminosite,
    /// Volume de sortie : sourdine + curseur (BOUCHAUD_ATELIER2_REGLAGES_V1).
    Volume,
    /// BOUCHAUD_SON_TEST_V1 : joue trois notes sur la sortie courante.
    TestSon,
}

/// (tuile, colonne, rangee, colonnes occupees, rangees occupees).
pub const BLOCS: [(Bloc, i32, i32, i32, i32); 10] = [
    (Bloc::Reseau, 0, 0, 2, 1),
    (Bloc::Systeme, 2, 0, 2, 2),
    (Bloc::SansFil, 0, 1, 2, 1),
    (Bloc::Apparence, 0, 2, 2, 1),
    (Bloc::Animations, 2, 2, 2, 1),
    (Bloc::Diagnostic, 0, 3, 1, 1),
    (Bloc::Alimentation, 1, 3, 3, 1),
    (Bloc::Luminosite, 0, 4, 4, 1),
    (Bloc::Volume, 0, 5, 4, 1),
    (Bloc::TestSon, 0, 6, 4, 1),
];

/// Ce qu'un clic dans le centre peut declencher. Rien d'autre n'est cliquable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Demande a l'agent OTA une verification immediate (non bloquante :
    /// un compteur que l'agent relit ; aucune installation, aucun redemarrage).
    VerifierMisesAJour,
    /// Affiche ou masque le compteur de trames dans la barre du haut.
    Diagnostic,
    /// Piste du volume : un clic fixe la valeur.
    VolumePiste,
    /// Icone haut-parleur : sourdine.
    VolumeMuet,
    /// Joue le son d'essai.
    TesterSon,
    /// Piste de la luminosite.
    LuminositePiste,
    /// Apparence du bureau : claire, sombre.
    ApparenceClaire,
    ApparenceSombre,
    /// Mouvement des fenetres : normal, reduit (fondu seul), aucun.
    AnimationsNormales,
    AnimationsReduites,
    AnimationsAucune,
    Redemarrer,
    Eteindre,
    /// Rend la main au shell (meme chemin que « Quitter » du menu).
    QuitterBureau,
}

pub const ACTIONS: [Action; 14] = [
    Action::VerifierMisesAJour,
    Action::Diagnostic,
    Action::VolumePiste, Action::VolumeMuet, Action::TesterSon, Action::LuminositePiste,
    Action::ApparenceClaire, Action::ApparenceSombre,
    Action::AnimationsNormales, Action::AnimationsReduites, Action::AnimationsAucune,
    Action::Redemarrer, Action::Eteindre, Action::QuitterBureau,
];

/// Les deux segments du reglage d'apparence, de gauche a droite.
pub const SEGMENTS_APPARENCE: [Action; 2] = [Action::ApparenceClaire, Action::ApparenceSombre];

/// Les trois segments du reglage de mouvement, de gauche a droite.
pub const SEGMENTS_ANIMATIONS: [Action; 3] =
    [Action::AnimationsNormales, Action::AnimationsReduites, Action::AnimationsAucune];

/// Largeur d'un segment du reglage de mouvement.
pub const SEGMENT_L: i32 = 44;
/// Hauteur des segments et des boutons dans une tuile.
pub const SEGMENT_H: i32 = 26;

/// Les trois boutons d'alimentation, de gauche a droite.
pub const ALIMENTATION: [Action; 3] =
    [Action::Redemarrer, Action::Eteindre, Action::QuitterBureau];

/// Hauteur totale du panneau.
pub const fn hauteur() -> u32 {
    (2 * REMBOURRAGE + RANGEES * RANGEE + (RANGEES - 1) * ECART) as u32
}

/// Cadre du panneau sur un ecran de largeur `l`, sous une barre de `barre` px.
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
    Boite {
        x,
        y,
        w: (c.x + c.w + OMBRE - x).max(0),
        h: (c.y + c.h + OMBRE - y).max(0),
    }
}

/// Boite d'une tuile.
pub fn bloc(l: u32, barre: u32, quel: Bloc) -> Boite {
    let c = cadre(l, barre);
    for (b, colonne, rangee, colonnes, rangees) in BLOCS {
        if b == quel {
            return Boite {
                x: c.x + REMBOURRAGE + colonne * (COLONNE + ECART),
                y: c.y + REMBOURRAGE + rangee * (RANGEE + ECART),
                w: colonnes * COLONNE + (colonnes - 1) * ECART,
                h: rangees * RANGEE + (rangees - 1) * ECART,
            };
        }
    }
    Boite { x: c.x, y: c.y, w: 0, h: 0 }
}

/// Le rond de rang `rang` dans une tuile qui en porte plusieurs cote a cote.
fn rond(a: Boite, rang: i32) -> Boite {
    Boite { x: a.x + rang * (COLONNE + ECART) + (COLONNE - RANGEE) / 2, y: a.y, w: RANGEE, h: RANGEE }
}

/// Boite cliquable d'une action.
pub fn boite_action(l: u32, barre: u32, action: Action) -> Boite {
    match action {
        Action::Diagnostic => rond(bloc(l, barre, Bloc::Diagnostic), 0),
        Action::VolumePiste => piste(bloc(l, barre, Bloc::Volume)),
        Action::TesterSon => bloc(l, barre, Bloc::TestSon),
        Action::LuminositePiste => piste(bloc(l, barre, Bloc::Luminosite)),
        Action::VolumeMuet => {
            let a = bloc(l, barre, Bloc::Volume);
            Boite { x: a.x + 12, y: a.y + 30, w: 30, h: 28 }
        }
        Action::ApparenceClaire | Action::ApparenceSombre => {
            let rang = SEGMENTS_APPARENCE.iter().position(|x| *x == action).unwrap_or(0) as i32;
            rond(bloc(l, barre, Bloc::Apparence), rang)
        }
        Action::VerifierMisesAJour => {
            let s = bloc(l, barre, Bloc::Systeme);
            Boite { x: s.x + 14, y: s.y + s.h - SEGMENT_H - 10, w: (s.w - 28).max(0), h: SEGMENT_H }
        }
        Action::AnimationsNormales | Action::AnimationsReduites | Action::AnimationsAucune => {
            let a = bloc(l, barre, Bloc::Animations);
            let rang = SEGMENTS_ANIMATIONS.iter().position(|x| *x == action).unwrap_or(0) as i32;
            let n = SEGMENTS_ANIMATIONS.len() as i32;
            let x0 = a.x + (a.w - n * SEGMENT_L) / 2;
            Boite { x: x0 + rang * SEGMENT_L, y: a.y + a.h - SEGMENT_H - 8, w: SEGMENT_L, h: SEGMENT_H }
        }
        _ => {
            let rang = ALIMENTATION.iter().position(|x| *x == action).unwrap_or(0) as i32;
            rond(bloc(l, barre, Bloc::Alimentation), rang)
        }
    }
}

/// Piste d'un curseur : sous le titre de la tuile, a droite de son glyphe.
pub fn piste(a: Boite) -> Boite {
    Boite { x: a.x + 46, y: a.y + 32, w: (a.w - 46 - 12).max(0), h: 24 }
}

/// Marge de la poignee a chaque bout de la piste.
pub const POIGNEE: i32 = 8;

/// Valeur 0..=100 d'un clic a l'abscisse `x` sur la piste `p` (bornee).
pub fn valeur_piste(p: Boite, x: i32) -> u8 {
    let utile = (p.w - 2 * POIGNEE).max(1);
    let d = (x - p.x - POIGNEE).clamp(0, utile);
    (d * 100 / utile) as u8
}

/// Abscisse du centre de la poignee pour une valeur 0..=100.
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

/// Zone cliquable de la barre du haut qui ouvre le centre : la grappe d'etat
/// de droite, de largeur `grappe` (mesuree par le peintre), plus un
/// rembourrage. Le peintre pose son voile de survol sur CETTE boite.
pub fn bouton_barre(l: u32, barre: u32, grappe: u32) -> Boite {
    let w = grappe as i32 + 2 * BOUTON_REMBOURRAGE;
    let x = (l as i32 - BOUTON_MARGE - w).max(0);
    Boite { x, y: BOUTON_HAUT, w, h: (barre as i32 - 2 * BOUTON_HAUT).max(0) }
}

/// Rembourrage horizontal du bouton de la barre.
pub const BOUTON_REMBOURRAGE: i32 = 8;
/// Marge entre le bouton et le bord droit.
pub const BOUTON_MARGE: i32 = 8;
/// Retrait vertical du bouton dans la barre.
pub const BOUTON_HAUT: i32 = 4;
