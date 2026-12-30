//! La rangee d'ilots du bas de l'ecran : geometrie PURE (BOUCHAUD_ILOTS_V1).
//!
//! Des plaques de verre separees, une par sujet, puis l'ilot des applications
//! (`dock`). La rangee entiere est centree. Quand la place manque, la memoire
//! puis le processeur s'effacent ; l'etat et la pastille restent toujours.
//!
//! L'interface vient de Smooth (github.com/fursonek/smooth), reprise avec
//! l'accord de ses auteurs : `third_party/smooth/PROVENANCE.md`.

use super::dock::{self, Boite, Contenu};

pub const HAUTEUR: i32 = 40;
/// Ecart entre deux ilots.
pub const ECART: i32 = 8;
/// Marge entre la rangee et les bords de l'ecran.
pub const MARGE: i32 = 12;
/// Rembourrage lateral d'un ilot.
pub const REMBOURRAGE: i32 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ilot { Processeur, Memoire, Etat, Pastille }

pub const ILOTS: [Ilot; 4] = [Ilot::Processeur, Ilot::Memoire, Ilot::Etat, Ilot::Pastille];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rangee {
    boites: [Boite; 4],
    /// Place prise a gauche du dock, ecarts compris.
    pub gauche: i32,
}

impl Rangee {
    /// Une rangee posee par un autre : la barre de Smooth.
    pub const fn posee(boites: [Boite; 4]) -> Rangee { Rangee { boites, gauche: 0 } }

    /// Vide (`w == 0`) quand l'ilot s'est efface.
    pub const fn boite(&self, i: Ilot) -> Boite { self.boites[i as usize] }

    /// L'ensemble des ilots visibles.
    pub fn cadre(&self) -> Boite {
        let vus = || self.boites.iter().filter(|b| b.w > 0);
        let x = vus().map(|b| b.x).min().unwrap_or(0);
        let droite = vus().map(|b| b.x + b.w).max().unwrap_or(0);
        Boite { x, y: self.boites[Ilot::Pastille as usize].y, w: droite - x, h: self.boites[Ilot::Pastille as usize].h.max(HAUTEUR) }
    }
}

/// `largeurs` : celles que le peintre demande, dans l'ordre de `ILOTS` ; nulle,
/// l'ilot n'est pas voulu.
pub fn agence(largeur: u32, hauteur: u32, largeurs: [i32; 4], contenu: Contenu) -> Rangee {
    let mut montre = largeurs.map(|l| l > 0);
    let place = |montre: &[bool; 4]| -> i32 {
        (0..4).filter(|&i| montre[i]).map(|i| largeurs[i] + ECART).sum()
    };
    for i in [Ilot::Memoire, Ilot::Processeur] {
        if place(&montre) + dock::largeur(contenu) > largeur as i32 - 2 * MARGE {
            montre[i as usize] = false;
        }
    }
    let gauche = place(&montre);
    let vu = dock::visible((largeur as i32 - gauche).max(0) as u32, contenu);
    let mut x = ((largeur as i32 - gauche - dock::largeur(vu)) / 2).max(0);
    let y = hauteur as i32 - dock::MARGE_BAS - (dock::HAUTEUR + HAUTEUR) / 2;
    let mut boites = [Boite::default(); 4];
    for i in 0..4 {
        if montre[i] {
            boites[i] = Boite { x, y, w: largeurs[i], h: HAUTEUR };
            x += largeurs[i] + ECART;
        }
    }
    Rangee { boites, gauche }
}
