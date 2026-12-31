// SPDX-License-Identifier: MIT OR Apache-2.0
//! Les pixels partages : l'ecran, en lecture et ecriture ; les fenetres des
//! applications, en lecture seule.

use core::ffi::{c_int, c_long, c_void};
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::*};

extern "C" {
    fn mmap(ou: *mut c_void, taille: usize, prot: c_int, genre: c_int, fd: c_int, decalage: c_long) -> *mut c_void;
    fn munmap(ou: *mut c_void, taille: usize) -> c_int;
    fn close(fd: c_int) -> c_int;
}

static ECRAN: AtomicPtr<u32> = AtomicPtr::new(core::ptr::null_mut());
static LARGEUR: AtomicUsize = AtomicUsize::new(1);
static HAUTEUR: AtomicUsize = AtomicUsize::new(1);

pub fn ouvre_ecran() -> Result<(), alloc::string::String> {
    let (ou, l, h) = crate::appel::ecran()?;
    LARGEUR.store(l as usize, Release);
    HAUTEUR.store(h as usize, Release);
    ECRAN.store(ou as *mut u32, Release);
    Ok(())
}

pub fn largeur() -> usize { LARGEUR.load(Acquire) }
pub fn hauteur() -> usize { HAUTEUR.load(Acquire) }

pub fn ecran() -> &'static mut [u32] {
    let p = ECRAN.load(Acquire);
    if p.is_null() { return &mut []; }
    // SAFETY : le noyau a projete `largeur * hauteur` pixels, pour toute la vie du
    // programme. Les fils de peinture s'y partagent des lignes, comme dans le noyau.
    unsafe { core::slice::from_raw_parts_mut(p, largeur() * hauteur()) }
}

/// La surface d'une application, projetee en lecture seule.
pub struct Projection { ou: *const u8, taille: usize }

unsafe impl Send for Projection {}
unsafe impl Sync for Projection {}

impl Projection {
    /// Projette `prise` et la rend : la projection suffit a tenir les pages.
    pub fn neuve(prise: i32, taille: usize) -> Option<Self> {
        // PROT_READ, MAP_SHARED.
        let ou = unsafe { mmap(core::ptr::null_mut(), taille, 1, 1, prise, 0) };
        unsafe { close(prise) };
        (ou as isize != -1).then_some(Projection { ou: ou as *const u8, taille })
    }

    /// L'application peut ecrire pendant la lecture : on ne fait que recopier.
    pub fn copie(&self, octet: usize, vers: *mut u8, n: usize) {
        if octet.checked_add(n).is_none_or(|fin| fin > self.taille) { return; }
        // SAFETY : borne verifiee ; `vers` vient d'une tranche de `n` octets au moins.
        unsafe { core::ptr::copy_nonoverlapping(self.ou.add(octet), vers, n) }
    }
}

impl Drop for Projection {
    fn drop(&mut self) { unsafe { munmap(self.ou as *mut c_void, self.taille) }; }
}
