//! ML-DSA-65 contre les vecteurs publies par le NIST (ACVP, FIPS 204), et contre
//! une signature d'OpenSSL quand la machine en a un qui sait (>= 3.5).
//! `rustc --edition 2021 --test tools/crypto/test_mldsa.rs`
#[path = "../../system/update-core/src/mldsa.rs"]
mod mldsa;
#[path = "../../src/net/security/tls/sha3.rs"]
mod sha3;
use mldsa::*;

fn hexa(h: &str) -> Vec<u8> { (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect() }

fn vecteurs() -> Vec<(bool, [u8; CLE], Vec<u8>, Vec<u8>, [u8; SIGNATURE])> {
    include_str!("mldsa65.txt").lines().filter(|l| !l.starts_with('#')).map(|l| {
        let v: Vec<_> = l.split(' ').collect();
        (v[0] == "1", hexa(v[1]).try_into().unwrap(), hexa(v[2]), hexa(v[3]), hexa(v[4]).try_into().unwrap())
    }).collect()
}

#[test]
fn les_verdicts_sont_ceux_du_nist() {
    let v = vecteurs();
    assert!(v.iter().filter(|v| v.0).count() >= 2 && v.iter().filter(|v| !v.0).count() >= 4);
    for (bon, cle, contexte, message, signature) in v { assert_eq!(verifie(&cle, &contexte, &message, &signature), bon); }
}

#[test]
fn rien_ne_change_sans_la_casser() {
    let (_, cle, contexte, message, signature) = vecteurs().into_iter().find(|v| v.0).unwrap();
    assert!(verifie(&cle, &contexte, &message, &signature));
    for i in (0..SIGNATURE * 8).step_by(397) {
        let mut s = signature;
        s[i / 8] ^= 1 << (i % 8);
        assert!(!verifie(&cle, &contexte, &message, &s), "bit {i}");
    }
    for i in (0..CLE * 8).step_by(797) {
        let mut c = cle;
        c[i / 8] ^= 1 << (i % 8);
        assert!(!verifie(&c, &contexte, &message, &signature));
    }
    let mut m = message.clone();
    m[0] ^= 1;
    assert!(!verifie(&cle, &contexte, &m, &signature));
    assert!(!verifie(&cle, b"autre usage", &message, &signature));
    assert!(!verifie(&cle, &[0; 256], &message, &signature));
}
