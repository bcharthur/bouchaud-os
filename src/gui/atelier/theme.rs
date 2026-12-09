//! Apparences d'Atelier 2 : claire et sombre (BOUCHAUD_ATELIER2_THEME_V1).
//!
//! Pur : aucune dependance au noyau, inclus tel quel par les tests d'hote.
//!
//! # Pourquoi une palette, et pas des constantes
//!
//! Les peintres du chrome (barre du haut, dock, menu, centre, infobulle,
//! fenetres) lisaient des constantes de `jetons` : une seule apparence etait
//! possible. Ils demandent desormais `palette()` -- la palette de l'apparence
//! COURANTE -- et la meme valeur ne peut pas diverger entre deux peintres.
//! `jetons` garde les valeurs independantes de l'apparence (rayons, espaces,
//! durees, corps) et les couleurs du contenu des applications natives.
//!
//! Une couleur est `0xRRGGBB` ; une opacite est un `u8` (0 transparent, 255
//! opaque). Une matiere translucide est le couple des deux.

/// L'apparence choisie dans le centre de controle (ou par
/// `BO_ATELIER_THEME=clair|sombre`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Apparence {
    Claire,
    Sombre,
}

/// Toutes les couleurs du chrome d'Atelier 2 pour une apparence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Palette {
    /// Texte principal sur verre.
    pub encre: u32,
    /// Texte secondaire.
    pub encre_douce: u32,
    /// Etats inactifs, pictogrammes au repos.
    pub encre_tenue: u32,
    /// Teinte du verre (barre, dock, menu, centre).
    pub verre: u32,
    /// Opacite du verre de la barre du haut.
    pub verre_barre: u8,
    /// Opacite du verre du dock.
    pub verre_dock: u8,
    /// Opacite des panneaux (menu, centre de controle).
    pub verre_panneau: u8,
    /// Liseré lumineux en haut d'une plaque de verre.
    pub lisere: u32,
    pub lisere_opacite: u8,
    /// Filet qui detache une plaque du fond.
    pub filet: u32,
    pub filet_opacite: u8,
    /// Cartes interieures du centre de controle.
    pub carte: u32,
    pub carte_opacite: u8,
    /// Barre de titre d'une fenetre active / inactive.
    pub titre_actif: u32,
    pub titre_inactif: u32,
    /// Filet de bordure d'une fenetre.
    pub bordure_fenetre: u32,
    /// Separateur entre barre de titre et contenu.
    pub separateur: u32,
    /// Pastille de repos des boutons de fenetre.
    pub pastille: u32,
    /// Voile de survol.
    pub survol: u32,
    pub survol_opacite: u8,
    /// Accent Atelier.
    pub accent: u32,
    /// Fermeture survolee, Eteindre.
    pub danger: u32,
    /// Ombres : teinte et opacites maximales au contact.
    pub ombre: u32,
    pub ombre_active: u8,
    pub ombre_inactive: u8,
    pub ombre_flottant: u8,
    /// Infobulle du dock.
    pub infobulle: u32,
    pub infobulle_opacite: u8,
    pub infobulle_encre: u32,
    /// Point « application ouverte » sous une icone du dock.
    pub indicateur: u32,
}

/// Apparence claire : verre blanc laiteux, encre ardoise.
pub const CLAIRE: Palette = Palette {
    encre: 0x1b1e2b,
    encre_douce: 0x515871,
    encre_tenue: 0x8a90a6,
    verre: 0xffffff,
    verre_barre: 0xa8,
    verre_dock: 0x9c,
    verre_panneau: 0xf6,
    lisere: 0xffffff,
    lisere_opacite: 0xe0,
    filet: 0x1b1e2b,
    filet_opacite: 0x1e,
    carte: 0xffffff,
    carte_opacite: 0xb0,
    titre_actif: 0xeceef4,
    titre_inactif: 0xf4f5f8,
    bordure_fenetre: 0xc9ccd8,
    separateur: 0xdfe1e9,
    pastille: 0xd9dce6,
    survol: 0x1b1e2b,
    survol_opacite: 0x16,
    accent: 0x5a55e0,
    danger: 0xe5484d,
    ombre: 0x12152e,
    ombre_active: 0x3a,
    ombre_inactive: 0x1e,
    ombre_flottant: 0x2c,
    infobulle: 0x1b1e2b,
    infobulle_opacite: 0xe8,
    infobulle_encre: 0xffffff,
    indicateur: 0x1b1e2b,
};

/// Apparence sombre : verre fume, encre claire, accent plus lumineux.
pub const SOMBRE: Palette = Palette {
    encre: 0xf1f2f7,
    encre_douce: 0xb4b8c9,
    encre_tenue: 0x7d8297,
    verre: 0x1a1c27,
    verre_barre: 0xa4,
    verre_dock: 0xa0,
    verre_panneau: 0xf6,
    lisere: 0xffffff,
    lisere_opacite: 0x30,
    filet: 0x000000,
    filet_opacite: 0x60,
    carte: 0x2a2d3c,
    carte_opacite: 0xc8,
    titre_actif: 0x2a2c38,
    titre_inactif: 0x22242e,
    bordure_fenetre: 0x3b3e4e,
    separateur: 0x1a1b23,
    pastille: 0x3d4050,
    survol: 0xffffff,
    survol_opacite: 0x1a,
    accent: 0x7c78ff,
    danger: 0xf2555a,
    ombre: 0x000000,
    ombre_active: 0x6a,
    ombre_inactive: 0x40,
    ombre_flottant: 0x50,
    infobulle: 0xf1f2f7,
    infobulle_opacite: 0xec,
    infobulle_encre: 0x16171f,
    indicateur: 0xf1f2f7,
};

/// La palette d'une apparence.
pub const fn de(apparence: Apparence) -> &'static Palette {
    match apparence {
        Apparence::Claire => &CLAIRE,
        Apparence::Sombre => &SOMBRE,
    }
}

/// Luminance relative approchee (0..=255), entiere.
pub const fn luminance(c: u32) -> u32 {
    let r = (c >> 16) & 0xff;
    let v = (c >> 8) & 0xff;
    let b = c & 0xff;
    (r * 299 + v * 587 + b * 114) / 1000
}

/// Ecart de luminance entre deux couleurs : le texte doit se detacher de sa
/// matiere (verifie par le test d'hote pour chaque apparence).
pub const fn contraste(a: u32, b: u32) -> u32 {
    let la = luminance(a);
    let lb = luminance(b);
    if la > lb { la - lb } else { lb - la }
}
