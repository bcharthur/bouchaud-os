//! Fond d'ecran (BOUCHAUD_WACOS_FOND_V1).
//!
//! « Soie » : une image 1920x1080 originale (`tools/assets/fond-soie.py`),
//! decodee une fois puis recadree « cover » a l'ecran. Si le decodage echoue,
//! le fond calcule (`ondes`) prend le relais.
//!
//! Une trame ne fait que recopier les lignes de sa decoupe.

extern crate alloc;

use alloc::vec::Vec;
use crate::gui::framebuffer as fb;
use super::theme::Apparence;

const SOIE: &[u8] = include_bytes!("../../assets/atelier/fond/soie-1920x1080.png");

/// (largeur, hauteur, apparence, pixels) du fond pret a l'ecran.
static mut CACHE: Option<(usize, usize, Apparence, Vec<u32>)> = None;

/// Peint le fond sous la decoupe courante.
pub fn dessine() {
    let (largeur, hauteur) = (fb::width(), fb::height());
    if largeur == 0 || hauteur == 0 {
        return;
    }
    let apparence = super::reglages::apparence();
    // SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
    let pixels = unsafe {
        let cache = &mut *core::ptr::addr_of_mut!(CACHE);
        let perime = !matches!(cache, Some((l, h, a, _))
            if *l == largeur && *h == hauteur && *a == apparence);
        if perime {
            // L'ancien d'abord : deux fonds 2560x1600 pesent 32 Mio.
            *cache = None;
            *cache = Some((largeur, hauteur, apparence, prepare(largeur, hauteur, apparence)));
        }
        match cache {
            Some((_, _, _, p)) => &*p,
            None => return,
        }
    };
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let cx1 = cx1.min(largeur);
    if cx1 <= cx0 {
        return;
    }
    let mut ecrits = 0u64;
    for y in cy0..cy1.min(hauteur) {
        let destination = fb::ligne_mut(cx0, y, cx1 - cx0);
        let n = destination.len();
        if n == 0 {
            continue;
        }
        let debut = y * largeur + cx0;
        destination.copy_from_slice(&pixels[debut..debut + n]);
        ecrits += n as u64;
    }
    fb::note_pixels_dessines(ecrits);
}

fn prepare(largeur: usize, hauteur: usize, apparence: Apparence) -> Vec<u32> {
    let debut = crate::kernel::timer::monotonic_ms();
    let (pixels, source, nom) = match crate::gui::png::decode(SOIE) {
        Some(image) => {
            let pixels = if image.largeur == largeur && image.hauteur == hauteur {
                image.pixels.iter().map(|p| p & 0x00ff_ffff).collect()
            } else {
                super::echelle::couvre(&image.pixels, image.largeur, image.hauteur, largeur, hauteur)
            };
            (pixels, "image", "soie")
        }
        None => {
            let (pixels, nom) = super::ondes::genere(largeur, hauteur, apparence);
            (pixels, "procedural", nom)
        }
    };
    crate::serial_println!(
        "BOUCHAUD_ATELIER_FOND source={} variante={} ecran={}x{} ms={} ram_kio={}",
        source, nom, largeur, hauteur,
        crate::kernel::timer::monotonic_ms().saturating_sub(debut),
        pixels.len() * 4 / 1024);
    pixels
}
