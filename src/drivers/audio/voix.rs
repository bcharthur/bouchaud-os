//! Ce qui fait avancer les voix (`melange`) quand aucun programme n'ecrit par
//! `/dev/dsp`, et leur point d'entree pour les pilotes.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::{AcqRel, Relaxed}};

use super::{ac97, melange::Melange};
pub use super::melange::FILE_MAX;
use crate::kernel::sync::{SpinLock, SpinLockGuard, WaitQueue};
use crate::kernel::{task, timer};

static MELANGE: SpinLock<Melange> = SpinLock::new(Melange::neuf());
/// Dernier son venu d'un programme : tant qu'il ecrit, il porte les voix. Du
/// silence glisse entre deux de ses ecritures s'entendrait.
static PROGRAMME_MS: AtomicU64 = AtomicU64::new(0);
const PROGRAMME_ACTIF_MS: u64 = 200;
/// Trames d'avance sur la carte. Plus : une voix commence en retard. Moins : un
/// systeme charge la fait hoqueter.
const AVANCE: usize = 4_800;
static FIL: AtomicBool = AtomicBool::new(false);
/// Le fil dort ici tant que rien ne joue.
static A_JOUER: WaitQueue = WaitQueue::new();

/// Pour un pilote, le temps d'une ecriture. Sous le verrou du pilote.
pub fn pour_melanger() -> SpinLockGuard<'static, Melange> { MELANGE.lock() }

pub fn note_programme() { PROGRAMME_MS.store(timer::monotonic_ms(), Relaxed); }

/// `None` : aucune place. La carte est prete.
pub fn ouvre() -> Option<u64> {
    if !FIL.swap(true, AcqRel) && !task::spawn_noyau(fil, "son-natif") {
        FIL.store(false, Relaxed);
        return None;
    }
    MELANGE.lock().ouvre()
}

pub fn ferme(id: u64) { MELANGE.lock().ferme(id); }

/// N'attend jamais ; [`avance`] ensuite, sans rien tenir.
pub fn pousse(id: u64, pcm: &[i16]) -> Option<usize> {
    let prises = MELANGE.lock().pousse(id, pcm);
    if prises.is_some() { A_JOUER.wake_all(); }
    prises
}

/// Trames que la personne n'a pas encore entendues.
pub fn reste(id: u64) -> usize {
    let en_vol = ac97::trames_en_vol();
    MELANGE.lock().reste(id, en_vol)
}

/// Garde la carte en avance sur ce qui reste a jouer. Peut dormir (verrou du pilote).
pub fn avance() {
    if MELANGE.lock().attendent() == 0 || timer::monotonic_ms().saturating_sub(PROGRAMME_MS.load(Relaxed)) < PROGRAMME_ACTIF_MS { return; }
    ac97::ecrit_voix(AVANCE);
}

fn fil() -> ! {
    crate::kernel::task::si_panique(fil);
    loop {
        let billet = A_JOUER.ticket();
        if MELANGE.lock().attendent() == 0 { A_JOUER.wait_noyau(billet); }
        avance();
        task::sleep_ticks(timer::ms_to_ticks(20));
    }
}
