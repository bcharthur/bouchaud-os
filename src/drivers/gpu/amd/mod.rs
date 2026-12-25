//! Pilote du GPU AMD (Cezanne, `1002:1638`). Etapes et preuves :
//! `docs/current/PILOTE_AMD_3D.md`.
#[cfg(not(test))]
mod acces;
#[cfg(not(test))]
pub mod bureau;
pub mod calcul;
#[cfg(not(test))]
pub mod clients;
pub mod programmes;
pub mod gfx;
pub mod memoire;
pub mod psp;
#[cfg(not(test))]
mod releve;
pub mod sdma;
pub mod telemetrie;
pub mod espace;
pub mod triangle;
