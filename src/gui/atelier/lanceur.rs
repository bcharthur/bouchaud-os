//! Lanceur d'applications plein ecran : geometrie PURE
//! (BOUCHAUD_VISUELS_LANCEUR_V1), d'apres `shell/src/launchpad.rs` de BouchaudVisuels --
//! une grille de sept colonnes, centree, entre la barre du haut et le Dock.

use super::dock::Boite;

pub const COLONNES: i32 = 7;

/// Cote d'une icone selon la hauteur de la zone.
pub fn icone(zone: Boite) -> i32 {
    if zone.h >= 700 { 104 } else { 72 }
}

fn case(zone: Boite) -> (i32, i32) {
    ((zone.w / (COLONNES + 1)).min(180).max(1), icone(zone) + 62)
}

/// Case de l'application `i` parmi `n`.
pub fn cellule(zone: Boite, n: usize, i: usize) -> Boite {
    let (w, h) = case(zone);
    let rangees = (n as i32 + COLONNES - 1) / COLONNES;
    let x0 = zone.x + (zone.w - COLONNES * w) / 2;
    let y0 = zone.y + (zone.h - rangees * h) / 2;
    Boite { x: x0 + (i as i32 % COLONNES) * w, y: y0 + (i as i32 / COLONNES) * h, w, h }
}

/// L'application sous le pointeur. LA definition du survol et du clic.
pub fn case_sous(zone: Boite, n: usize, x: i32, y: i32) -> Option<usize> {
    (0..n).find(|i| cellule(zone, n, *i).contient(x, y))
}
