//! Spotlight : correspondance et geometrie PURES (BOUCHAUD_VISUELS_RECHERCHE_V1),
//! d'apres `shell/src/spotlight.rs` de BouchaudVisuels : une barre arrondie au tiers haut
//! de l'ecran, les resultats dessous.

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use super::dock::Boite;

pub const LARGEUR: i32 = 640;
pub const BARRE: i32 = 56;
pub const LIGNE: i32 = 40;
/// Marge interieure sous la derniere ligne.
pub const PIED: i32 = 8;
pub const MAX_RESULTATS: usize = 7;

/// Minuscules sans accents : « Téléchargements » se trouve en tapant « tele ».
pub fn plie(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Qualite d'une correspondance : 0 debut du nom, 1 debut d'un mot, 2 ailleurs.
/// `requete` est deja pliee.
pub fn rang(requete: &str, nom: &str) -> Option<u8> {
    if requete.is_empty() {
        return None;
    }
    let nom = plie(nom);
    let position = nom.find(requete)?;
    Some(if position == 0 {
        0
    } else if nom.split(|c: char| !c.is_alphanumeric()).any(|mot| mot.starts_with(requete)) {
        1
    } else {
        2
    })
}

/// Les meilleurs `(nom, mots-cles)` pour `requete`, dans l'ordre : qualite, puis ordre
/// donne (les applications sont fournies avant les fichiers). Un nom passe devant un
/// mot-cle : « veille » met en veille, avant d'ouvrir Énergie qui en parle.
pub fn meilleurs<'a>(requete: &str, noms: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<usize> {
    let requete = plie(requete.trim());
    let mut trouves: Vec<(u8, usize)> = noms.enumerate()
        .filter_map(|(i, (nom, mots))| {
            let par_mot = || rang(&requete, &alloc::format!("{nom} {mots}")).map(|r| r + 3);
            rang(&requete, nom).or_else(par_mot).map(|r| (r, i))
        })
        .collect();
    trouves.sort();
    trouves.truncate(MAX_RESULTATS);
    trouves.into_iter().map(|(_, i)| i).collect()
}

/// Le panneau portant `n` resultats.
pub fn panneau(l: i32, h: i32, n: usize) -> Boite {
    let w = LARGEUR.min(l - 32);
    let corps = if n == 0 { 0 } else { n as i32 * LIGNE + PIED };
    Boite { x: (l - w) / 2, y: h * 22 / 100, w, h: BARRE + corps }
}

/// La ligne du resultat `i`.
pub fn ligne(l: i32, h: i32, i: usize) -> Boite {
    let p = panneau(l, h, MAX_RESULTATS);
    Boite { x: p.x + 8, y: p.y + BARRE + i as i32 * LIGNE, w: p.w - 16, h: LIGNE }
}

/// Le resultat sous le pointeur. LA definition du survol et du clic.
pub fn ligne_sous(l: i32, h: i32, n: usize, x: i32, y: i32) -> Option<usize> {
    (0..n).find(|&i| ligne(l, h, i).contient(x, y))
}
