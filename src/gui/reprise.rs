//! BOUCHAUD_BUREAU_RELEVE_V1 -- le bureau tombe, la machine reste.
//!
//! Le bureau est un programme (`kernel::bureau`), servi par un fil du noyau, ou ce fil
//! lui-meme quand le programme ne tient pas. S'il panique, `kernel::releve` le fait
//! repartir du haut de sa pile ; ce module garde ses fenetres. Les applications
//! sont des processus et n'ont rien vu.
//!
//! Une session protegee revient verrouillee : une panique n'ouvre aucune porte.

use crate::gui::{client::Client, smooth::Barre, window::Win};
use crate::kernel::releve::{Decision, Essais};
use alloc::{string::String, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::*};

static FENETRES: AtomicPtr<Vec<Win>> = AtomicPtr::new(core::ptr::null_mut());
static WIDGETS: AtomicPtr<Option<Client>> = AtomicPtr::new(core::ptr::null_mut());
static BARRE: AtomicPtr<Barre> = AtomicPtr::new(core::ptr::null_mut());
/// Le mot de passe a ete demande : avant, une relance ouvrirait la session.
static ADMIS: AtomicBool = AtomicBool::new(false);
/// Touches par le seul fil du bureau.
static mut ESSAIS: Essais = Essais::neufs();
static mut REPRIS: Option<(Vec<Win>, String)> = None;

pub fn admis() { ADMIS.store(true, Release); }

/// Le bureau dit ou sont ses fenetres et ses deux programmes.
pub fn confie(fenetres: &mut Vec<Win>, widgets: &mut Option<Client>, barre: &mut Barre) {
    FENETRES.store(fenetres, Release);
    WIDGETS.store(widgets, Release);
    BARRE.store(barre, Release);
}

/// Le bureau se ferme : ces adresses ne valent plus rien.
pub fn rend() {
    FENETRES.store(core::ptr::null_mut(), Release);
    WIDGETS.store(core::ptr::null_mut(), Release);
    BARRE.store(core::ptr::null_mut(), Release);
    ADMIS.store(false, Release);
}

/// Les fenetres d'avant la panique, et ce qui l'a causee.
pub fn prends() -> Option<(Vec<Win>, String)> {
    // SAFETY : ecrit et lu par le fil du bureau seulement.
    unsafe { (*core::ptr::addr_of_mut!(REPRIS)).take() }
}

/// Une relance n'ouvrirait-elle pas une session protegee ?
pub fn permise() -> bool { ADMIS.load(Acquire) || crate::gui::verrou::en_cours() }

/// Le bureau compte ses paniques a part. Appele par son fil.
pub fn decide() -> Decision {
    // SAFETY : le fil du bureau est le seul a y toucher.
    unsafe { (*core::ptr::addr_of_mut!(ESSAIS)).decide(crate::kernel::timer::monotonic_ms()) }
}

/// Reprend les fenetres d'un cadre que ce fil ne reprendra jamais.
pub fn prepare(decision: Decision, cause: String) {
    // SAFETY : ces adresses sont sur la pile de ce fil, dont les cadres sont
    // abandonnes ; `rend` les efface quand le bureau finit.
    let (mut fenetres, widgets, barre) = unsafe {
        (FENETRES.swap(core::ptr::null_mut(), AcqRel).as_mut().map(core::mem::take).unwrap_or_default(),
         WIDGETS.swap(core::ptr::null_mut(), AcqRel).as_mut().and_then(Option::take),
         BARRE.swap(core::ptr::null_mut(), AcqRel).as_mut().map(core::mem::take))
    };
    let ailleurs = crate::kernel::bureau::releve(decision == Decision::Garde, &cause);
    crate::serial_println!("BOUCHAUD_BUREAU_RELEVE decision={:?} fenetres={}", decision, ailleurs.unwrap_or(fenetres.len()));
    // Le programme les retrouvera lui-meme.
    if ailleurs.is_some() { return; }
    if decision == Decision::Ferme { fenetres.clear(); }
    // Ces deux programmes repartent avec le bureau.
    drop((widgets, barre));
    crate::gui::smooth::oublie();
    // SAFETY : comme ESSAIS.
    unsafe { *core::ptr::addr_of_mut!(REPRIS) = Some((fenetres, cause)); }
}
