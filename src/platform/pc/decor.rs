//! Le decor du premier ecran : ses couleurs et ses places, au demarrage comme a l'extinction.

/// Couleur du fond a la ligne `y` : le fond du prechargeur (`FOND_DEMARRAGE`,
/// meme teinte, pour que le passage de relais ne clignote pas) sur le haut de
/// l'ecran, puis un crepuscule violet qui monte doucement vers le bas.
pub const FOND_DEMARRAGE: u32 = 0x000D_1117;
pub const FOND_BAS: u32 = 0x0017_142C;

/// La marque de la barre du haut, en grand (`tools/assets/marque.sh`).
pub const COTE_MARQUE: u32 = 128;

/// Ou se posent la marque et la jauge : au demarrage comme a l'extinction.
pub fn place_marque(largeur: u32, hauteur: u32) -> (u32, u32) {
    (largeur.saturating_sub(COTE_MARQUE) / 2, (hauteur / 2).saturating_sub(COTE_MARQUE + 12))
}
pub fn place_jauge(largeur: u32, hauteur: u32) -> (u32, u32, u32, u32) {
    let l = 240.min(largeur);
    ((largeur - l) / 2, hauteur / 2 + 56, l, 6)
}

pub fn fond_a(y: u32, hauteur: u32) -> u32 {
    let h = hauteur.max(1);
    let debut = h * 2 / 5;
    if y <= debut {
        return FOND_DEMARRAGE;
    }
    melange(FOND_DEMARRAGE, FOND_BAS, (y - debut).min(h - debut) * 255 / (h - debut).max(1))
}

/// Melange deux couleurs, `t` sur 255.
pub fn melange(a: u32, b: u32, t: u32) -> u32 {
    let c = |sh: u32| (((a >> sh) & 255) * (255 - t) + ((b >> sh) & 255) * t) / 255;
    (c(16) << 16) | (c(8) << 8) | c(0)
}
