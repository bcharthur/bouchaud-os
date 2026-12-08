//! Fond d'ecran Atelier 2 : « Ondes », genere par le code
//! (BOUCHAUD_ATELIER2_FOND_PROCEDURAL_V1).
//!
//! Aucun asset : un champ de couleur (degrade et halos flous), puis des rubans
//! translucides et des filets de lumiere traces par vibe-gfx. Deux variantes,
//! une par apparence : « Aube » (claire) et « Nuit » (sombre). Identite
//! Bouchaud originale ; la photographie « summer 1am » n'est plus embarquee.
//!
//! # Calcule une fois, recopie ensuite
//!
//! A la premiere trame (et a chaque changement d'apparence ou de resolution) :
//!   1. champ de couleur au 1/16 de l'ecran : degrade vertical + halos, flou de
//!      boite entier (trois passes, presque gaussien) ;
//!   2. demi-resolution : champ agrandi en bilineaire, rubans et filets
//!      anticrenels (chemins vibe-gfx) ;
//!   3. pleine resolution : agrandissement bilineaire, grain d'un niveau pour
//!      casser les bandes du degrade, alpha retire.
//! Une trame ne fait ensuite que recopier les lignes de sa decoupe, comme
//! avant. Le journal publie la variante, la duree et la memoire retenue
//! (`BOUCHAUD_ATELIER_FOND`).

extern crate alloc;

use alloc::vec::Vec;
use crate::gui::framebuffer as fb;
use super::theme::Apparence;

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
    let (pixels, nom) = super::ondes::genere(largeur, hauteur, apparence);
    crate::serial_println!(
        "BOUCHAUD_ATELIER_FOND source=procedural variante={} ecran={}x{} ms={} ram_kio={}",
        nom, largeur, hauteur,
        crate::kernel::timer::monotonic_ms().saturating_sub(debut),
        pixels.len() * 4 / 1024);
    pixels
}
