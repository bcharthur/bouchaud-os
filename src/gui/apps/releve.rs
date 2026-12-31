//! Ce qu'Insights affiche (`/proc/bouchaud/services`), en lecture seule.
//!
//! L'application le demande une fois par seconde. Le registre est copie, puis
//! son verrou rendu : la mise en texte ne bloque aucune publication.

use crate::kernel::services::{self, registre::{Entree, SERVICES_MAX}, texte::{ecris, Systeme}};
use alloc::vec::Vec;

pub(crate) fn services() -> Vec<u8> {
    services::publie_les_indicateurs();
    crate::gui::services::releve_si_du();
    let mut entrees = alloc::vec![Entree::vide(); SERVICES_MAX];
    let n = services::instantane(&mut entrees);
    let (tas_utilise, _, tas_total) = crate::kernel::heap::stats();
    let (touches_client, touches_bureau, plein_ecran) = crate::gui::window_manager::stats_entree();
    ecris(&entrees[..n], &Systeme {
        maintenant_ns: crate::kernel::timer::monotonic_ns(),
        navigateur: crate::gui::services::racine() as u64,
        tas_utilise: tas_utilise as u64,
        tas_total: tas_total as u64,
        processus: crate::kernel::process::count() as u64,
        pci: crate::arch::x86_64::pci::count() as u64,
        fichiers_ram: crate::fs::ramfs::used_nodes_relaxed() as u64,
        touches_client, touches_bureau, plein_ecran,
    }).into_bytes()
}
