//! BOUCHAUD_IMAGES_HORS_NOYAU_V1 -- l'icone d'un paquet, en pixels.
//!
//! Le bureau vit dans le noyau : il ne lit pas les images d'un editeur. Le PNG du
//! paquet est ouvert ICI, apres que l'installation est validee, et ses pixels
//! sont poses a cote (`.icone`, un nom qu'un paquet n'a pas le droit de porter).
//! Une image illisible ne laisse rien : le lanceur montre alors l'initiale.

use bouchaud_pkg_core::installateur::{self as inst, Emplacements, Stockage};
use bouchaud_pkg_core::manifeste;

#[allow(dead_code)]
#[path = "../../../../src/net/encoding/inflate.rs"]
pub mod inflate;
#[allow(dead_code)]
#[path = "../../../libs/image/png.rs"]
mod png;
#[allow(dead_code)]
#[path = "../../../../src/gui/icone_image.rs"]
mod icone_image;

/// `natif::ICONE_COTE` du noyau.
const COTE: usize = 64;
const PNG_MAX: usize = 512 * 1024;
/// Un PNG de quelques octets peut annoncer une image immense.
const COTE_MAX: u32 = 1024;

/// Les pixels RVBA de ce PNG, `COTE` de cote ; `None` s'il est illisible.
pub fn pixels(octets: &[u8]) -> Option<Vec<u8>> {
    let cote = |i: usize| Some(u32::from_be_bytes(octets.get(i..i + 4)?.try_into().ok()?));
    if octets.len() > PNG_MAX || cote(16)? > COTE_MAX || cote(20)? > COTE_MAX { return None; }
    let image = png::decode(octets)?;
    let icone = icone_image::rend(&image.pixels, image.largeur, image.hauteur, COTE, None);
    Some(icone.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect())
}

/// Prepare celles qui manquent. L'installation est deja faite : un echec ici
/// n'est dit que dans le journal.
pub fn prepare<S: Stockage>(st: &S, e: &Emplacements) {
    let Ok(etat) = inst::lit_etat(st, e) else { return };
    for i in etat.tous() {
        let dossier = format!("{}/{}", e.racine, i.id);
        let pose = format!("{dossier}/.icone");
        if std::path::Path::new(&pose).exists() { continue; }
        let Some(source) = st.lit(&format!("{dossier}/.manifeste")).and_then(|m| manifeste::analyse(&m).ok()).and_then(|p| p.icone) else { continue };
        let Some(octets) = st.lit(&format!("{dossier}/{source}")) else { continue };
        let Some(pixels) = pixels(&octets) else {
            println!("BOUCHAUD_PKG_ICONE id={} statut=illisible", i.id);
            continue;
        };
        let neuf = format!("{pose}.neuf");
        let fait = std::fs::write(&neuf, pixels).and_then(|_| std::fs::rename(&neuf, &pose));
        println!("BOUCHAUD_PKG_ICONE id={} statut={}", i.id, if fait.is_ok() { "prete" } else { "echec" });
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    const VRAIE: &[u8] = include_bytes!("../../../../src/assets/atelier/apps/notes-104.png");

    #[test]
    fn une_vraie_image_donne_une_icone() {
        let p = pixels(VRAIE).unwrap();
        assert_eq!(p.len(), COTE * COTE * 4);
        assert!(p.chunks_exact(4).any(|p| p[3] == 255) && p[3] == 0, "centre opaque, coin transparent");
    }

    #[test]
    fn un_fichier_abime_ne_donne_rien_et_ne_plante_pas() {
        assert!(pixels(b"PNGDATA").is_none() && pixels(&[]).is_none());
        for coupe in 0..VRAIE.len() { let _ = pixels(&VRAIE[..coupe]); }
        for i in 0..VRAIE.len() {
            let mut v = VRAIE.to_vec();
            v[i] ^= 0xff;
            if let Some(p) = pixels(&v) { assert_eq!(p.len(), COTE * COTE * 4); }
        }
    }

    #[test]
    fn une_image_annoncee_immense_est_refusee_sans_etre_lue() {
        let mut v = VRAIE.to_vec();
        v[16..24].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
        assert!(pixels(&v).is_none());
    }
}
