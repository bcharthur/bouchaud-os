//! Facade de l'ordonnanceur reel de Bouchaud OS.
//!
//! P0-NG1 ajoute deux briques au scheduler SMP existant : la preemption noyau
//! differee aux safe-points et l'observatoire ready-to-run. L'election reste
//! celle de `kernel::task`, ce qui preserve les invariants Gate0 de passation
//! de pile.
//!
//! Le chantier 2 ajoute la STRUCTURE des runqueues elles-memes : `runqueue`
//! remplace le `SpinLockIrq<Vec<u64>>` par deux bandes de bitmaps par CPU,
//! sans verrou et sans allocation.

pub mod latency;
pub mod preempt;
pub mod reveil;
pub mod runqueue;
pub mod equilibrage;
pub mod plafond;
pub mod secours;
pub mod sonde_latence;
pub mod elections;

pub use crate::kernel::task::OrdonnanceurStats;

pub fn current() -> u32 {
    match crate::kernel::task::try_current() {
        Some(task) => task.process.pid,
        None => 0,
    }
}

pub fn set_current(_pid: u32) {}

pub fn yield_now() {
    if crate::kernel::task::in_user_task() {
        let _ = crate::kernel::task::schedule();
    }
}

pub fn stats() -> OrdonnanceurStats {
    crate::kernel::task::diagnostic_ordonnanceur()
}

pub fn state() -> &'static str {
    "preemptif SMP-NG: affinite, runqueues per-CPU, work-steal, safe-points noyau, latence ready-to-run"
}
