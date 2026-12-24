//! BOUCHAUD_DISQUE_D_ABORD_V1 : le second etage d'un slot. Il demande au
//! micrologiciel de redemarrer sur CE disque, puis lance le chargeur du noyau,
//! embarque dans ce fichier.
//!
//! # Pourquoi
//!
//! Le 2026-12-24, une cle portant un ancien Bouchaud OS etait branchee quand le
//! Trigkey a redemarre : le micrologiciel l'a preferee au disque interne, et la
//! machine a tourne sur l'ancien systeme.
//!
//! # Ce qu'il fait, et seulement depuis un disque NVMe ou SATA
//!
//!   * `BootNext` = l'entree qui vient de demarrer. Le micrologiciel la suit au
//!     prochain demarrage, une seule fois, avant tout ordre ; elle est reposee a
//!     chaque demarrage. Une cle branchee ne passe donc plus devant.
//!   * `BootOrder` : cette meme entree en tete, si elle n'y est pas deja.
//!
//! Demarrer sur une cle reste possible par le menu du micrologiciel, et le
//! micrologiciel y vient seul si le disque ne demarre plus. Aucune erreur ici
//! n'arrete le demarrage.
//!
//! Il vit dans le slot, pas sur l'ESP : une mise a jour l'apporte, et le retour
//! arriere A/B couvre son echec.
#![no_main]
#![no_std]

extern crate alloc;

#[path = "../ordre.rs"]
mod ordre;

use uefi::prelude::*;
use uefi::boot::{self, LoadImageSource};
use uefi::proto::device_path::{DevicePath, LoadedImageDevicePath};
use uefi::runtime::{self, VariableAttributes, VariableVendor};

/// Le chargeur du noyau (`bootloader` 0.11), donne a la construction.
static SUITE: &[u8] = include_bytes!(env!("BOUCHAUD_SUITE"));

fn sur_disque_interne(chemin: &DevicePath) -> bool {
    ordre::disque_interne(chemin.node_iter().map(|n| (n.device_type().0, n.sub_type().0)))
}

fn disque_d_abord() -> &'static str {
    let Ok(chemin) = boot::open_protocol_exclusive::<LoadedImageDevicePath>(boot::image_handle()) else { return "chemin" };
    if !sur_disque_interne(&chemin) { return "amovible"; }
    drop(chemin);
    let global = &VariableVendor::GLOBAL_VARIABLE;
    let attributs = VariableAttributes::NON_VOLATILE | VariableAttributes::BOOTSERVICE_ACCESS | VariableAttributes::RUNTIME_ACCESS;
    let Ok((courante, _)) = runtime::get_variable_boxed(cstr16!("BootCurrent"), global) else { return "sans-BootCurrent" };
    let Ok(courante) = <[u8; 2]>::try_from(&*courante) else { return "BootCurrent" };
    if runtime::set_variable(cstr16!("BootNext"), global, attributs, &courante).is_err() { return "BootNext-refuse"; }
    if let Ok((ancien, _)) = runtime::get_variable_boxed(cstr16!("BootOrder"), global) {
        if let Some(neuf) = ordre::en_tete(&ancien, courante) {
            if runtime::set_variable(cstr16!("BootOrder"), global, attributs, &neuf).is_err() { return "BootOrder-refuse"; }
        }
    }
    "ok"
}

fn suite() -> uefi::Result {
    let chemin = boot::open_protocol_exclusive::<LoadedImageDevicePath>(boot::image_handle())?;
    let enfant = boot::load_image(boot::image_handle(), LoadImageSource::FromBuffer { buffer: SUITE, file_path: Some(&*chemin) })?;
    drop(chemin);
    boot::start_image(enfant)
}

#[entry]
fn main() -> Status {
    if let Err(e) = uefi::helpers::init() { return e.status(); }
    uefi::println!("BOUCHAUD_DISQUE_D_ABORD resultat={}", disque_d_abord());
    match suite() { Ok(()) => Status::SUCCESS, Err(e) => e.status() }
}
