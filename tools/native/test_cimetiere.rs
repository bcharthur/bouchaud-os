//! BOUCHAUD_NATIVE_CIMETIERE_V1 : une chaine de destructions imbriquees se
//! detruit sans profondeur de pile, et rien n'est perdu ni detruit deux fois.
//!   rustc --edition 2021 --test tools/native/test_cimetiere.rs && ./test_cimetiere
extern crate alloc;
#[path = "../../src/kernel/native/ipc/cimetiere.rs"]
mod cimetiere;
use cimetiere::Cimetiere;
use std::sync::atomic::{AtomicUsize, Ordering};

static CIMETIERE: Cimetiere<Maillon> = Cimetiere::neuf();
static DETRUITS: AtomicUsize = AtomicUsize::new(0);
static PROFONDEUR: AtomicUsize = AtomicUsize::new(0);
static PIRE: AtomicUsize = AtomicUsize::new(0);

/// Un « message » qui porte la suite de la chaine, comme une extremite de
/// canal porte sa file.
struct Maillon(Option<Box<Maillon>>);

impl Drop for Maillon {
    fn drop(&mut self) {
        let p = PROFONDEUR.fetch_add(1, Ordering::SeqCst) + 1;
        PIRE.fetch_max(p, Ordering::SeqCst);
        DETRUITS.fetch_add(1, Ordering::SeqCst);
        if let Some(suite) = self.0.take() {
            CIMETIERE.enterre([*suite]);
        }
        PROFONDEUR.fetch_sub(1, Ordering::SeqCst);
    }
}

fn chaine(n: usize) -> Maillon {
    let mut m = Maillon(None);
    for _ in 1..n {
        m = Maillon(Some(Box::new(m)));
    }
    m
}

#[test]
fn chaine_longue_sans_recursion() {
    // Un million de maillons : en Drop recursif, la pile de test deborde.
    let n = 1_000_000;
    let c = chaine(n);
    DETRUITS.store(0, Ordering::SeqCst);
    PIRE.store(0, Ordering::SeqCst);
    CIMETIERE.enterre([c]);
    assert_eq!(DETRUITS.load(Ordering::SeqCst), n);
    assert!(PIRE.load(Ordering::SeqCst) <= 2, "profondeur {}", PIRE.load(Ordering::SeqCst));
    assert_eq!(CIMETIERE.en_attente(), 0);
}
