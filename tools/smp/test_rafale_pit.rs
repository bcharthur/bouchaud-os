//! Tics de rattrapage du PIT apres un masquage du BSP (P13_REVEIL_COEUR_MUET_V3).
#[path = "../../src/kernel/time/rafale_pit.rs"]
mod rafale_pit;
use rafale_pit::*;

const CPM: u64 = 2_000_000; // 2 GHz

#[test]
fn un_tic_a_cadence_normale_n_est_pas_une_rafale() {
    assert!(!tic_de_rafale(1_000, 1_000 + CPM, CPM));
    assert!(!tic_de_rafale(1_000, 1_000 + CPM / 4, CPM));
}

#[test]
fn des_tics_consecutifs_sont_une_rafale() {
    assert!(tic_de_rafale(1_000, 1_000 + CPM / 20, CPM));
    assert!(tic_de_rafale(1_000, 1_000, CPM));
}

#[test]
fn le_premier_tic_et_une_horloge_inconnue_ne_comptent_pas() {
    assert!(!tic_de_rafale(0, 5, CPM));
    assert!(!tic_de_rafale(1_000, 1_001, 0));
}

#[test]
fn les_tics_perdus_se_mesurent_sur_l_ecart_avant_la_rafale() {
    assert_eq!(tics_perdus(1_000, 1_000 + 3000 * CPM, CPM), 2999);
    assert_eq!(tics_perdus(1_000, 1_000 + 40 * CPM, CPM), 39);
    assert_eq!(tics_perdus(1_000, 1_000 + CPM + CPM / 2, CPM), 0);
    assert_eq!(tics_perdus(0, 3000 * CPM, CPM), 0);
}
