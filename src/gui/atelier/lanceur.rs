//! La carte des applications : geometrie PURE (BOUCHAUD_ILOTS_V1).
//!
//! Une carte de verre au-dessus de l'ilot des applications : la recherche en
//! haut, la grille au centre, les reglages et l'arret en bas.

use super::dock::Boite;

pub const COLONNES: i32 = 6;
pub const CASE_L: i32 = 108;
pub const CASE_H: i32 = 92;
pub const ICONE: i32 = 48;
pub const MARGE: i32 = 18;
pub const CHAMP_H: i32 = 46;
/// Du haut de la carte a la grille : la recherche et le titre.
const TETE: i32 = MARGE + CHAMP_H + 40;
/// Sous la grille : la rangee de boutons.
const PIED: i32 = 58;
/// Ecart entre la carte et la rangee d'ilots.
pub const ECART: i32 = 8;
pub const RAYON: u32 = 28;
/// Boutons du bas, de gauche a droite.
pub const BOUTONS: [&str; 4] = ["Réglages", "Mettre en veille", "Redémarrer", "Éteindre"];

fn rangees(n: usize, colonnes: i32) -> i32 { (n as i32 + colonnes - 1) / colonnes }

/// La carte de `n` applications, centree sur `axe`, au-dessus de `bas`. Elle
/// s'elargit quand les rangees ne tiendraient pas en hauteur.
pub fn carte(largeur: i32, bas: i32, axe: i32, n: usize) -> Boite {
    let haut_pour = |c: i32| TETE + rangees(n, c) * CASE_H + PIED;
    let mut c = COLONNES;
    while haut_pour(c) > bas - 2 * ECART && (c + 1) * CASE_L + 2 * MARGE <= largeur - 2 * ECART {
        c += 1;
    }
    let (w, h) = (c * CASE_L + 2 * MARGE, haut_pour(c));
    Boite { x: (axe - w / 2).clamp(ECART, (largeur - ECART - w).max(ECART)), y: (bas - ECART - h).max(ECART), w, h }
}

pub fn champ(carte: Boite) -> Boite {
    Boite { x: carte.x + MARGE, y: carte.y + MARGE, w: carte.w - 2 * MARGE, h: CHAMP_H }
}

/// Case de l'application `i`.
pub fn cellule(carte: Boite, i: usize) -> Boite {
    let c = ((carte.w - 2 * MARGE) / CASE_L).max(1);
    Boite { x: carte.x + MARGE + (i as i32 % c) * CASE_L, y: carte.y + TETE + (i as i32 / c) * CASE_H, w: CASE_L, h: CASE_H }
}

/// L'application sous le pointeur. LA definition du survol et du clic.
pub fn case_sous(carte: Boite, n: usize, x: i32, y: i32) -> Option<usize> {
    (0..n).find(|i| cellule(carte, *i).contient(x, y))
}

pub fn bouton(carte: Boite, i: usize) -> Boite {
    const L: i32 = 112;
    let x = carte.x + carte.w - MARGE - (BOUTONS.len() - i) as i32 * (L + 8) + 8;
    Boite { x, y: carte.y + carte.h - PIED + 8, w: L, h: 34 }
}

pub fn bouton_sous(carte: Boite, x: i32, y: i32) -> Option<usize> {
    (0..BOUTONS.len()).find(|&i| bouton(carte, i).contient(x, y))
}
