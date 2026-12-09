//! Banc hote des couches Wi-Fi pures, contre les vecteurs de la norme.
//!     rustc --edition 2021 --test -o /tmp/wifi tools/wifi/test_wifi.rs && /tmp/wifi
#[path = "../../src/net/wifi/wpa.rs"]
mod wpa;
#[path = "../../src/net/wifi/trame.rs"]
mod trame;
use trame::*;

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{:02x}", x)).collect() }

#[test]
fn sha1_vecteurs_fips() {
    assert_eq!(hex(&wpa::sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(hex(&wpa::sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(hex(&wpa::sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
        "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
}

#[test]
fn hmac_sha1_rfc2202() {
    assert_eq!(hex(&wpa::hmac_sha1(&[0x0b; 20], b"Hi There")), "b617318655057264e28bc0b6fb378c8ef146be00");
    assert_eq!(hex(&wpa::hmac_sha1(b"Jefe", b"what do ya want for nothing?")),
        "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
    // Cle plus longue que le bloc (RFC 2202, cas 6).
    assert_eq!(hex(&wpa::hmac_sha1(&[0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First")),
        "aa4ae5e15272d00e95705637ce8a3b55ed402112");
}

#[test]
fn pmk_vecteur_ieee_802_11i() {
    // IEEE 802.11i annexe H.4 : « password », SSID « IEEE ».
    assert_eq!(hex(&wpa::pmk(b"password", b"IEEE")),
        "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e");
}

#[test]
fn ptk_est_symetrique_en_adresses_et_nonces() {
    let pmk = wpa::pmk(b"motdepasse", b"Maison");
    let (aa, spa) = ([1u8, 2, 3, 4, 5, 6], [9u8, 8, 7, 6, 5, 4]);
    let (an, sn) = ([0x11u8; 32], [0x22u8; 32]);
    let a = wpa::ptk(&pmk, &aa, &spa, &an, &sn);
    let b = wpa::ptk(&pmk, &spa, &aa, &sn, &an); // l'autre cote ordonne pareil
    assert_eq!(a.len(), 48);
    assert_eq!(a, b);
    assert_ne!(a, wpa::ptk(&wpa::pmk(b"autre", b"Maison"), &aa, &spa, &an, &sn));
}

#[test]
fn mic_depend_de_chaque_octet() {
    let kck = [7u8; 16];
    let mut m = vec![0u8; 95];
    let a = wpa::mic(&kck, &m);
    m[40] ^= 1;
    assert_ne!(a, wpa::mic(&kck, &m));
}

fn balise(ssid: &[u8], canal: u8, ies_sup: &[u8], capacite: u16) -> Vec<u8> {
    let mut t = vec![0x80, 0x00, 0, 0];
    t.extend_from_slice(&[0xff; 6]);
    t.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef, 0x00, 0x01]); // addr2
    t.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef, 0x00, 0x01]); // bssid
    t.extend_from_slice(&[0, 0]);
    t.extend_from_slice(&[0u8; 8]);
    t.extend_from_slice(&100u16.to_le_bytes());
    t.extend_from_slice(&capacite.to_le_bytes());
    t.extend_from_slice(&[0, ssid.len() as u8]); t.extend_from_slice(ssid);
    t.extend_from_slice(&[3, 1, canal]);
    t.extend_from_slice(ies_sup);
    t
}

#[test]
fn une_balise_ouverte_wpa2_et_wpa3() {
    let ouvert = decode_balise(&balise(b"Cafe", 6, &[], 0x0001), -60).unwrap();
    assert_eq!((ouvert.ssid.as_slice(), ouvert.canal, &ouvert.securite), (&b"Cafe"[..], 6, &Securite::Ouvert));
    // RSN CCMP + PSK (akm 2) -> WPA2.
    let rsn2 = [48, 20, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 2, 0, 0];
    let wpa2 = decode_balise(&balise(b"Maison", 11, &rsn2, 0x0011), -45).unwrap();
    assert_eq!(wpa2.securite, Securite::Wpa2);
    assert_eq!(wpa2.canal, 11);
    // akm 8 (SAE) -> WPA3.
    let mut rsn3 = rsn2; rsn3[19] = 8;
    assert_eq!(decode_balise(&balise(b"Neuf", 1, &rsn3, 0x0011), -50).unwrap().securite, Securite::Wpa3);
    // WEP : bit de confidentialite sans RSN.
    assert_eq!(decode_balise(&balise(b"Vieux", 1, &[], 0x0011), -80).unwrap().securite, Securite::Wep);
}

#[test]
fn les_autres_trames_et_les_trames_tronquees_sont_ignorees() {
    let mut donnees = balise(b"x", 1, &[], 0);
    donnees[0] = 0x08; // trame de donnees
    assert!(decode_balise(&donnees, 0).is_none());
    assert!(decode_balise(&balise(b"x", 1, &[], 0)[..30], 0).is_none());
    let mut coupee = balise(b"x", 1, &[], 0);
    coupee.push(221); coupee.push(50);
    assert!(decode_balise(&coupee, 0).is_none(), "un IE qui deborde invalide la trame");
}

#[test]
fn la_fusion_garde_le_meilleur_signal() {
    let mut l = Vec::new();
    fusionne(&mut l, decode_balise(&balise(b"A", 1, &[], 0), -80).unwrap());
    fusionne(&mut l, decode_balise(&balise(b"A", 1, &[], 0), -40).unwrap());
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].rssi, -40);
}
