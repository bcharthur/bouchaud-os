//! La politique de session tient-elle ses promesses ?
//!
//! Secrets trop faibles refuses a la pose, delais qui doublent et plafonnent,
//! compteur qui ne se remet a zero que par un succes, verrou automatique,
//! empreintes serialisees qui ne rendent jamais plus qu'on ne leur a donne.

extern crate alloc;

#[path = "../../src/net/security/tls/sha256.rs"]
pub mod sha256_impl;
mod net {
    pub mod security {
        pub mod tls {
            pub use crate::sha256_impl as sha256;
        }
    }
}

#[path = "../../src/users/motdepasse.rs"]
mod motdepasse;
#[path = "../../src/users/verrou.rs"]
mod verrou;

use motdepasse::{Empreinte, LONGUEUR_SEL};
use verrou::*;

#[test]
fn un_pin_previsible_ou_mal_forme_est_refuse() {
    for mauvais in ["", "123", "123456789", "1111", "0000", "1234", "4321", "56789", "12a4", "12 4"] {
        assert!(pin_valide(mauvais).is_err(), "{mauvais:?}");
    }
    for bon in ["1357", "4829", "90210", "73190264"] {
        assert!(pin_valide(bon).is_ok(), "{bon:?}");
    }
}

#[test]
fn un_mot_de_passe_trop_court_ou_uniforme_est_refuse() {
    assert!(mot_de_passe_valide("court").is_err());
    assert!(mot_de_passe_valide("aaaaaaaaaa").is_err());
    assert!(mot_de_passe_valide("un-bon-mot-de-passe").is_ok());
}

#[test]
fn un_schema_relie_quatre_a_neuf_points_distincts() {
    assert!(schema_valide(&[0, 1, 2]).is_err());
    assert!(schema_valide(&[0, 1, 2, 2]).is_err());
    assert!(schema_valide(&[0, 1, 2, 9]).is_err());
    assert!(schema_valide(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 0]).is_err());
    assert!(schema_valide(&[0, 4, 8, 6]).is_ok());
    assert!(schema_valide(&[0, 1, 2, 3, 4, 5, 6, 7, 8]).is_ok());
}

#[test]
fn le_schema_a_une_forme_canonique_stable() {
    let mut s = [0u8; SCHEMA_MAX];
    let n = schema_canonique(&[0, 3, 6, 7, 8], &mut s);
    assert_eq!(&s[..n], b"14789");
    let mut p = [0u8; SCHEMA_MAX];
    let n = schema_depuis_texte("1-4-7-8-9", &mut p).unwrap();
    assert_eq!(&p[..n], &[0, 3, 6, 7, 8]);
    assert!(schema_depuis_texte("1x2", &mut p).is_none());
    assert!(schema_depuis_texte("1234567891", &mut p).is_none());
}

#[test]
fn les_delais_doublent_puis_plafonnent() {
    assert_eq!(delai_apres(0), 0);
    assert_eq!(delai_apres(1), 0);
    assert_eq!(delai_apres(2), 0);
    assert_eq!(delai_apres(3), 5_000);
    assert_eq!(delai_apres(4), 10_000);
    assert_eq!(delai_apres(5), 20_000);
    assert_eq!(delai_apres(9), 320_000);
    assert_eq!(delai_apres(10), 640_000);
    assert_eq!(delai_apres(11), DELAI_MAX_MS);
    assert_eq!(delai_apres(1_000_000), DELAI_MAX_MS);
}

#[test]
fn un_essai_est_refuse_pendant_le_delai_et_remis_a_zero_par_un_succes() {
    let mut e = Essais::neuf();
    assert!(e.peut_essayer(0).is_ok());
    assert_eq!(e.echec(1_000), 0);
    assert_eq!(e.echec(2_000), 0);
    assert_eq!(e.echec(3_000), 5_000);
    assert_eq!(e.peut_essayer(3_000), Err(5_000));
    assert_eq!(e.peut_essayer(7_999), Err(1));
    assert!(e.peut_essayer(8_000).is_ok());
    assert_eq!(e.echec(8_000), 10_000);
    e.succes();
    assert_eq!(e, Essais::neuf());
    assert!(e.peut_essayer(8_001).is_ok());
}

#[test]
fn le_verrou_automatique_respecte_le_delai_choisi() {
    assert!(!doit_verrouiller(10_000_000, 0), "0 = jamais");
    assert!(!doit_verrouiller(59_999, 60_000));
    assert!(doit_verrouiller(60_000, 60_000));
}

#[test]
fn les_domaines_separent_les_facteurs() {
    let mdp = Facteur::MotDePasse.domaine();
    let pin = Facteur::Pin.domaine();
    let sch = Facteur::Schema.domaine();
    assert!(mdp != pin && pin != sch && mdp != sch);
    assert_eq!(Facteur::MotDePasse.bit() | Facteur::Pin.bit() | Facteur::Schema.bit(), 7);
}

#[test]
fn une_empreinte_serialisee_se_relit_et_se_verifie() {
    let sel = [7u8; LONGUEUR_SEL];
    let e = Empreinte::nouvelle("pin:4829", sel, 100);
    let o = e.serialise();
    let r = Empreinte::deserialise(&o).expect("relue");
    assert!(r.verifie("pin:4829"));
    assert!(!r.verifie("pin:4830"));
    assert!(!r.verifie(""));
}

#[test]
fn une_empreinte_mal_formee_ne_devient_jamais_acceptante() {
    let e = Empreinte::nouvelle("x", [1u8; LONGUEUR_SEL], 10).serialise();
    assert!(Empreinte::deserialise(&e[..e.len() - 1]).is_none(), "tronquee");
    let mut drapeau = e;
    drapeau[0] = 2;
    assert!(Empreinte::deserialise(&drapeau).is_none());
    let mut zero = e;
    zero[1..5].copy_from_slice(&0u32.to_be_bytes());
    assert!(Empreinte::deserialise(&zero).is_none(), "zero iteration");
    let mut enorme = e;
    enorme[1..5].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(Empreinte::deserialise(&enorme).is_none(), "iterations demesurees");
    // Un compte verrouille se relit verrouille et refuse tout, y compris vide.
    let v = Empreinte::deserialise(&Empreinte::verrouille().serialise()).unwrap();
    assert!(v.est_verrouille() && !v.verifie("") && !v.verifie("x"));
}
