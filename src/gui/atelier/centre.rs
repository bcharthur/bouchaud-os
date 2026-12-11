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

/// Largeur du panneau.
pub const LARGEUR: u32 = 320;
/// Marge entre le panneau et le bord droit de l'ecran.
pub const MARGE_DROITE: i32 = 8;
/// Ecart entre la barre du haut et le panneau.
pub const ECART_BARRE: i32 = 6;
/// Rembourrage interieur.
pub const REMBOURRAGE: i32 = 10;
/// Ecart vertical entre deux blocs.
pub const ECART: i32 = 6;
/// Rayon du panneau.
pub const RAYON: u32 = 14;
/// Rayon des blocs interieurs.
pub const RAYON_BLOC: u32 = 10;
/// Debord de l'ombre du panneau, sur les quatre cotes.
pub const OMBRE: i32 = 8;

/// Les blocs, de haut en bas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bloc {
    Titre,
    /// BOUCHAUD_ATELIER_VERSION_V1 : version demarree et etat des mises a jour.
    Systeme,
    Reseau,
    Diagnostic,
    /// Volume de sortie : sourdine + curseur (BOUCHAUD_ATELIER2_REGLAGES_V1).
    Volume,
    /// Luminosite de l'affichage (logicielle) : curseur.
    Luminosite,
    /// Apparence : claire ou sombre (BOUCHAUD_ATELIER2_THEME_V1).
    Apparence,
    Animations,
    Indisponibles,
    Alimentation,
}

/// Hauteur de chaque bloc, dans l'ordre d'affichage.
pub const BLOCS: [(Bloc, u32); 10] = [
    (Bloc::Titre, 20),
    (Bloc::Systeme, 84),
    (Bloc::Reseau, 58),
    (Bloc::Diagnostic, 44),
    (Bloc::Volume, 44),
    (Bloc::Luminosite, 44),
    (Bloc::Apparence, 44),
    (Bloc::Animations, 44),
    (Bloc::Indisponibles, 34),
    (Bloc::Alimentation, 62),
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

pub const ACTIONS: [Action; 13] = [
    Action::VerifierMisesAJour,
    Action::Diagnostic,
    Action::VolumePiste, Action::VolumeMuet, Action::LuminositePiste,
    Action::ApparenceClaire, Action::ApparenceSombre,
    Action::AnimationsNormales, Action::AnimationsReduites, Action::AnimationsAucune,
    Action::Redemarrer, Action::Eteindre, Action::QuitterBureau,
];

/// Les deux segments du reglage d'apparence, de gauche a droite.
pub const SEGMENTS_APPARENCE: [Action; 2] = [Action::ApparenceClaire, Action::ApparenceSombre];

/// Les trois segments du reglage de mouvement, de gauche a droite.
pub const SEGMENTS_ANIMATIONS: [Action; 3] =
    [Action::AnimationsNormales, Action::AnimationsReduites, Action::AnimationsAucune];

/// Largeur du bouton « Verifier » du bloc Systeme.
pub const BOUTON_VERIFIER_L: i32 = 76;

/// Largeur d'un segment du reglage de mouvement.
pub const SEGMENT_L: i32 = 64;
/// Hauteur des segments.
pub const SEGMENT_H: i32 = 26;

/// Les trois boutons d'alimentation, de gauche a droite.
pub const ALIMENTATION: [Action; 3] =
    [Action::Redemarrer, Action::Eteindre, Action::QuitterBureau];

/// Hauteur totale du panneau.
pub const fn hauteur() -> u32 {
    let mut h = 2 * REMBOURRAGE as u32;
    let mut i = 0;
    while i < BLOCS.len() {
        h += BLOCS[i].1;
        if i > 0 {
            h += ECART as u32;
        }
        i += 1;
    }
    h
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

/// Boite d'un bloc.
pub fn bloc(l: u32, barre: u32, quel: Bloc) -> Boite {
    let c = cadre(l, barre);
    let mut y = c.y + REMBOURRAGE;
    let x = c.x + REMBOURRAGE;
    let w = (c.w - 2 * REMBOURRAGE).max(0);
    for (b, h) in BLOCS {
        if b == quel {
            return Boite { x, y, w, h: h as i32 };
        }
        y += h as i32 + ECART;
    }
    Boite { x, y, w: 0, h: 0 }
}

/// Boite cliquable d'une action.
pub fn boite_action(l: u32, barre: u32, action: Action) -> Boite {
    match action {
        Action::Diagnostic => bloc(l, barre, Bloc::Diagnostic),
        Action::VolumePiste => piste(bloc(l, barre, Bloc::Volume)),
        Action::LuminositePiste => piste(bloc(l, barre, Bloc::Luminosite)),
        Action::VolumeMuet => {
            let a = bloc(l, barre, Bloc::Volume);
            Boite { x: a.x + 6, y: a.y + (a.h - 28) / 2, w: 30, h: 28 }
        }
        Action::ApparenceClaire | Action::ApparenceSombre => {
            let a = bloc(l, barre, Bloc::Apparence);
            let rang = SEGMENTS_APPARENCE.iter().position(|x| *x == action).unwrap_or(0) as i32;
            let n = SEGMENTS_APPARENCE.len() as i32;
            let x0 = a.x + a.w - 8 - n * SEGMENT_L;
            Boite { x: x0 + rang * SEGMENT_L, y: a.y + (a.h - SEGMENT_H) / 2, w: SEGMENT_L, h: SEGMENT_H }
        }
        Action::VerifierMisesAJour => {
            let s = bloc(l, barre, Bloc::Systeme);
            Boite { x: s.x + s.w - 8 - BOUTON_VERIFIER_L, y: s.y + 8, w: BOUTON_VERIFIER_L, h: SEGMENT_H }
        }
        Action::AnimationsNormales | Action::AnimationsReduites | Action::AnimationsAucune => {
            let a = bloc(l, barre, Bloc::Animations);
            let rang = SEGMENTS_ANIMATIONS.iter().position(|x| *x == action).unwrap_or(0) as i32;
            let n = SEGMENTS_ANIMATIONS.len() as i32;
            let x0 = a.x + a.w - 8 - n * SEGMENT_L;
            Boite { x: x0 + rang * SEGMENT_L, y: a.y + (a.h - SEGMENT_H) / 2, w: SEGMENT_L, h: SEGMENT_H }
        }
        _ => {
            let a = bloc(l, barre, Bloc::Alimentation);
            let rang = ALIMENTATION.iter().position(|x| *x == action).unwrap_or(0) as i32;
            let n = ALIMENTATION.len() as i32;
            let largeur = ((a.w - (n - 1) * ECART) / n).max(0);
            Boite { x: a.x + rang * (largeur + ECART), y: a.y, w: largeur, h: a.h }
        }
    }
}

/// Piste d'un curseur : a droite de l'icone, avec une marge pour la poignee.
pub fn piste(a: Boite) -> Boite {
    Boite { x: a.x + 46, y: a.y + (a.h - 24) / 2, w: (a.w - 46 - 14).max(0), h: 24 }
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
