//! Geometrie pure de la capsule Atelier Pulse (premier increment).
//! Aucun acces au framebuffer, aucun allocateur, aucune horloge.

pub const MARGE: usize = 12;
pub const REMBOURRAGE: usize = 16;
pub const LARGEUR_MIN: usize = 112;
pub const LARGEUR_MAX: usize = 320;

/// Rend (x, largeur) d'une capsule centree, sans recouvrir les zones
/// existantes. Si la place manque, le peintre conserve l'ancienne disposition.
pub fn capsule(ecran: usize, gauche: usize, droite: usize, texte: usize)
    -> Option<(usize, usize)>
{
    let centre = ecran / 2;
    let a = centre.checked_sub(gauche.checked_add(MARGE)?)?;
    let b = droite.min(ecran).checked_sub(centre.checked_add(MARGE)?)?;
    let disponible = a.min(b).saturating_mul(2).min(LARGEUR_MAX);
    let souhaitee = texte.saturating_add(2 * REMBOURRAGE)
        .clamp(LARGEUR_MIN, LARGEUR_MAX);
    let largeur = souhaitee.min(disponible) & !1;
    if largeur < LARGEUR_MIN {
        return None;
    }
    Some((centre - largeur / 2, largeur))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsule_centree() {
        assert_eq!(capsule(1920, 200, 1500, 128), Some((880, 160)));
    }

    #[test]
    fn petit_ecran_sans_recouvrement() {
        assert_eq!(capsule(640, 280, 400, 200), None);
        assert_eq!(capsule(320, 320, 0, 1), None);
    }

    #[test]
    fn longue_chaine_bornee() {
        assert_eq!(capsule(1920, 200, 1500, usize::MAX), Some((800, 320)));
    }

    #[test]
    fn espace_asymetrique() {
        assert_eq!(capsule(800, 290, 760, 500), Some((302, 196)));
    }

    #[test]
    fn aucun_debordement() {
        assert_eq!(capsule(0, 0, 0, 0), None);
        assert_eq!(capsule(1920, usize::MAX, 1900, 100), None);
        for ecran in [320usize, 640, 1280, 1920, 3840] {
            for gauche in (0..=ecran).step_by(37) {
                for droite in [0, ecran / 2, ecran * 3 / 4, ecran] {
                    if let Some((x, w)) = capsule(ecran, gauche, droite, 1000) {
                        assert!(x >= gauche + MARGE);
                        assert!(x + w + MARGE <= droite);
                        assert_eq!(x + w / 2, ecran / 2);
                        assert!((LARGEUR_MIN..=LARGEUR_MAX).contains(&w));
                    }
                }
            }
        }
    }
}
