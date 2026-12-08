//! BOUCHAUD_GARDE_REDEMARRAGE_V1 : la decision du garde de redemarrage.
//!   rustc --edition 2021 --test tools/perf/test_garde_redemarrage.rs && ./test_garde_redemarrage
#[path = "../../src/kernel/garde_redemarrage.rs"]
mod garde;
use garde::{doit_forcer, echeance_armee, BUDGET_NS};

#[test]
fn desarme_ne_force_jamais() {
    assert!(!doit_forcer(0, u64::MAX - 1));
}

#[test]
fn force_seulement_apres_l_echeance() {
    let e = echeance_armee(0, 5_000);
    assert_eq!(e, 5_000 + BUDGET_NS);
    assert!(!doit_forcer(e, e - 1));
    assert!(doit_forcer(e, e));
}

#[test]
fn une_seule_fois() {
    assert!(!doit_forcer(u64::MAX, u64::MAX));
}

#[test]
fn un_second_armement_ne_repousse_pas() {
    let e = echeance_armee(0, 1);
    assert_eq!(echeance_armee(e, 1_000_000_000_000), e);
}

#[test]
fn armement_au_demarrage_reste_arme() {
    assert_ne!(echeance_armee(0, 0), 0);
}
