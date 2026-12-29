// Producer path. Bucket lookup is local; scheduler wake is delegated to WaitSource.

pub fn wait_word_wake(uaddr: u64, count: u32) -> u32 {
    if count == 0 { return 0; }
    let Some(key) = wait_word_key(uaddr) else {
        WW_WAKE_MISSES.fetch_add(1, Ordering::Relaxed);
        return 0;
    };
    let Some(entry) = wait_word_existing(key) else {
        WW_WAKE_MISSES.fetch_add(1, Ordering::Relaxed);
        return 0;
    };

    let logical = entry.waiters.load(Ordering::Acquire).min(count as u64) as u32;
    if logical == 0 {
        WW_WAKE_MISSES.fetch_add(1, Ordering::Relaxed);
        prune_wait_word(&entry);
        return 0;
    }

    // BOUCHAUD_FUTEX_REVEILLE_CHACUN_V1 -- UN parcours, `count` fils DISTINCTS.
    //
    // Un `signal_one` par dormeur reprenait chaque fois le registre au debut :
    // un fil reveille tot, deja revenu dormir sur le meme mot (barriere,
    // ronde suivante), consommait le reveil d'un autre, qui dormait pour
    // toujours. tools/userland/futex-reveil-echeance.c, niveau 4.
    //
    // A waiter between ticket and WaitQueue registration observes the advanced
    // generation and will not sleep; it counts as logically woken even though
    // no scheduler task was parked yet.
    entry.wait.signal_plusieurs(count as usize);
    WW_WAKES.fetch_add(logical as u64, Ordering::Relaxed);
    prune_wait_word(&entry);
    logical
}

/// Valeur du mot `uaddr` du processus courant, si lisible (`FUTEX_CMP_REQUEUE`).
pub fn wait_word_value(uaddr: u64) -> Option<u32> {
    wait_word_read(uaddr)
}
