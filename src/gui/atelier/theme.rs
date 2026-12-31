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
    /// La meme, au bas d'une plaque.
    pub verre_bas: u32,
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
    /// Fond du contenu d'une application, de sa barre laterale, d'un champ.
    pub contenu: u32,
    pub lateral: u32,
    pub champ: u32,
    /// Pastille de repos des boutons de fenetre.
    pub pastille: u32,
    /// Voile de survol.
    pub survol: u32,
    pub survol_opacite: u8,
    /// Accent Atelier.
    pub accent: u32,
    /// Texte et symboles poses sur l'accent.
    pub sur_accent: u32,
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
    encre: 0x1d1d1f,
    encre_douce: 0x55555a,
    encre_tenue: 0x8e8e93,
    verre: 0xf4f3f8,
    verre_bas: 0xeae8f2,
    verre_barre: 0xa8,
    verre_dock: 0xb0,
    verre_panneau: 0xc4,
    lisere: 0xffffff,
    lisere_opacite: 0xe0,
    filet: 0x000000,
    filet_opacite: 0x1e,
    carte: 0xffffff,
    carte_opacite: 0x90,
    titre_actif: 0xececee,
    titre_inactif: 0xf6f6f7,
    bordure_fenetre: 0xc6c6ca,
    separateur: 0xdcdce0,
    contenu: 0xffffff,
    lateral: 0xf2f2f5,
    champ: 0xffffff,
    pastille: 0xd1d1d6,
    survol: 0x000000,
    survol_opacite: 0x16,
    accent: 0x7a5af0,
    sur_accent: 0xffffff,
    danger: 0xe5484d,
    ombre: 0x000000,
    ombre_active: 0x3a,
    ombre_inactive: 0x1e,
    ombre_flottant: 0x2c,
    infobulle: 0x2c2c2e,
    infobulle_opacite: 0xe8,
    infobulle_encre: 0xffffff,
    indicateur: 0x1d1d1f,
};

/// Apparence sombre : verre fume, encre claire, accent plus lumineux.
pub const SOMBRE: Palette = Palette {
    encre: 0xf5f5f7,
    encre_douce: 0xb4b4ba,
    encre_tenue: 0x7c7c82,
    verre: 0x12121a,
    verre_bas: 0x0d0d14,
    verre_barre: 0xa4,
    verre_dock: 0x8c,
    verre_panneau: 0xb4,
    lisere: 0xffffff,
    lisere_opacite: 0x30,
    filet: 0x000000,
    filet_opacite: 0x60,
    carte: 0x3a3a48,
    carte_opacite: 0x9c,
    titre_actif: 0x2c2c2e,
    titre_inactif: 0x242426,
    bordure_fenetre: 0x48484b,
    separateur: 0x161618,
    contenu: 0x1e1e1f,
    lateral: 0x28282a,
    champ: 0x39393c,
    pastille: 0x4a4a4d,
    survol: 0xffffff,
    survol_opacite: 0x1a,
    accent: 0x8c7bff,
    sur_accent: 0x101014,
    danger: 0xf2555a,
    ombre: 0x000000,
    ombre_active: 0x6a,
    ombre_inactive: 0x40,
    ombre_flottant: 0x50,
    infobulle: 0xf5f5f7,
    infobulle_opacite: 0xec,
    infobulle_encre: 0x1c1c1e,
    indicateur: 0xf5f5f7,
};

/// Les trois pastilles de fenetre, identiques dans les deux apparences.
pub const FEU_ROUGE: u32 = 0xff5f57;
pub const FEU_JAUNE: u32 = 0xfebc2e;
pub const FEU_VERT: u32 = 0x28c840;
/// Le signe qui apparait dans la pastille survolee.
pub const FEU_SIGNE: u32 = 0x3a1a12;

/// La palette d'une apparence avant que le fond d'ecran n'ait donne son accent
/// (`couleur::palette`), et celle d'un fond gris.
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

/// BOUCHAUD_CONTRASTE_V1 : la meme palette, lisible par une vue basse. Textes au
/// moins a 7 pour 1 sur leur fond (WCAG AAA), traits francs, verre presque plein.
pub const fn renforcee(p: Palette, a: Apparence) -> Palette {
    let sombre = matches!(a, Apparence::Sombre);
    let encre = if sombre { 0xffffff } else { 0x000000 };
    Palette {
        encre,
        encre_douce: if sombre { 0xe4e4ea } else { 0x26262a },
        encre_tenue: if sombre { 0xb8b8c0 } else { 0x46464c },
        verre: if sombre { 0x08080c } else { 0xffffff },
        verre_bas: if sombre { 0x050508 } else { 0xf6f6fa },
        verre_barre: 0xf4,
        verre_dock: 0xf4,
        verre_panneau: 0xf7,
        lisere: encre,
        lisere_opacite: 0x90,
        filet: encre,
        filet_opacite: 0x90,
        bordure_fenetre: if sombre { 0xa8a8b0 } else { 0x4c4c52 },
        separateur: if sombre { 0x84848c } else { 0x6c6c72 },
        contenu: if sombre { 0x0a0a0d } else { 0xffffff },
        lateral: if sombre { 0x121216 } else { 0xf4f4f7 },
        champ: if sombre { 0x000000 } else { 0xffffff },
        survol: encre,
        survol_opacite: 0x34,
        infobulle: if sombre { 0x000000 } else { 0x101014 },
        infobulle_opacite: 0xf7,
        infobulle_encre: 0xffffff,
        indicateur: encre,
        ..p
    }
}

/// Ecart de luminance entre deux couleurs : le texte doit se detacher de sa
/// matiere (verifie par le test d'hote pour chaque apparence).
pub const fn contraste(a: u32, b: u32) -> u32 {
    let la = luminance(a);
    let lb = luminance(b);
    if la > lb { la - lb } else { lb - la }
}
