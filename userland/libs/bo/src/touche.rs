//! Les codes logiques de touche du bureau (`window_manager::touche`).

pub const CARACTERE: u32 = 0;
pub const ENTREE: u32 = 1;
pub const RETOUR: u32 = 2;
pub const TABULATION: u32 = 3;
pub const HAUT: u32 = 4;
pub const BAS: u32 = 5;
pub const GAUCHE: u32 = 6;
pub const DROITE: u32 = 7;
pub const ECHAP: u32 = 8;
pub const DEBUT: u32 = 9;
pub const FIN: u32 = 10;
pub const PAGE_HAUT: u32 = 11;
pub const PAGE_BAS: u32 = 12;
pub const SUPPRIMER: u32 = 13;
pub const INSERER: u32 = 14;
/// F1 a F12 ; le numero est dans `unicode`.
pub const FONCTION: u32 = 15;
pub const MENU: u32 = 16;

/// Le bit de Ctrl dans les modificateurs.
pub const CTRL: u32 = 2;

use crate::saisie::Geste;

/// Le geste d'edition que porte une touche, pour [`crate::saisie::Saisie`].
pub fn geste(code: u32, unicode: u32) -> Option<Geste> {
    Some(match code {
        CARACTERE => Geste::Caractere(char::from_u32(unicode).filter(|c| !c.is_control())?),
        RETOUR => Geste::Retour,
        SUPPRIMER => Geste::Supprimer,
        GAUCHE => Geste::Gauche,
        DROITE => Geste::Droite,
        DEBUT => Geste::Debut,
        FIN => Geste::Fin,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    /// Les codes sont ceux du bureau, lus dans sa source.
    #[test]
    fn les_codes_sont_ceux_du_bureau() {
        let wm = include_str!("../../../../src/gui/window_manager.rs");
        let bloc = &wm[wm.find("mod touche {").unwrap()..];
        let bloc = &bloc[..bloc.find("\n}").unwrap()];
        let ici = include_str!("touche.rs");
        let mut vus = 0;
        for l in ici.lines().take_while(|l| !l.starts_with("#[cfg(test)]")) {
            if l.starts_with("pub const ") && !l.contains(" CTRL:") {
                assert!(bloc.contains(l), "le bureau ne declare pas « {l} »");
                vus += 1;
            }
        }
        assert_eq!(vus, 17);
    }
}
