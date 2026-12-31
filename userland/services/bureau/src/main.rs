// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_BUREAU_RING3_V1 -- le bureau, hors du noyau.
//!
//! Les fenetres, le fond, les effets, la barre, le lanceur, la recherche, les polices et
//! les images se tiennent ici, dans un programme. C'est le meme code que `src/gui` : ce
//! que le bureau demandait au noyau par un appel direct passe par une table fermee
//! (`commun/bureau_table.rs`). Le noyau garde l'ecran, les entrees, les canaux des
//! applications, et tout ce qu'une personne confirme : mot de passe, autorisations,
//! installations. S'il tombe, les applications restent ouvertes et le noyau le relance.

#![allow(dead_code, unused_imports, unused_variables, unused_mut, static_mut_refs, non_camel_case_types, unexpected_cfgs)]

extern crate alloc;

pub const VERSION: &str = "bureau";
pub const PROFIL: &str = "bureau";

#[macro_export]
macro_rules! serial_println { ($($a:tt)*) => { $crate::appel::journal(::core::format_args!($($a)*)) } }
#[macro_export]
macro_rules! println { ($($a:tt)*) => { $crate::appel::journal(::core::format_args!($($a)*)) } }

#[macro_use]
#[path = "../../commun/paquet.rs"]
mod paquet;

mod appel;
mod memoire;

#[path = "../../../../src/gui/mod.rs"]
pub mod gui;

mod emprunts;
pub mod gfx;
mod raccords;
mod relais;
pub use raccords::{arch, drivers, fs, kernel, net, platform, shell, users};

fn main() {
    std::panic::set_hook(Box::new(|i| appel::journal(format_args!("BOUCHAUD_BUREAU_PANIQUE {}", i))));
    if let Err(e) = memoire::ouvre_ecran() {
        appel::journal(format_args!("BOUCHAUD_BUREAU_REFUSE {}", e));
        std::process::exit(3);
    }
    gui::window_manager::boucle();
    appel::bureau_pret(false);
    std::process::exit(0)
}
