//! `rustc --edition 2021 --test tools/update/test_version_application.rs`
#[path = "../../system/update-core/src/application.rs"]
mod application;
use application::plus_recente;

#[test]
fn les_versions_se_comptent() {
    for (neuve, ancienne) in [("1.1", "1.0"), ("1.10", "1.9"), ("2", "1.9.9"), ("1.0.1", "1.0"), ("1.0.0.1", "1")] {
        assert!(plus_recente(neuve, ancienne) && !plus_recente(ancienne, neuve), "{neuve} {ancienne}");
    }
    assert!(!plus_recente("1.0", "1") && !plus_recente("1", "1.0"), "la meme");
}

#[test]
fn ce_qui_ne_se_compte_pas_n_est_jamais_plus_recent() {
    for v in ["", "1.", ".1", "1..2", "1.1-beta", "v2", "+2", "2 ", "1.2.3.4.5", "99999999999"] {
        assert!(!plus_recente(v, "1.0") && !plus_recente("3.0", v), "{v}");
    }
}
