//! BOUCHAUD_SOMMEIL_PROFOND_V1 : le choix de l'etage de sommeil, module de PRODUCTION.
include!("../../src/arch/x86_64/cpu/idle/profondeur.rs");

const MS: u64 = 1_000_000;

#[test]
fn un_coeur_vraiment_au_repos_dort_profondement() {
    let mut h = 0;
    for _ in 0..30 { h = habitude(h, 4 * MS); }
    assert_eq!(etage_sommeil(2, h, u64::MAX), 2);
    assert_eq!(etage_sommeil(3, h, 4 * MS), 3);
}

#[test]
fn l_etage_permis_borne_toujours() {
    assert_eq!(etage_sommeil(1, 100 * MS, u64::MAX), 1);
    assert_eq!(etage_sommeil(2, 100 * MS, u64::MAX), 2);
}

#[test]
fn une_echeance_proche_interdit_le_sommeil_profond() {
    assert_eq!(etage_sommeil(3, 100 * MS, 50_000), 1);
    assert_eq!(etage_sommeil(3, 100 * MS, MS), 2);
}

#[test]
fn une_rafale_de_courts_sommeils_revient_vite_au_leger() {
    let mut h = 4 * MS;
    let mut tours = 0;
    while etage_sommeil(3, h, u64::MAX) != 1 { h = habitude(h, 20_000); tours += 1; }
    assert!(tours <= 7, "{tours}");
}

#[test]
fn au_demarrage_rien_n_est_suppose() {
    assert_eq!(etage_sommeil(3, 0, u64::MAX), 1);
}
