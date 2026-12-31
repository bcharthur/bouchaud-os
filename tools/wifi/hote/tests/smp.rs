use wifi_hote::smp::*;

fn be(h: &str) -> [u8; 16] {
    let mut o = [0u8; 16];
    for i in 0..16 { o[15 - i] = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap(); }
    o
}

// Specification Bluetooth Core, volume 3 partie H, annexe D (echantillons c1 et s1).
#[test]
fn c1_suit_l_exemple_de_la_specification() {
    let k = [0u8; 16];
    let r = be("5783D52156AD6F0E6388274EC6702EE0");
    // Les nombres de la specification sont ecrits poids fort en premier : le fil est l'inverse.
    let preq: [u8; 7] = { let mut a = [0x07, 0x07, 0x10, 0x00, 0x00, 0x01, 0x01]; a.reverse(); a };
    let pres: [u8; 7] = { let mut a = [0x05, 0x00, 0x08, 0x00, 0x00, 0x03, 0x02]; a.reverse(); a };
    let ia: [u8; 6] = [0xA6, 0xA5, 0xA4, 0xA3, 0xA2, 0xA1];
    let ra: [u8; 6] = [0xB6, 0xB5, 0xB4, 0xB3, 0xB2, 0xB1];
    assert_eq!(c1(&k, &r, &preq, &pres, 1, &ia, 0, &ra), be("1E1E3FEF878988EAD2A74DC5BEF13B86"));
}

#[test]
fn s1_suit_l_exemple_de_la_specification() {
    let k = [0u8; 16];
    let r1 = be("000F0E0D0C0B0A091122334455667788");
    let r2 = be("010203040506070899AABBCCDDEEFF00");
    assert_eq!(s1(&k, &r1, &r2), be("9A1FE1F0E8B0F49B5B4216AE796DA062"));
}

// Un « peripherique » qui fait le meme calcul : l'echange complet doit aboutir au meme STK.
#[test]
fn l_echange_complet_donne_la_meme_cle_des_deux_cotes() {
    let (ia, ra) = ([1, 2, 3, 4, 5, 6], [9, 8, 7, 6, 5, 4]);
    let (malea, salea) = ([0x11u8; 16], [0x22u8; 16]);
    let mut m = Smp::new(ia, 0, ra, 0, malea);
    let preq = m.demarre();
    assert_eq!(preq[0], OP_DEMANDE);
    let pres = [OP_REPONSE, 0x03, 0x00, 0x01, 16, 0x00, 0x01];
    let mut preq7 = [0u8; 7]; preq7.copy_from_slice(&preq);
    let o = m.recoit(&pres);
    assert_eq!(o.envoyer[0][0], OP_CONFIRMATION);
    let tk = [0u8; 16];
    let mut sconf = vec![OP_CONFIRMATION];
    sconf.extend_from_slice(&c1(&tk, &salea, &preq7, &pres, 0, &ia, 0, &ra));
    let o = m.recoit(&sconf);
    assert_eq!(o.envoyer[0][0], OP_ALEA);
    let mut srand = vec![OP_ALEA];
    srand.extend_from_slice(&salea);
    let o = m.recoit(&srand);
    assert_eq!(o.stk, Some(s1(&tk, &salea, &malea)));
    assert_eq!(m.etape, Etape::Chiffrement);
}

#[test]
fn une_confirmation_falsifiee_fait_echouer_l_appairage() {
    let (ia, ra) = ([1, 2, 3, 4, 5, 6], [9, 8, 7, 6, 5, 4]);
    let mut m = Smp::new(ia, 0, ra, 0, [0x11; 16]);
    m.demarre();
    m.recoit(&[OP_REPONSE, 0x03, 0, 1, 16, 0, 1]);
    let mut sconf = vec![OP_CONFIRMATION]; sconf.extend_from_slice(&[0xAA; 16]);
    m.recoit(&sconf);
    let mut srand = vec![OP_ALEA]; srand.extend_from_slice(&[0x22; 16]);
    let o = m.recoit(&srand);
    assert!(o.stk.is_none());
    assert_eq!(m.etape, Etape::Echec(ECHEC_CONFIRMATION));
    assert_eq!(o.envoyer[0], vec![OP_ECHEC, ECHEC_CONFIRMATION]);
}

#[test]
fn un_pdu_hors_sequence_est_refuse() {
    let mut m = Smp::new([0; 6], 0, [0; 6], 0, [0; 16]);
    m.demarre();
    let o = m.recoit(&[OP_ALEA; 17]);
    assert_eq!(m.etape, Etape::Echec(ECHEC_INATTENDU));
    assert_eq!(o.envoyer.len(), 1);
}

#[test]
fn une_cle_courte_est_refusee() {
    for taille in [0, 7, 15] {
        let mut m = Smp::new([1; 6], 0, [2; 6], 0, [0x11; 16]);
        m.demarre();
        let o = m.recoit(&[OP_REPONSE, 0x03, 0, 1, taille, 0, 1]);
        assert_eq!((m.etape, &o.envoyer[0][..]), (Etape::Echec(6), &[OP_ECHEC, 6][..]));
    }
}
