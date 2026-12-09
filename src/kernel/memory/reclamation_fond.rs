//! Fil de recuperation en arriere-plan `kreclaimd` (BOUCHAUD_MEM_KRECLAIMD_V1).
//!
//! Avant : la memoire n'etait recuperee qu'a l'echec d'une allocation ou a l'OOM
//! (`pressure::recover_allocation`) -- c'est le chemin d'allocation, donc la tache
//! qui attend, qui payait la recuperation. Maintenant : ce fil garde une reserve de
//! pages libres entre `bas` et `haut` (voir `reclamation_politique`) en rendant au
//! VMM des pages propres du cache, par lots bornes, pendant que personne n'attend.

use core::sync::atomic::{AtomicU64, Ordering};

use super::reclamation_politique::{decide, filigranes, periode_tics, Decision};

static PASSAGES: AtomicU64 = AtomicU64::new(0);
static CAMPAGNES: AtomicU64 = AtomicU64::new(0);
static PAGES_RENDUES: AtomicU64 = AtomicU64::new(0);
static EPUISE: AtomicU64 = AtomicU64::new(0);

/// `(passages, campagnes, pages rendues, tours sans rien a prendre)`.
pub fn compteurs() -> (u64, u64, u64, u64) {
    (
        PASSAGES.load(Ordering::Relaxed),
        CAMPAGNES.load(Ordering::Relaxed),
        PAGES_RENDUES.load(Ordering::Relaxed),
        EPUISE.load(Ordering::Relaxed),
    )
}

fn fil() -> ! {
    // Laisser le bureau s'installer : la recuperation n'a rien a faire au boot.
    crate::kernel::task::sleep_ticks(5_000);
    let mut actif = false;
    let mut libres_debut = 0u64;
    let mut rendues_campagne = 0u64;
    {
        let (_, total) = crate::kernel::vmm::frame_stats_relaxed();
        let f = filigranes(total);
        crate::serial_println!("BOUCHAUD_KRECLAIMD demarre pages={} min={} bas={} haut={}", total, f.min, f.bas, f.haut);
    }
    loop {
        let (utilisees, total) = crate::kernel::vmm::frame_stats_relaxed();
        PASSAGES.fetch_add(1, Ordering::Relaxed);
        let f = filigranes(total);
        let libres = total.saturating_sub(utilisees);
        let (decision, suivant) = decide(libres, f, actif);
        if suivant && !actif {
            CAMPAGNES.fetch_add(1, Ordering::Relaxed);
            libres_debut = libres;
            rendues_campagne = 0;
        }
        if actif && !suivant {
            // Fin de campagne (seuil haut atteint ou plus rien a rendre) : les chiffres se relisent.
            let n = CAMPAGNES.load(Ordering::Relaxed);
            if n <= 32 {
                crate::serial_println!(
                    "BOUCHAUD_KRECLAIMD campagne={} libres_debut={} libres_fin={} rendues={} haut={}",
                    n, libres_debut, libres, rendues_campagne, f.haut
                );
            }
        }
        actif = suivant;
        match decision {
            Decision::Dormir => crate::kernel::task::sleep_ticks(periode_tics(libres, f)),
            Decision::Recuperer(n) => {
                let rendues = crate::kernel::memory_pressure::reclaim_now(n as usize) as u64;
                PAGES_RENDUES.fetch_add(rendues, Ordering::Relaxed);
                rendues_campagne += rendues;
                if rendues == 0 {
                    // Rien de recuperable : inutile de boucler a vide, on laisse la main.
                    EPUISE.fetch_add(1, Ordering::Relaxed);
                    actif = false;
                    crate::kernel::task::sleep_ticks(500);
                } else {
                    crate::kernel::task::sleep_ticks(1);
                }
            }
        }
    }
}

/// Lance le fil (priorite basse : il ne defend aucune latence, il en evite).
pub fn demarre() -> bool {
    crate::kernel::task::spawn_noyau_priorite(fil, "kreclaimd", crate::kernel::task::Priorite::Normale)
}

pub fn log_stats() {
    let (p, c, r, e) = compteurs();
    let (utilisees, total) = crate::kernel::vmm::frame_stats_relaxed();
    let f = filigranes(total);
    crate::serial_println!(
        "[MEM-KRECLAIMD] passages={} campagnes={} pages_rendues={} epuise={} libres={} min={} bas={} haut={}",
        p, c, r, e, total.saturating_sub(utilisees), f.min, f.bas, f.haut
    );
}
