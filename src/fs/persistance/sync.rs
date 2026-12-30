// Frontiere publique du sync : instantane court, travail couteux a
// profondeur zero.
//
// L'instantane ne prend plus le gros verrou. Ce qu'il lisait -- le systeme de
// fichiers -- a le sien, et `TRANSACTION` serialise deja les synchronisations
// entre elles. Le verrou global n'ajoutait rien, et il le tenait pendant tout
// le rassemblement.

pub use crate::fs::durabilite::{Echec, Verdict};

/// Vrai quand une zone de persistance existe sur cette machine.
pub fn zone_disponible() -> bool {
    debut().is_some()
}

/// Ecrit `/persist`. `Echec::SansZone` n'est pas une panne : le Stage 2 a cle
/// unique ne demande aucun stockage. `Echec::MontageIncomplet`
/// (BOUCHAUD_MONTAGE_SAIN_V1) : ecrire le RAMFS remplacerait l'etat committe,
/// intact sur le disque, par un etat vide ou partiel ; rien n'est ecrit.
pub fn synchronise() -> Verdict {
    transaction(None).unwrap_or(Ok(0))
}

/// La meme, sauf si une autre transaction a deja rendu `generation` durable
/// pendant l'attente du verrou : `None`, rien n'est ecrit.
pub fn synchronise_si_en_retard(generation: u64) -> Option<Verdict> {
    transaction(Some(generation))
}

fn transaction(en_retard_de: Option<u64>) -> Option<Verdict> {
    if montage_refuse() {
        if !REFUS_SIGNALE.swap(true, Ordering::Relaxed) {
            crate::serial_println!(
                "BOUCHAUD_PERSIST_SYNC_REFUSE raison=montage_incomplet consequence=disque_preserve");
        }
        return Some(Err(Echec::MontageIncomplet));
    }
    TX_CALLS.fetch_add(1, Ordering::Relaxed);
    let total_start = crate::kernel::timer::monotonic_ns();
    let _transaction = TRANSACTION.lock();
    // Relu sous le verrou : la demande d'effacement a pu passer pendant
    // l'attente, et un etat ecrit maintenant remplacerait sa marque.
    if montage_refuse() { return Some(Err(Echec::MontageIncomplet)); }
    if en_retard_de.is_some_and(|g| crate::fs::ecriture_differee::ecrite() >= g) {
        return None;
    }
    // Lue avant la copie : une modification plus tardive restera a ecrire.
    let generation = crate::fs::ecriture_differee::generation();
    // P13_FSYNC_PHASE_V6: wait for transaction ownership.
    let lock_ns = crate::kernel::timer::monotonic_ns().saturating_sub(total_start);
    TX_LOCK_WAIT_NS.fetch_add(lock_ns, Ordering::Relaxed);
    TX_LOCK_WAIT_MAX_NS.fetch_max(lock_ns, Ordering::Relaxed);

    let snapshot_start = crate::kernel::timer::monotonic_ns();
    let snapshot = rassemble_snapshot();
    let snapshot_ns = crate::kernel::timer::monotonic_ns().saturating_sub(snapshot_start);
    TX_SNAPSHOT_NS.fetch_add(snapshot_ns, Ordering::Relaxed);
    let io_avant = TX_IO_NS.load(Ordering::Relaxed);
    let barrier_avant = TX_BARRIER_NS.load(Ordering::Relaxed);

    // Refuse avant toute ecriture : le disque et ce qu'on en sait sont intacts.
    let result = snapshot.and_then(synchronise_snapshot);
    if result.is_ok() {
        crate::fs::ecriture_differee::note_ecrite(generation);
    }
    let fin_ns = crate::kernel::timer::monotonic_ns();
    let elapsed_ns = fin_ns.saturating_sub(total_start);
    let io_ns = TX_IO_NS.load(Ordering::Relaxed).saturating_sub(io_avant);
    let barrier_ns = TX_BARRIER_NS.load(Ordering::Relaxed).saturating_sub(barrier_avant);
    tx_max(elapsed_ns);
    drop(_transaction);
    // P13_FSYNC_PHASE_V6: avoid serial logging while transaction held.
    if elapsed_ns >= 250_000_000 {
        let n = TX_SLOW_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 32 {
            crate::serial_println!(
                "[PERSIST-SLOW] n={} total_ns={} lock_ns={} result={} snapshot_total_ns={} hash_total_ns={} io_total_ns={} barrier_total_ns={} t_ms={} pid={} snapshot_ns={} io_ns={} barrier_ns={}",
                n, elapsed_ns, lock_ns, crate::fs::durabilite::code(&result),
                TX_SNAPSHOT_NS.load(Ordering::Relaxed),
                TX_HASH_NS.load(Ordering::Relaxed),
                TX_IO_NS.load(Ordering::Relaxed),
                TX_BARRIER_NS.load(Ordering::Relaxed),
                fin_ns / 1_000_000,
                crate::kernel::task::current_process_local().map_or(0, |p| p.pid),
                snapshot_ns, io_ns, barrier_ns,
            );
        }
    }
    Some(result)
}
