//! BOUCHAUD_EQUIPE_PEINTURE_V1 : plusieurs coeurs peignent la meme image.
//!
//! Le noyau est compile sans instructions vectorielles : etirer une fenetre
//! plein ecran prenait 9 a 16 ms sur un seul coeur, donc des images perdues a
//! 100 Hz. `par_lots` decoupe le travail en lots que chacun vient prendre.
//!
//! Le fil appelant travaille aussi et prend tout ce que personne n'a pris : si
//! les aides dorment encore ou n'existent pas, l'image sort quand meme, au
//! rythme d'avant. Il n'attend que les aides DEJA entres dans le travail.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

type Tache<'a> = &'a (dyn Fn(usize) + Sync);

pub struct Partage {
    /// Un travail a la fois ; un second appelant peint seul.
    pris: AtomicBool,
    ouvert: AtomicBool,
    dedans: AtomicUsize,
    suivant: AtomicUsize,
    nombre: AtomicUsize,
    /// Adresse d'un `Tache` sur la pile de l'appelant, valable tant que
    /// `ouvert` est vrai ou que `dedans` n'est pas nul.
    tache: AtomicUsize,
    /// Lots faits par les aides, depuis le demarrage.
    pub aides: AtomicUsize,
}

impl Partage {
    pub const fn neuf() -> Self {
        Self {
            pris: AtomicBool::new(false), ouvert: AtomicBool::new(false), dedans: AtomicUsize::new(0),
            suivant: AtomicUsize::new(0), nombre: AtomicUsize::new(0), tache: AtomicUsize::new(0),
            aides: AtomicUsize::new(0),
        }
    }

    fn vide_les_lots(&self, f: Tache) -> usize {
        let mut faits = 0;
        loop {
            let i = self.suivant.fetch_add(1, AcqRel);
            if i >= self.nombre.load(Acquire) {
                return faits;
            }
            f(i);
            faits += 1;
        }
    }

    /// Fait `f(0)`..`f(nombre - 1)`, chacun une fois, et rend la main quand
    /// tous sont finis. `appelle` reveille les aides, `patiente` attend un peu.
    pub fn par_lots(&self, nombre: usize, f: Tache, appelle: impl FnOnce(), mut patiente: impl FnMut()) {
        if nombre < 2 || self.pris.swap(true, AcqRel) {
            (0..nombre).for_each(f);
            return;
        }
        self.nombre.store(nombre, Release);
        self.suivant.store(0, Release);
        self.tache.store(&f as *const Tache as usize, Release);
        self.ouvert.store(true, SeqCst);
        appelle();
        self.vide_les_lots(f);
        // Fermer PUIS compter : un aide se compte PUIS relit `ouvert`. En ordre
        // sequentiel, l'un des deux voit toujours l'autre, et `f` ne quitte
        // jamais la pile sous un aide.
        self.ouvert.store(false, SeqCst);
        while self.dedans.load(SeqCst) != 0 {
            patiente();
        }
        self.pris.store(false, Release);
    }

    /// L'appelant est mort au milieu de `par_lots` : ferme le travail et attend
    /// les aides, qui lisent encore sa pile. Faux : l'un d'eux ne finit pas.
    pub fn abandonne(&self, mut patiente: impl FnMut() -> bool) -> bool {
        self.ouvert.store(false, SeqCst);
        self.nombre.store(0, SeqCst);
        while self.dedans.load(SeqCst) != 0 {
            if !patiente() { return false; }
        }
        self.pris.store(false, Release);
        true
    }

    /// Cote aide : prend part au travail ouvert, s'il y en a un.
    pub fn aide(&self) {
        self.dedans.fetch_add(1, SeqCst);
        if self.ouvert.load(SeqCst) {
            // SAFETY : `ouvert` relu vrai APRES s'etre compte, donc l'appelant
            // attend ce fil avant de rendre la pile ou vit la tache. La duree
            // de vie effacee par l'adresse ne sort pas de ce bloc.
            let f = unsafe { *(self.tache.load(Acquire) as *const Tache) };
            self.aides.fetch_add(self.vide_les_lots(f), Relaxed);
        }
        self.dedans.fetch_sub(1, SeqCst);
    }
}

#[cfg(any(target_os = "none", bureau_ring3))]
mod noyau {
    use super::*;
    use crate::kernel::sync::WaitQueue;
    use crate::kernel::task::{spawn_noyau_sensible, yield_now, Priorite};

    static PARTAGE: Partage = Partage::neuf();
    static APPEL: WaitQueue = WaitQueue::new();
    static AIDES: AtomicUsize = AtomicUsize::new(0);

    fn fil() -> ! {
        loop {
            let billet = APPEL.ticket();
            PARTAGE.aide();
            APPEL.wait_noyau(billet);
        }
    }

    /// Des aides seulement si la machine a des coeurs a preter.
    pub fn demarre() {
        let coeurs = (0..64).filter(|&c| crate::arch::x86_64::smp::is_online(c)).count();
        let voulus = if coeurs < 4 { 0 } else { (coeurs / 2).min(6) };
        let n = (0..voulus).take_while(|_| spawn_noyau_sensible(fil, "peinture", Priorite::Interactive)).count();
        AIDES.store(n, Release);
        crate::serial_println!("BOUCHAUD_EQUIPE_PEINTURE coeurs={} aides={}", coeurs, n);
    }

    pub fn par_lots(nombre: usize, f: impl Fn(usize) + Sync) {
        if AIDES.load(Acquire) == 0 {
            return (0..nombre).for_each(f);
        }
        let mut tours = 0u32;
        PARTAGE.par_lots(nombre, &f, || { APPEL.wake_all(); }, || {
            tours += 1;
            // Un aide interrompu en plein lot a peut-etre besoin de ce coeur.
            if tours % 4096 == 0 { yield_now() } else { core::hint::spin_loop() }
        });
    }

    pub fn abandonne() -> bool {
        let fin = crate::kernel::timer::monotonic_ms() + 500;
        PARTAGE.abandonne(|| { yield_now(); crate::kernel::timer::monotonic_ms() < fin })
    }

    pub fn lots_aides() -> usize { PARTAGE.aides.load(Relaxed) }
}
#[cfg(any(target_os = "none", bureau_ring3))]
pub use noyau::{abandonne, demarre, lots_aides, par_lots};
