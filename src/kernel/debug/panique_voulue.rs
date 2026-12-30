//! Une panique voulue, sur le fil du bureau, pour prouver sur la machine reelle
//! que la boite noire garde la trace. Images de laboratoire seulement : ailleurs
//! la demande est refusee.

use core::sync::atomic::{AtomicBool, Ordering};

static DEMANDEE: AtomicBool = AtomicBool::new(false);

/// Arme la panique. Rend `false` hors laboratoire.
pub fn demande() -> bool {
    if cfg!(any(feature = "cle-lab", feature = "banc-io")) {
        DEMANDEE.store(true, Ordering::Release);
        return true;
    }
    false
}

/// Appele la ou la panique du 30 decembre 2026 a eu lieu.
#[inline]
pub fn execute() {
    if cfg!(any(feature = "cle-lab", feature = "banc-io")) && DEMANDEE.load(Ordering::Acquire) {
        panic!("panique voulue par le laboratoire");
    }
}
