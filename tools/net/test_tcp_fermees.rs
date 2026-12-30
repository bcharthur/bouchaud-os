//! Ce qu'apprend un appareil qui envoie a une connexion que nous avons fermee.
//! `rustc --edition 2021 --test tools/net/test_tcp_fermees.rs`
extern crate alloc;
#[path = "../../src/net/transport/fermees.rs"]
mod fermees;
use fermees::{Fermees, Qui, Reponse, MAX};

const A: Qui = ([192, 168, 1, 20], 50_000, 8080);
const ACK: u8 = 0x10;
const FIN: u8 = 0x01;
const SYN: u8 = 0x02;
const RST: u8 = 0x04;

#[test]
fn qui_envoie_encore_apprend_que_c_est_fini() {
    let mut f = Fermees::neuves();
    assert_eq!(f.voit(A, ACK, 1, 2, 100, 0), None, "une connexion inconnue n'est pas la notre");
    f.ferme(A, 501, 0);
    assert_eq!(f.voit(A, ACK, 9_000, 501, 1_460, 5), Some(Reponse::Rompt { seq: 501 }));
    // Et encore, si cette reponse s'est perdue.
    assert_eq!(f.voit(A, ACK, 9_000, 501, 1_460, 900), Some(Reponse::Rompt { seq: 501 }));
    assert_eq!(f.voit((A.0, 50_001, 8080), ACK, 1, 2, 100, 5), None, "ni un autre port, ni une autre machine");
    assert_eq!(f.voit(([192, 168, 1, 21], A.1, A.2), ACK, 1, 2, 100, 5), None);
}

#[test]
fn une_fin_normale_reste_normale() {
    let mut f = Fermees::neuves();
    f.ferme(A, 501, 0);
    assert_eq!(f.voit(A, ACK, 9_000, 501, 0, 5), None, "un simple acquittement n'appelle rien");
    assert_eq!(f.voit(A, ACK | FIN, u32::MAX, 501, 0, 6), Some(Reponse::Acquitte { seq: 501, ack: 0 }));
}

#[test]
fn une_connexion_neuve_sur_les_memes_ports_n_est_jamais_coupee() {
    for drapeaux in [SYN, SYN | ACK, RST] {
        let mut f = Fermees::neuves();
        f.ferme(A, 501, 0);
        assert_eq!(f.voit(A, drapeaux, 1, 0, 0, 10), None);
        assert_eq!(f.voit(A, ACK, 2, 3, 1_000, 20), None);
        assert!(f.vides());
    }
}

#[test]
fn la_liste_reste_courte_et_s_oublie() {
    let mut f = Fermees::neuves();
    for p in 0..MAX as u16 + 5 { f.ferme((A.0, p, 80), 1, 0); }
    assert_eq!(f.voit((A.0, 0, 80), ACK, 1, 2, 9, 1), None, "la plus ancienne est partie");
    assert!(f.voit((A.0, 5, 80), ACK, 1, 2, 9, 1).is_some());
    assert_eq!(f.voit((A.0, 6, 80), ACK, 1, 2, 9, 120_000), None);
    f.ferme(A, 1, 120_000);
    assert!(f.voit(A, ACK, 1, 2, 9, 120_001).is_some());
}
