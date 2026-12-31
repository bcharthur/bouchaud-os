//! Assets graphiques Atelier embarques (BOUCHAUD_ATELIER_ASSETS_V1).
//!
//! Les fichiers viennent de `tools/assets/fabrique-atelier.py` ; leur
//! provenance, leur licence et leur empreinte sont dans
//! `src/assets/atelier/MANIFEST.json`, verifie par
//! `tools/verifie-assets-atelier.py`. Le noyau n'embarque QUE ce qu'il pose :
//! pas la bibliotheque Lucide, une poignee de glyphes deja rendus.
//!
//! Deux natures d'images :
//!   * les IMAGES (logo) se posent telles quelles, alpha compris ;
//!   * les SYMBOLES (glyphes Lucide blancs) sont des MASQUES : leur alpha est
//!     une couverture, teintee a la pose -- le meme glyphe sert sur verre
//!     clair et sur surface sombre.

use alloc::vec::Vec;
use crate::gui::framebuffer as fb;

/// Une image du systeme, preparee par `build.rs` depuis le PNG de ce nom
/// (BOUCHAUD_IMAGES_HORS_NOYAU_V1) : le noyau ne lit pas de PNG.
macro_rules! embarquee {
    ($chemin:expr) => { include_bytes!(concat!(env!("OUT_DIR"), "/atelier/", $chemin, ".img")).as_slice() };
}
pub(crate) use embarquee;

/// Des pixels `0xAARRGGBB` non premultiplies.
pub struct Image {
    pub largeur: usize,
    pub hauteur: usize,
    pub pixels: Vec<u32>,
}

/// Ouvre une image de `embarquee!` : largeur et hauteur (u16), puis les pixels
/// compresses. Rien d'autre que `build.rs` n'en ecrit.
pub fn ouvre(octets: &'static [u8]) -> Option<Image> {
    let (tete, flux) = octets.split_at_checked(4)?;
    let largeur = u16::from_le_bytes([tete[0], tete[1]]) as usize;
    let hauteur = u16::from_le_bytes([tete[2], tete[3]]) as usize;
    let brut = crate::net::encoding::inflate::inflate(flux, largeur * hauteur * 4).ok()?;
    if brut.len() != largeur * hauteur * 4 { return None; }
    let pixels = brut.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect();
    Some(Image { largeur, hauteur, pixels })
}

/// Marque Bouchaud OS (PROVISOIRE, voir `assets/atelier/sources/logo/`).
pub const LOGO_18: &[u8] = embarquee!("logo/bouchaud-os-18");
pub const LOGO_72: &[u8] = embarquee!("logo/bouchaud-os-72");
/// Glyphe Lucide `layout-grid`, 22 px : la cellule Applications du dock.
pub const SYMBOLE_GRILLE_22: &[u8] = embarquee!("symboles/layout-grid-22");

