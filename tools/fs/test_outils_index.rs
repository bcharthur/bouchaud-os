//! BOUCHAUD_VOLUME_OUTILS_V1 -- l'index du volume « outils », par le code du
//! noyau, avec la vraie verification Ed25519 et un index signe par OpenSSL
//! (`tools/paquets/volume_rustrover.py --outils`, cle jetable de ce test).

#[path = "../../src/fs/outils_index.rs"]
mod index;
#[allow(dead_code)]
#[path = "../../system/update-core/src/ed25519.rs"]
mod ed25519;
use index::*;

const BLOC: usize = 8 << 20;
include!("outils_index_temoin.rs");

fn juge(brut: &[u8], complete: bool, plancher: u64) -> Result<u64, &'static str> {
    admis(brut, BLOC, complete, plancher, |m, s| ed25519::verifie(&CLE, m, s)).map(|i| i.sequence)
}

#[test]
fn temoin_signe_par_openssl() {
    let i = lis(&TEMOIN, BLOC, false).unwrap();
    assert_eq!((i.sequence, i.octets, i.entrees.len()), (7, 10240, ENTREE));
    assert_eq!(juge(&TEMOIN, false, 7), Ok(7));
}

#[test]
fn anti_retour() {
    assert_eq!(juge(&TEMOIN, false, 8), Err("retour_en_arriere"));
}

#[test]
fn toute_alteration_est_refusee() {
    for i in 0..TEMOIN.len() {
        let mut x = TEMOIN;
        x[i] ^= 1 << (i % 8);
        assert!(juge(&x, false, 0).is_err(), "octet {i}");
    }
}

#[test]
fn autre_cle_refusee() {
    let mut cle = CLE;
    cle[0] ^= 1;
    assert_eq!(admis(&TEMOIN, BLOC, false, 0, |m, s| ed25519::verifie(&cle, m, s)), Err("signature"));
}

#[test]
fn longueurs() {
    for n in 0..TEMOIN.len() {
        assert_eq!(lis(&TEMOIN[..n], BLOC, true), None);
    }
    let mut garde = [0u8; PLACE];
    garde[..TEMOIN.len()].copy_from_slice(&TEMOIN);
    assert_eq!(juge(&garde, true, 0), Ok(7));
    assert_eq!(lis(&garde, BLOC, false), None);
    garde[PLACE - 1] = 1;
    assert_eq!(lis(&garde, BLOC, true), None);
    // Le plus gros index tient dans sa place.
    assert!(ENTETE + OCTETS_MAX.div_ceil(BLOC) * ENTREE + SIGNATURE <= PLACE);
}
