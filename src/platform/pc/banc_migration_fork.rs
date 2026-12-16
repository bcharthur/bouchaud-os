//! BOUCHAUD_INVALIDATION_MIGREE_V1 -- temoin : un fil noyau d'appel systeme
//! migre entre la modification des PTE (sous `Mm`) et l'execution du shootdown.
//!
//! `fork`, la casse COW, `munmap`, `mprotect` et `madvise` preparent leur
//! `TlbInvalidation` sous `Mm` (TLB local vide sur le coeur A), relachent `Mm`,
//! puis l'executent. Une preemption ciblee (IRQ de reveil d'une tache sensible
//! a la latence) peut faire reprendre le fil sur un coeur B : `shootdown_tlb`
//! exclut alors B comme « moi » sans l'avoir vide. Les migrations sont un
//! hasard de l'ordonnanceur (rares sous TCG) : ce temoin les provoque. Un fil
//! noyau envoie, a tour de role, une demande ciblee et une IPI de reordonnancement
//! a chaque coeur, ce qui autorise la preemption d'un fil noyau d'appel systeme
//! quand son contexte est sur.
//!
//! Avec la sonde `fork-concurrent-probe` (tools/userland) :
//!   * avec le correctif (`TlbInvalidation::execute` vide le coeur d'arrivee) :
//!     0 corruption, `invalidations_migrees_exposees` > 0 publie ;
//!   * sans (`banc-fork-migration-sans-correctif`) : temoin negatif.
//!
//! Compile seulement sous `banc-fork-migration` : jamais livre.

use core::sync::atomic::{AtomicU64, Ordering};

static TIRS: AtomicU64 = AtomicU64::new(0);

fn fil() -> ! {
    let coeurs = crate::arch::x86_64::smp::schedulable_cpus().max(1);
    let mut cible = 0usize;
    let mut derniere_ligne = crate::kernel::timer::ticks();
    loop {
        cible = (cible + 1) % coeurs;
        crate::kernel::scheduler::preempt::demande_ciblee(cible);
        crate::arch::x86_64::smp::reschedule_cpu(cible);
        TIRS.fetch_add(1, Ordering::Relaxed);
        for _ in 0..2000 {
            core::hint::spin_loop();
        }
        let maintenant = crate::kernel::timer::ticks();
        if maintenant.saturating_sub(derniere_ligne) >= 5 * crate::kernel::timer::TICKS_PER_SECOND {
            derniere_ligne = maintenant;
            let (migrees, exposees) = crate::kernel::vmm::invalidations_migrees();
            crate::serial_println!(
                "BOUCHAUD_BANC_MIGRATION_FORK tirs={} preemptions_noyau={} invalidations_migrees={} invalidations_migrees_exposees={}",
                TIRS.load(Ordering::Relaxed),
                crate::kernel::scheduler::preempt::stats_reveil().preemptions_noyau,
                migrees,
                exposees,
            );
        }
        crate::kernel::task::sleep_ticks(1);
    }
}

pub fn demarre() {
    crate::serial_println!("BOUCHAUD_BANC_MIGRATION_FORK armement");
    if !crate::kernel::task::spawn_noyau(fil, "banc-migration-fork") {
        crate::serial_println!("BOUCHAUD_BANC_MIGRATION_FORK_ECHEC spawn");
    }
}
