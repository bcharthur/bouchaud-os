//! La couche de dessin de Smooth, sans Windows.
//!
//! Mêmes noms et mêmes signatures que `crates/compose` d'origine, pour que ses vues se compilent telles quelles.
//! Direct2D et DirectWrite sont remplacés par un tracé en mémoire (tiny-skia) et une pose de lettres maison.
//! Le sens de lecture de droite à gauche garde la mise en page miroir ; les polices livrées n'ont pas ces lettres.
pub mod painter;
mod police;
#[path = "../../../../../third_party/smooth/crates/compose/src/reading.rs"]
#[allow(dead_code)]
pub mod reading;

pub use painter::{Align, Bitmap, Painter, TextStyle};

use painter::Shared;
use std::cell::RefCell;
use std::rc::Rc;

/// Les polices, et de quoi dessiner dans une image.
pub struct Gfx {
    pub shared: Rc<Shared>,
}

impl Gfx {
    /// `icones` : la police des signes, aux codes de Segoe Fluent Icons.
    pub fn new(texte: &'static [u8], gras: &'static [u8], icones: &'static [u8]) -> Option<Rc<Gfx>> {
        Some(Rc::new(Gfx { shared: Rc::new(Shared::new(texte, gras, icones)?) }))
    }
    /// Une image BGRA prémultipliée de `w`×`h` pixels.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>, String> {
        let cible = RefCell::new(tiny_skia::Pixmap::new(w, h).ok_or("image vide ou trop grande")?);
        draw(&mut Painter::sur(&cible, &self.shared, scale));
        Ok(cible.into_inner().take())
    }
}
