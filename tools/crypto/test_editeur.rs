//! La signature d'une application, d'une ou de deux cles (BOUCHAUD_EDITEUR_PQ_V1).
//! `rustc --edition 2021 --test tools/crypto/test_editeur.rs`
//!
//! `application_signee.txt` : un contenu, puis ce que `signe_application.py` met a
//! sa suite avec une cle, puis avec deux (OpenSSL 3.5, cles jetees ensuite).
#[path = "../../system/update-core/src/ed25519.rs"]
mod ed25519;
#[path = "../../system/update-core/src/editeur.rs"]
mod editeur;
#[path = "../../system/update-core/src/mldsa.rs"]
mod mldsa;
#[path = "../../src/net/security/tls/sha3.rs"]
mod sha3;
use editeur::*;

fn hexa(h: &str) -> Vec<u8> { (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect() }

/// L'empreinte du contenu, sa signature simple, sa signature double.
fn signe() -> ([u8; 64], Vec<u8>, Vec<u8>) {
    let l: Vec<_> = include_str!("application_signee.txt").lines().filter(|l| !l.starts_with('#')).map(hexa).collect();
    let mut h = ed25519::Sha512::new();
    h.update(&l[0]);
    (h.finalize(), l[1].clone(), l[2].clone())
}

#[test]
fn les_deux_formats_se_lisent() {
    let (e, une, deux) = signe();
    assert_eq!((une.len(), deux.len()), (OCTETS_1, OCTETS_2));
    let Some(Signataire::Cle(c)) = signataire(&une, &e) else { panic!("une") };
    let Some(Signataire::Double(d, q)) = signataire(&deux, &e) else { panic!("deux") };
    assert!(c == d && q != [0; 32]);
    let mut fin = b"la fin du programme".to_vec();
    fin.extend(&une);
    assert_eq!((longueur(&fin), signataire(&fin, &e)), (OCTETS_1, Some(Signataire::Cle(c))));
    assert_eq!(signataire(b"un programme non signe", &e), Some(Signataire::Personne));
    assert_eq!(signataire(&deux[1..], &e), Some(Signataire::Personne), "trop court pour en etre une");
}

/// Contre-epreuve : chacune des deux moities compte.
#[test]
fn aucune_moitie_ne_suffit() {
    let (e, une, deux) = signe();
    let zones = [0, 40, 96, 96 + mldsa::CLE - 1, 96 + mldsa::CLE, OCTETS_2 - 17];
    for i in zones {
        let mut f = deux.clone();
        f[i] ^= 1;
        assert_eq!(signataire(&f, &e), None, "octet {i}");
    }
    let mut autre = e;
    autre[0] ^= 1;
    assert!(signataire(&une, &autre).is_none() && signataire(&deux, &autre).is_none());
    // Les 96 premiers octets d'une double ne font pas une simple.
    let mut detachee = deux[..96].to_vec();
    detachee.extend(MAGIE_1);
    assert_eq!(signataire(&detachee, &e), None);
}
