//! ML-KEM-768 et SHA-3 contre les vecteurs publies par le NIST (ACVP, FIPS 203),
//! et par recoupement avec le calcul exact (BOUCHAUD_POST_QUANTIQUE_V1).
//! `rustc --edition 2021 --test tools/crypto/test_mlkem.rs`
#[path = "../../src/net/security/tls/mlkem.rs"]
mod mlkem;
#[path = "../../src/net/security/tls/sha3.rs"]
mod sha3;
use mlkem::*;
use sha3::*;

const VECTEURS: &str = include_str!("mlkem768.txt");

fn hexa(h: &str) -> Vec<u8> { (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect() }
fn n<const N: usize>(h: &str) -> [u8; N] { hexa(h).try_into().unwrap() }
fn cas(genre: &str) -> Vec<Vec<&'static str>> {
    VECTEURS.lines().filter_map(|l| l.strip_prefix(genre)?.strip_prefix(' ')).map(|l| l.split(' ').collect()).collect()
}

#[test]
fn les_empreintes_sont_celles_de_fips_202() {
    assert!(sha3::selftest().is_ok());
    let c = cas("sha3");
    assert_eq!(c.len(), 6);
    for v in c {
        let m: Vec<u8> = (0..v[0].parse::<usize>().unwrap()).map(|i| i as u8).collect();
        assert_eq!(sha3_256(&m)[..], hexa(v[1])[..]);
        assert_eq!(sha3_512(&m)[..], hexa(v[2])[..]);
        // Presse par morceaux inegaux : la meme suite.
        for (e, attendu) in [(Eponge::shake128(), hexa(v[3])), (Eponge::shake256(), hexa(v[4]))] {
            let (mut e, mut s) = (e.absorbe(&m[..m.len() / 3]).absorbe(&m[m.len() / 3..]), vec![0; attendu.len()]);
            for morceau in s.chunks_mut(37) { e.presse(morceau); }
            assert_eq!(s, attendu);
        }
    }
}

#[test]
fn les_cles_sont_celles_du_nist() {
    let c = cas("cles");
    assert_eq!(c.len(), 25);
    for v in c {
        let (ek, dk) = cles(&n(v[0]), &n(v[1]));
        assert_eq!((sha3_256(&ek)[..].to_vec(), sha3_256(&dk)[..].to_vec()), (hexa(v[2]), hexa(v[3])));
    }
}

#[test]
fn enfermer_est_ce_que_le_nist_attend() {
    let c = cas("enferme");
    assert_eq!(c.len(), 5);
    for v in c {
        let (secret, porte) = enferme(&n(v[0]), &n(v[1])).unwrap();
        assert_eq!((secret, sha3_256(&porte)), (n(v[2]), n(v[3])));
    }
}

#[test]
fn ouvrir_rend_le_secret_ou_un_autre_sans_le_dire() {
    // Deux messages justes, deux truques : le NIST dit aussi quel autre secret.
    let c = cas("ouvre");
    assert_eq!(c.len(), 4);
    for v in c { assert_eq!(ouvre(&n(v[0]), &n(v[1])), n(v[2])); }
}

#[test]
fn une_cle_mal_formee_est_refusee() {
    let c = cas("controle");
    assert!(c.iter().any(|v| v[1] == "0") && c.iter().any(|v| v[1] == "1"));
    for v in c { assert_eq!(enferme(&n(v[0]), &[7; 32]).is_some(), v[1] == "1"); }
}

#[test]
fn tout_bit_change_change_le_secret() {
    let (ek, dk) = cles(&[9; 32], &[8; 32]);
    let (secret, c) = enferme(&ek, &[7; 32]).unwrap();
    assert_eq!(ouvre(&dk, &c), secret);
    for i in (0..CT * 8).step_by(61) {
        let mut f = c;
        f[i / 8] ^= 1 << (i % 8);
        assert_ne!(ouvre(&dk, &f), secret);
    }
    assert!(mlkem::selftest().is_ok());
}
