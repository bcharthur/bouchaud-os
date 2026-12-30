//! BOUCHAUD_SMOOTH_V1 : l'interface de Smooth dans Bouchaud OS, hors du noyau.
//!
//! Les vues, l'état et la disposition sont les fichiers d'origine de `third_party/smooth`, compilés tels quels. Seuls le
//! dessin (`compose`) et l'accès au système (`platform`) sont d'ici.
#![allow(dead_code)]

extern crate alloc;

mod ask;
mod bureau;
mod icons;
mod jobs;
#[path = "../../../../third_party/smooth/crates/shell/src/layout.rs"]
mod layout;
/// Le format des notes d'une application native : la même lecture que le noyau.
#[path = "../../../../src/kernel/security/natif.rs"]
mod natif;
mod overlay;
#[cfg(feature = "rendu")]
mod rendu;
#[path = "../../../../third_party/smooth/crates/shell/src/search.rs"]
mod search;
#[path = "../../../../third_party/smooth/crates/shell/src/state.rs"]
mod state;
#[path = "../../../../third_party/smooth/crates/shell/src/ui.rs"]
mod ui;
#[path = "../../../../third_party/smooth/crates/shell/src/views/mod.rs"]
mod views;

use smooth_compose::Gfx;
use std::rc::Rc;

const TEXTE: &[u8] = include_bytes!("../../../../src/assets/fonts/Selawik.ttf");
const GRAS: &[u8] = include_bytes!("../../../../src/assets/fonts/Selawik-Semibold.ttf");
const SIGNES: &[u8] = include_bytes!("../polices/signes.ttf");

fn gfx() -> smooth_platform::Result<Rc<Gfx>> {
    Gfx::new(TEXTE, GRAS, SIGNES).ok_or("polices illisibles".into())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fait = match args.split_first() {
        #[cfg(feature = "rendu")]
        Some((mot, reste)) if mot == "rendu" => rendu::run(reste),
        Some((mot, [entree, sortie, reste @ ..])) if mot == "barre" => bureau::image(entree, sortie, reste),
        None => bureau::run(),
        _ => Err("usage : smooth [barre etat.txt sortie.png LARGEUR [x y]]".into()),
    };
    if let Err(e) = fait {
        eprintln!("SMOOTH_ECHEC {e}");
        std::process::exit(1);
    }
}
