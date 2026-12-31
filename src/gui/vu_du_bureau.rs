//! Ce que `/bin/bureau` dit de ses images et de ses tours, pour ceux qui le lisent dans
//! le noyau (`/proc`, le flux de diagnostic, les mises a jour).

use crate::kernel::{bureau::Vu, sync::SpinLock};

static VU: SpinLock<Option<Vu>> = SpinLock::new(None);

pub fn pose(v: Vu) { *VU.lock() = Some(v); }
/// `None` : le bureau est sur un fil du noyau, ses compteurs sont ici.
pub fn lis<R>(f: impl FnOnce(&Vu) -> R) -> Option<R> {
    if !crate::kernel::bureau::actif() { return None; }
    VU.lock().as_ref().map(f)
}
