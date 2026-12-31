//! BOUCHAUD_USB_VERROU_PAR_CONTROLEUR_V1 -- un verrou par controleur xHCI.
//!
//! Jusqu'ici, UN drapeau (`RUNTIME_BUSY`) protegeait tous les controleurs :
//! une lecture BOT de 534 ms (releve Trigkey 2026-12-02, cle SanDisk au
//! reveil) privait de scrutation le clavier... branche sur un AUTRE
//! controleur. Un delai materiel legitime devenait un gel global de l'entree.
//!
//! Chaque controleur vit desormais dans sa `Cellule` : un drapeau d'occupation
//! et la valeur. On n'obtient `&mut T` qu'au travers d'une `Garde`, que seul
//! `essaie` delivre, et que son `Drop` rend. Deux contextes peuvent donc tenir
//! deux controleurs differents en meme temps, jamais le meme.
//!
//! Regles (verifiees par tools/verifie-verrou-et-reprise-xhci.py) :
//! * prise par ESSAI seulement : aucune attente ne se fait verrou tenu, donc
//!   aucun interblocage ni inversion d'ordre n'est possible ;
//! * un chemin qui veut plusieurs controleurs les prend un a un, par index
//!   croissant, et rend ce qu'il tient s'il en manque un ;
//! * le vecteur des cellules est fige apres la mise en route : on ne
//!   l'atteint qu'en lecture partagee (`&Runtime`).
//!
//! Module sans dependance noyau : teste sur l'hote (tools/usb/test_cellule_controleur.rs).

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

pub struct Cellule<T> {
    occupe: AtomicBool,
    valeur: UnsafeCell<T>,
}

// SAFETY: l'acces a `valeur` est exclusif par construction (`essaie` ne rend
// une `Garde` qu'apres avoir fait passer `occupe` de faux a vrai).
unsafe impl<T: Send> Sync for Cellule<T> {}
unsafe impl<T: Send> Send for Cellule<T> {}

impl<T> Cellule<T> {
    pub const fn new(valeur: T) -> Self {
        Self { occupe: AtomicBool::new(false), valeur: UnsafeCell::new(valeur) }
    }

    /// Prend la cellule si elle est libre. Jamais d'attente ici.
    pub fn essaie(&self) -> Option<Garde<'_, T>> {
        self.occupe
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Garde { cellule: self })
    }

    /// Reconstitue la garde d'un fil tombe : la laisser tomber rend la cellule.
    ///
    /// # Safety
    /// Cette garde existe, et ses cadres ont ete abandonnes (BOUCHAUD_NOYAU_RELEVE_V1).
    pub unsafe fn garde_abandonnee(&self) -> Garde<'_, T> { Garde { cellule: self } }

    /// Indication seulement (peut changer aussitot lue).
    pub fn occupee(&self) -> bool {
        self.occupe.load(Ordering::Relaxed)
    }

    /// Acces exclusif quand on possede la cellule (mise en route, avant
    /// publication) : l'emprunt `&mut self` le garantit.
    pub fn valeur_mut(&mut self) -> &mut T {
        self.valeur.get_mut()
    }
}

pub struct Garde<'a, T> {
    cellule: &'a Cellule<T>,
}

impl<T> Deref for Garde<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: la garde existe => `occupe` est a vrai et c'est nous.
        unsafe { &*self.cellule.valeur.get() }
    }
}

impl<T> DerefMut for Garde<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: idem, et `&mut self` empeche deux emprunts de la meme garde.
        unsafe { &mut *self.cellule.valeur.get() }
    }
}

impl<T> Drop for Garde<'_, T> {
    fn drop(&mut self) {
        self.cellule.occupe.store(false, Ordering::Release);
    }
}

/// Prend toutes les cellules, par index croissant, ou aucune.
pub fn toutes<'a, T>(cellules: &'a [Cellule<T>]) -> Option<alloc::vec::Vec<Garde<'a, T>>> {
    let mut gardes = alloc::vec::Vec::with_capacity(cellules.len());
    for c in cellules {
        gardes.push(c.essaie()?);
    }
    Some(gardes)
}
