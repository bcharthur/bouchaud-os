use wifi_hote::ccmp::*;

fn entete(retry: bool, pm: bool, seq: u16) -> Vec<u8> {
    let mut m = vec![0u8; 24];
    m[0] = 0x88; // donnees QoS
    m[1] = 0x41 | (retry as u8) << 3 | (pm as u8) << 4; // ToDS + protege
    m[4..10].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    m[10..16].copy_from_slice(&[0xa, 0xb, 0xc, 0xd, 0xe, 0xf]);
    m[16..22].copy_from_slice(&[9, 8, 7, 6, 5, 4]);
    m[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
    m
}

const TK: [u8; 16] = *b"0123456789abcdef";

#[test]
fn aller_retour_et_taille() {
    let m = entete(false, false, 5);
    let h = EnteteMac { mac: &m, qos: Some([3, 0]) };
    let clair = b"bonjour Bouchaud OS, trame CCMP";
    let c = chiffre(&TK, &h, 0x0102_0304_0506, 0, clair);
    assert_eq!(c.len(), TAILLE_ENTETE + clair.len() + TAILLE_MIC);
    assert_ne!(&c[8..8 + clair.len()], clair);
    let (p, pn) = dechiffre(&TK, &h, &c).unwrap();
    assert_eq!((p.as_slice(), pn), (&clair[..], 0x0102_0304_0506));
}

#[test]
fn falsification_mauvaise_cle_et_mauvais_pn_sont_refuses() {
    let m = entete(false, false, 1);
    let h = EnteteMac { mac: &m, qos: Some([0, 0]) };
    let c = chiffre(&TK, &h, 7, 1, b"donnees");
    let mut t = c.clone(); t[10] ^= 1;
    assert_eq!(dechiffre(&TK, &h, &t).err(), Some(ErreurCcmp::Mic));
    assert_eq!(dechiffre(b"fedcba9876543210", &h, &c).err(), Some(ErreurCcmp::Mic));
    let mut pn = c.clone(); pn[0] ^= 1; // PN different => nonce different
    assert_eq!(dechiffre(&TK, &h, &pn).err(), Some(ErreurCcmp::Mic));
    // Autre adresse source (A2) => nonce different.
    let mut m2 = m.clone(); m2[10] ^= 1;
    assert_eq!(dechiffre(&TK, &EnteteMac { mac: &m2, qos: Some([0, 0]) }, &c).err(), Some(ErreurCcmp::Mic));
    assert_eq!(dechiffre(&TK, &h, &c[..10]).err(), Some(ErreurCcmp::Court));
    let mut sans_extiv = c.clone(); sans_extiv[3] = 0;
    assert_eq!(dechiffre(&TK, &h, &sans_extiv).err(), Some(ErreurCcmp::EnteteInvalide));
}

#[test]
fn les_champs_masques_de_l_aad_ne_changent_pas_le_mic() {
    // Retry, gestion d'energie et numero de sequence sont masques : une
    // retransmission (autre SC, retry) doit rester valide.
    let a = entete(false, false, 1);
    let b = entete(true, true, 900);
    let c = chiffre(&TK, &EnteteMac { mac: &a, qos: Some([5, 0xff]) }, 42, 0, b"identique");
    // Meme TID (5), bits hauts du QoS Control masques.
    assert!(dechiffre(&TK, &EnteteMac { mac: &b, qos: Some([5, 0x00]) }, &c).is_ok());
    // Une autre adresse destinataire (A1) est AUTHENTIFIEE : refus.
    let mut d = a.clone(); d[4] ^= 0x80;
    assert!(dechiffre(&TK, &EnteteMac { mac: &d, qos: Some([5, 0]) }, &c).is_err());
    // Un autre TID l'est aussi.
    assert!(dechiffre(&TK, &EnteteMac { mac: &a, qos: Some([6, 0]) }, &c).is_err());
}

#[test]
fn entete_ccmp_et_lecture_du_pn_sont_reciproques() {
    for pn in [0u64, 1, 0xffff, 0x1_0000, 0x0102_0304_0506, 0xffff_ffff_ffff] {
        for k in 0..4u8 {
            assert_eq!(lit_entete(&entete_ccmp(pn, k)), Some((pn, k)));
        }
    }
    assert_eq!(lit_entete(&[0; 8]), None, "ExtIV absent");
}

#[test]
fn aes_key_wrap_vecteur_rfc3394() {
    let kek: [u8; 16] = core::array::from_fn(|i| i as u8);
    let env = [0x1F, 0xA6, 0x8B, 0x0A, 0x81, 0x12, 0xB4, 0x47, 0xAE, 0xF3, 0x4B, 0xD8, 0xFB, 0x5A, 0x7B, 0x82,
               0x9D, 0x3E, 0x86, 0x23, 0x71, 0xD2, 0xCF, 0xE5];
    let clair = desenveloppe_cle(&kek, &env).expect("RFC 3394 4.1");
    let attendu: Vec<u8> = (0..16).map(|i| (i * 0x11) as u8).collect();
    assert_eq!(clair, attendu);
    let mut mauvais = env; mauvais[3] ^= 1;
    assert!(desenveloppe_cle(&kek, &mauvais).is_none(), "integrite verifiee");
    assert!(desenveloppe_cle(&kek, &env[..16]).is_none());
}
