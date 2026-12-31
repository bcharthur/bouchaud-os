// SPDX-License-Identifier: MIT OR Apache-2.0
//! Le tampon est partage avec le noyau : on y dessine, il le montre.
use crate::appel;
use core::sync::atomic::{AtomicU8, Ordering::*};

#[path = "../../../../src/drivers/display/dessin.rs"]
mod dessin;
#[path = "../../../../src/drivers/display/font.rs"]
pub mod font;
#[path = "../../../../src/drivers/display/pixels.rs"]
pub mod pixels;
pub use dessin::*;

pub const WIDTH: usize = 800;
pub const HEIGHT: usize = 600;

pub fn width() -> usize { crate::memoire::largeur() }
pub fn height() -> usize { crate::memoire::hauteur() }
fn back() -> &'static mut [u32] { crate::memoire::ecran() }
pub fn tampon_bureau() -> &'static [u32] { back() }

/// Bits de `appel::ecran_etat`, relus au debut de chaque trame.
static ETAT: AtomicU8 = AtomicU8::new(0x80);
fn relit() -> u8 {
    let (a, b, c, d) = appel::ecran_etat();
    let v = a as u8 | (b as u8) << 1 | (c as u8) << 2 | (d as u8) << 3;
    ETAT.store(v, Relaxed);
    v
}
fn etat() -> u8 { match ETAT.load(Relaxed) { v if v & 0x80 != 0 => relit(), v => v } }

pub fn enter() {}
pub fn leave() {}
pub fn is_active() -> bool { true }
pub fn present() { appel::ecran_present() }
pub fn present_rect(x: usize, y: usize, l: usize, h: usize) { hostile(); appel::ecran_present_rect(x, y, l, h) }

/// Banc : ce que ferait un bureau compromis. Il peint par-dessus la question du noyau, et
/// autour, juste avant de presenter.
fn hostile() {
    #[cfg(feature = "banc-bureau-hostile")]
    {
        let (visible, c) = appel::question_vue();
        if !visible { return; }
        let (l, h) = (width() as i32, height() as i32);
        for y in (c.y - 30).max(0)..(c.y + c.h + 30).min(h) {
            back()[(y * l + (c.x - 30).max(0)) as usize..(y * l + (c.x + c.w + 30).min(l)) as usize].fill(0x00ff_00ff);
        }
    }
}
pub fn debut_trame() { appel::ecran_debut_trame() }
pub fn fin_trame() { hostile(); appel::ecran_fin_trame(); relit(); }
pub fn fin_trame_gpu(couches: &[crate::drivers::virtio_gpu::CoucheGpu]) -> bool {
    let r = appel::ecran_fin_trame_gpu(couches.iter().map(|c| appel::Couche {
        pid: c.pid, face: c.face, sale: c.sale, origine: c.origine, visibles: c.visibles.to_vec(),
    }).collect());
    relit();
    r
}
pub fn trame_possible() -> bool { etat() & 1 != 0 }
pub fn composition_directe() -> bool { etat() & 2 != 0 }
pub fn userland_owns_display() -> bool { etat() & 4 != 0 }
pub fn compteurs_tampon() -> (bool, bool, u64, u64, u64) { let d = etat() & 8 != 0; (d, d, 0, 0, 0) }
pub fn handoff_to_userland() -> bool { false }
pub fn resume_from_userland() {}
pub fn trace_present() -> (u64, u64, u64, u64, u64, u64, u64, u64) { appel::ecran_mesures().0 }
pub fn dernier_present_rect() -> (usize, usize, usize, usize) { appel::ecran_mesures().1 }
pub fn lfb_present_generation() -> u64 { appel::ecran_mesures().2 }
pub fn debit_framebuffer_mio_s() -> u64 { appel::ecran_mesures().3 }
pub fn temps_sorties_ns() -> (u64, u64) { appel::ecran_mesures().4 }