/// Glyphes Lucide de la barre du haut (16 px) et du centre de controle (18 px).
///
/// L'etat du reseau se lit par la FORME : prise Ethernet quand le lien porte
/// une adresse, prise debranchee quand il n'y a rien au bout, cercle d'alerte
/// quand le cable porte mais qu'aucune adresse n'a ete obtenue.
pub const SYMBOLE_ETHERNET_16: &[u8] = embarquee!("symboles/ethernet-port-16");
pub const SYMBOLE_ETHERNET_18: &[u8] = embarquee!("symboles/ethernet-port-18");
pub const SYMBOLE_DEBRANCHE_16: &[u8] = embarquee!("symboles/fluent-plug_disconnected-16");
pub const SYMBOLE_DEBRANCHE_18: &[u8] = embarquee!("symboles/unplug-18");
pub const SYMBOLE_ALERTE_16: &[u8] = embarquee!("symboles/circle-alert-16");
pub const SYMBOLE_ALERTE_18: &[u8] = embarquee!("symboles/circle-alert-18");
/// Ouvre le centre de controle.
pub const SYMBOLE_REGLAGES_16: &[u8] = embarquee!("symboles/fluent-options-16");
pub const SYMBOLE_ETEINDRE_18: &[u8] = embarquee!("symboles/fluent-power-18");
pub const SYMBOLE_REDEMARRER_18: &[u8] = embarquee!("symboles/fluent-arrow_counterclockwise-18");
pub const SYMBOLE_QUITTER_18: &[u8] = embarquee!("symboles/log-out-18");
pub const SYMBOLE_DIAGNOSTIC_18: &[u8] = embarquee!("symboles/fluent-pulse-18");
pub const SYMBOLE_SUIVANT_16: &[u8] = embarquee!("symboles/chevron-right-16");
pub const SYMBOLE_ECRAN_18: &[u8] = embarquee!("symboles/fluent-desktop-18");
pub const SYMBOLE_WIFI_16: &[u8] = embarquee!("symboles/fluent-wifi_1-16");
pub const SYMBOLE_WIFI_18: &[u8] = embarquee!("symboles/fluent-wifi_1-18");
pub const SYMBOLE_BLUETOOTH_18: &[u8] = embarquee!("symboles/fluent-bluetooth-18");
pub const SYMBOLE_SON_18: &[u8] = embarquee!("symboles/fluent-speaker_2-18");
pub const SYMBOLE_MUET_18: &[u8] = embarquee!("symboles/fluent-speaker_mute-18");
pub const SYMBOLE_LUNE_18: &[u8] = embarquee!("symboles/fluent-weather_moon-18");
pub const SYMBOLE_SOLEIL_18: &[u8] = embarquee!("symboles/fluent-weather_sunny-18");
pub const SYMBOLE_MUSIQUE_18: &[u8] = embarquee!("symboles/fluent-music_note_2-18");
pub const SYMBOLE_MOUVEMENT_18: &[u8] = embarquee!("symboles/fluent-sparkle-18");
pub const SYMBOLE_VERIFIER_18: &[u8] = embarquee!("symboles/fluent-arrow_sync-18");
pub const SYMBOLE_IMAGE_18: &[u8] = embarquee!("symboles/fluent-image-18");
pub const SYMBOLE_ENERGIE_18: &[u8] = embarquee!("symboles/fluent-flash-18");
pub const SYMBOLE_REGLAGES_18: &[u8] = embarquee!("symboles/fluent-settings-18");
pub const SYMBOLE_PROCESSEUR_16: &[u8] = embarquee!("symboles/fluent-developer_board-16");
pub const SYMBOLE_RECHERCHE_16: &[u8] = embarquee!("symboles/fluent-search-16");
pub const SYMBOLE_RECHERCHE_18: &[u8] = embarquee!("symboles/fluent-search-18");
pub const SYMBOLE_CLOCHE_18: &[u8] = embarquee!("symboles/fluent-alert-18");
pub const SYMBOLE_FERMER_16: &[u8] = embarquee!("symboles/fluent-dismiss-16");

/// Une image decodee, retenue.
struct Retenue {
    cle: usize,
    largeur: usize,
    hauteur: usize,
    pixels: Vec<u32>,
}

static mut RETENUES: Vec<Retenue> = Vec::new();

/// Decode (une fois) et rend l'image `octets`. `None` si elle est abimee.
fn retenue(octets: &'static [u8]) -> Option<&'static Retenue> {
    let cle = octets.as_ptr() as usize;
    // SAFETY : fil unique du gestionnaire de fenetres.
    unsafe {
        let r = &mut *core::ptr::addr_of_mut!(RETENUES);
        if let Some(i) = r.iter().position(|x| x.cle == cle) {
            return r.get(i);
        }
        let image = ouvre(octets)?;
        r.push(Retenue { cle, largeur: image.largeur, hauteur: image.hauteur,
            pixels: image.pixels });
        r.last()
    }
}

/// Dimensions d'une image embarquee.
pub fn dimensions(octets: &'static [u8]) -> Option<(usize, usize)> {
    retenue(octets).map(|r| (r.largeur, r.hauteur))
}

/// Pose une image, alpha compris, coin superieur gauche en `(x, y)`.
pub fn pose(octets: &'static [u8], x: usize, y: usize) {
    let Some((l, h)) = dimensions(octets) else { return };
    if !fb::decoupe_touche(x, y, l, h) {
        return;
    }
    let Some(r) = retenue(octets) else { return };
    for ligne in 0..r.hauteur {
        let debut = ligne * r.largeur;
        fb::blit_argb_span(x, y + ligne, &r.pixels[debut..debut + r.largeur]);
    }
}

/// Pose un MASQUE teinte de `couleur` : l'alpha du symbole devient la
/// couverture, multipliee par `opacite`.
pub fn pose_masque(octets: &'static [u8], x: usize, y: usize, couleur: u32, opacite: u8) {
    let Some((l, h)) = dimensions(octets) else { return };
    if !fb::decoupe_touche(x, y, l, h) {
        return;
    }
    let Some(r) = retenue(octets) else { return };
    for ligne in 0..r.hauteur {
        for colonne in 0..r.largeur {
            let a = (r.pixels[ligne * r.largeur + colonne] >> 24) * opacite as u32 / 255;
            if a != 0 {
                fb::blend_rgb(x + colonne, y + ligne, couleur, a as u8);
            }
        }
    }
}
