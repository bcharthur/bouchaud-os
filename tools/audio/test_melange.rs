//! Plusieurs applications jouent a la fois (BOUCHAUD_SON_NATIF_V1).
//! `rustc --edition 2021 --test tools/audio/test_melange.rs`
extern crate alloc;
#[path = "../../src/drivers/audio/melange.rs"]
mod melange;
use melange::{Melange, FILE_MAX, VOIX_MAX};

#[test]
fn les_voix_s_ajoutent_sans_deborder() {
    let mut m = Melange::neuf();
    let (a, b) = (m.ouvre().unwrap(), m.ouvre().unwrap());
    m.pousse(a, &[100, -100, 30_000, -30_000]);
    m.pousse(b, &[1, 2, 30_000, -30_000]);
    assert_eq!(m.attendent(), 2);
    assert_eq!(m.mele(10, 10), (111, -88));
    assert_eq!(m.mele(0, 0), (i16::MAX, i16::MIN));
    assert_eq!(m.mele(7, 8), (7, 8), "sans voix, le son du programme passe intact");
}

#[test]
fn une_voix_est_bornee_et_se_tait_en_se_fermant() {
    let mut m = Melange::neuf();
    let a = m.ouvre().unwrap();
    assert_eq!(m.pousse(a, &vec![5; FILE_MAX * 2 + 100]), Some(FILE_MAX));
    assert_eq!(m.pousse(a, &[1, 1]), None, "pleine, il faut attendre");
    m.mele(0, 0);
    assert_eq!(m.pousse(a, &[1, 1, 1, 1]), Some(1));
    m.ferme(a);
    assert_eq!((m.mele(0, 0), m.pousse(a, &[1, 1])), ((0, 0), None));
    let toutes: Vec<_> = (0..VOIX_MAX).map(|_| m.ouvre().unwrap()).collect();
    assert!(m.ouvre().is_none() && !toutes.contains(&a), "un numero ne ressert pas");
}

#[test]
fn elle_sait_ce_qu_on_n_a_pas_encore_entendu() {
    let mut m = Melange::neuf();
    let (a, b) = (m.ouvre().unwrap(), m.ouvre().unwrap());
    m.pousse(a, &[1; 20]);
    m.pousse(b, &[1; 2000]);
    assert_eq!(m.reste(a, 0), 10);
    for _ in 0..10 { m.mele(0, 0); }
    assert_eq!(m.reste(a, 10), 10, "ecrit n'est pas entendu");
    assert_eq!(m.reste(a, 4), 4);
    for _ in 0..500 { m.mele(0, 0); }
    assert_eq!(m.reste(a, 480), 0, "b continue : a n'attend plus rien");
    assert_eq!(m.reste(b, 480), 490 + 480);
}
