//! BOUCHAUD_NATIVE_CIMETIERE_V1 -- destruction ITERATIVE de ce que les canaux
//! lachent.
//!
//! Un message peut porter des extremites de canal, dont les files portent des
//! messages, qui portent des extremites... Detruire cette chaine par `Drop`
//! imbriques consomme la pile noyau a chaque maillon : une chaine de N canaux
//! (deux handles tenus a la fois suffisent a la construire) est un debordement
//! de pile a la demande. Ici, une destruction qui en declenche d'autres les
//! DEPOSE dans la file au lieu de les executer : un seul videur, une seule
//! profondeur, quelle que soit la longueur de la chaine.
//!
//! Modele : vibeOS `kernel/src/object/channel.rs` (graveyard, l.380-425 ; MIT),
//! reecrit. Pur (`core` + `alloc`), teste seul : `tools/native/test_cimetiere.rs`.
//!
//! # Contexte
//! Jamais depuis un gestionnaire d'interruption : le verrou ne masque rien.
//! Les fermetures de handles se font en contexte de tache.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

pub struct Cimetiere<T> {
    verrou: AtomicBool,
    file: UnsafeCell<Vec<T>>,
    /// Un videur est a l'oeuvre : les autres deposent et repartent.
    videur: AtomicBool,
}

// SAFETY: `file` n'est touchee que sous `verrou`.
unsafe impl<T: Send> Sync for Cimetiere<T> {}

impl<T> Cimetiere<T> {
    pub const fn neuf() -> Self {
        Self { verrou: AtomicBool::new(false), file: UnsafeCell::new(Vec::new()), videur: AtomicBool::new(false) }
    }

    fn avec<R>(&self, f: impl FnOnce(&mut Vec<T>) -> R) -> R {
        while self.verrou.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        // SAFETY: verrou tenu.
        let r = f(unsafe { &mut *self.file.get() });
        self.verrou.store(false, Ordering::Release);
        r
    }

    /// Enterre `objets`. Si aucun videur n'est a l'oeuvre, vide la file
    /// jusqu'a epuisement ; les destructions declenchees pendant ce temps (sur
    /// ce coeur ou ailleurs) s'y ajoutent au lieu de s'imbriquer. Rien n'est
    /// detruit sous le verrou.
    pub fn enterre(&self, objets: impl IntoIterator<Item = T>) {
        let mut objets = objets.into_iter().peekable();
        if objets.peek().is_some() {
            self.avec(|f| f.extend(objets));
        }
        loop {
            if self.videur.swap(true, Ordering::Acquire) {
                return;
            }
            while let Some(x) = self.avec(|f| f.pop()) {
                drop(x);
            }
            self.videur.store(false, Ordering::Release);
            // Un depot arrive entre le dernier `pop` et la levee du drapeau
            // n'a trouve personne : on le reprend.
            if self.avec(|f| f.is_empty()) {
                return;
            }
        }
    }

    pub fn en_attente(&self) -> usize {
        self.avec(|f| f.len())
    }
}
