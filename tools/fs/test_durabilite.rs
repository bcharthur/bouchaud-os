//! Le verdict d'une synchronisation (BOUCHAUD_DURABILITE_VERDICT_V1) : le
//! fichier meme que le noyau execute. Lance par `tools/ci/run_host_tests.sh`.

#[path = "../../src/fs/durabilite.rs"]
mod durabilite;
use durabilite::{code, perte, Echec, Verdict};

const TOUS: [Verdict; 6] = [Ok(0), Ok(24), Err(Echec::Ecriture), Err(Echec::SansZone), Err(Echec::MontageIncomplet), Err(Echec::Plein)];

#[test]
fn une_ecriture_ratee_est_une_perte_et_un_succes_n_en_est_pas_une() {
    assert_eq!(TOUS.map(|v| perte(&v)), [false, false, true, false, true, true]);
}

#[test]
fn les_journaux_gardent_leurs_nombres() {
    assert_eq!(TOUS.map(|v| code(&v)), [0, 24, -1, -2, -3, -4]);
}

#[test]
fn chaque_echec_a_sa_phrase() {
    let p = [Echec::Ecriture, Echec::Plein, Echec::SansZone, Echec::MontageIncomplet].map(Echec::phrase);
    assert!(p[0] != p[1] && p[1] != p[2] && p[0] != p[2]);
}
