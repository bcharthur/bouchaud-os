use aes_kw::KekAes128;
use wifi_hote::eapol::*;
use wifi_hote::wpa;

const AP: [u8; 6] = [0x02, 0xaa, 0, 0, 0, 1];
const STA: [u8; 6] = [0x02, 0xbb, 0, 0, 0, 2];
const ANONCE: [u8; 32] = [0xA1; 32];
const SNONCE: [u8; 32] = [0x5E; 32];

fn pmk() -> [u8; 32] { wpa::pmk(b"MotDePasseWPA2", b"MonReseau") }

fn cles_ap() -> ([u8; 16], [u8; 16]) {
    let p = wpa::ptk(&pmk(), &AP, &STA, &ANONCE, &SNONCE);
    (p[0..16].try_into().unwrap(), p[16..32].try_into().unwrap())
}

fn enveloppe(kek: &[u8; 16], clair: &[u8]) -> Vec<u8> {
    let mut sortie = vec![0u8; clair.len() + 8];
    KekAes128::from(*kek).wrap(clair, &mut sortie).unwrap();
    sortie
}

fn kde_gtk(index: u8, gtk: &[u8]) -> Vec<u8> {
    let mut v = vec![0xdd, (6 + gtk.len()) as u8, 0x00, 0x0f, 0xac, 0x01, index, 0];
    v.extend_from_slice(gtk);
    v
}

fn demandeur() -> Demandeur {
    Demandeur::new(pmk(), STA, AP, ie_rsn_wpa2_psk(), ie_rsn_wpa2_psk(), SNONCE)
}

fn msg3(rejeu: u64, anonce: &[u8; 32], rsn: &[u8], gtk: &[u8]) -> Vec<u8> {
    let (kck, kek) = cles_ap();
    let mut clair = rsn.to_vec();
    clair.extend_from_slice(&kde_gtk(1, gtk));
    while (clair.len() + 8) % 8 != 0 || clair.len() % 8 != 0 {
        clair.push(if clair.len() % 8 == 0 { break } else { 0xdd });
        if clair.len() % 8 != 0 { clair.push(0); }
    }
    let data = enveloppe(&kek, &clair);
    construit_pour_banc(INFO_MSG3, rejeu, anonce, &data, Some(&kck))
}

#[test]
fn la_poignee_de_main_a_quatre_messages_derive_les_cles_et_livre_la_gtk() {
    let (kck, _) = cles_ap();
    let mut d = demandeur();
    // Message 1 : l'AP annonce son nonce.
    let m1 = construit_pour_banc(INFO_MSG1, 1, &ANONCE, &[], None);
    let s = d.recoit(&m1).unwrap();
    let m2 = s.envoyer.expect("message 2");
    assert!(s.ptk.is_none() && !s.termine);
    // L'AP verifie le MIC du message 2 avec SA PTK, et y retrouve le SNonce et l'IE RSN.
    let mut copie = m2.clone();
    let recu: [u8; 16] = copie[81..97].try_into().unwrap();
    copie[81..97].fill(0);
    assert_eq!(wpa::mic(&kck, &copie), recu, "MIC du message 2");
    assert_eq!(&m2[17..49], &SNONCE);
    assert_eq!(&m2[99..], ie_rsn_wpa2_psk().as_slice());
    // Message 3 : GTK chiffree sous la KEK.
    let gtk = [0x77u8; 16];
    let s = d.recoit(&msg3(2, &ANONCE, &ie_rsn_wpa2_psk(), &gtk)).unwrap();
    assert!(s.termine && d.etabli());
    let ptk = s.ptk.unwrap();
    let attendu = wpa::ptk(&pmk(), &AP, &STA, &ANONCE, &SNONCE);
    assert_eq!(&ptk.tk[..], &attendu[32..48]);
    let g = s.gtk.unwrap();
    assert_eq!((g.index, g.cle), (1, gtk.to_vec()));
    let m4 = s.envoyer.unwrap();
    let mut c4 = m4.clone();
    let r4: [u8; 16] = c4[81..97].try_into().unwrap();
    c4[81..97].fill(0);
    assert_eq!(wpa::mic(&kck, &c4), r4, "MIC du message 4");
    assert_eq!(u64::from_be_bytes(m4[9..17].try_into().unwrap()), 2, "le compteur de rejeu est repris");
}

#[test]
fn un_message_3_falsifie_est_refuse_et_aucune_cle_n_est_livree() {
    let mut d = demandeur();
    d.recoit(&construit_pour_banc(INFO_MSG1, 1, &ANONCE, &[], None)).unwrap();
    let mut m3 = msg3(2, &ANONCE, &ie_rsn_wpa2_psk(), &[1; 16]);
    let n = m3.len();
    m3[n - 1] ^= 1;
    assert_eq!(d.recoit(&m3).unwrap_err(), Erreur::Mic);
    assert!(!d.etabli());
    // Mauvais ANonce.
    let mut d = demandeur();
    d.recoit(&construit_pour_banc(INFO_MSG1, 1, &ANONCE, &[], None)).unwrap();
    assert_eq!(d.recoit(&msg3(2, &[0xA2; 32], &ie_rsn_wpa2_psk(), &[1; 16])).unwrap_err(), Erreur::Nonce);
}

#[test]
fn le_rejeu_et_le_desordre_sont_refuses() {
    let mut d = demandeur();
    // Message 3 avant le message 1.
    assert_eq!(d.recoit(&msg3(2, &ANONCE, &ie_rsn_wpa2_psk(), &[1; 16])).unwrap_err(), Erreur::Sequence);
    d.recoit(&construit_pour_banc(INFO_MSG1, 5, &ANONCE, &[], None)).unwrap();
    // Compteur de rejeu non croissant.
    assert_eq!(d.recoit(&msg3(5, &ANONCE, &ie_rsn_wpa2_psk(), &[1; 16])).unwrap_err(), Erreur::Rejeu);
    assert_eq!(d.recoit(&msg3(4, &ANONCE, &ie_rsn_wpa2_psk(), &[1; 16])).unwrap_err(), Erreur::Rejeu);
    assert!(d.recoit(&msg3(6, &ANONCE, &ie_rsn_wpa2_psk(), &[1; 16])).unwrap().termine);
}

#[test]
fn un_message_3_dont_l_ie_rsn_differe_de_la_balise_est_refuse() {
    let mut d = demandeur();
    d.recoit(&construit_pour_banc(INFO_MSG1, 1, &ANONCE, &[], None)).unwrap();
    let mut autre = ie_rsn_wpa2_psk();
    autre[17] = 8; // AKM SAE au lieu de PSK
    assert_eq!(d.recoit(&msg3(2, &ANONCE, &autre, &[1; 16])).unwrap_err(), Erreur::RsnDifferent);
}

#[test]
fn l_echange_de_cle_de_groupe_renouvelle_la_gtk() {
    let (kck, kek) = cles_ap();
    let mut d = demandeur();
    d.recoit(&construit_pour_banc(INFO_MSG1, 1, &ANONCE, &[], None)).unwrap();
    d.recoit(&msg3(2, &ANONCE, &ie_rsn_wpa2_psk(), &[1; 16])).unwrap();
    let mut clair = kde_gtk(2, &[9u8; 16]);
    clair.extend_from_slice(&[0xdd, 0, 0, 0, 0, 0]); // bourrage a 8 octets
    clair.truncate(clair.len() - clair.len() % 8);
    let donnees = enveloppe(&kek, &clair);
    let g = construit_pour_banc(INFO_GROUPE, 3, &[0; 32], &donnees, Some(&kck));
    let s = d.recoit(&g).unwrap();
    assert_eq!(s.gtk.unwrap().index, 2);
    let rep = s.envoyer.unwrap();
    let mut c = rep.clone();
    let r: [u8; 16] = c[81..97].try_into().unwrap();
    c[81..97].fill(0);
    assert_eq!(wpa::mic(&kck, &c), r);
    // Echange de groupe avant l'etablissement : refuse.
    let mut neuf = demandeur();
    assert_eq!(neuf.recoit(&g).unwrap_err(), Erreur::Sequence);
}

#[test]
fn les_trames_tronquees_ou_etrangeres_sont_refusees() {
    let mut d = demandeur();
    assert_eq!(d.recoit(&[0u8; 10]).unwrap_err(), Erreur::Trame);
    let mut m = construit_pour_banc(INFO_MSG1, 1, &ANONCE, &[], None);
    m[1] = 0; // pas EAPOL-Key
    assert_eq!(d.recoit(&m).unwrap_err(), Erreur::Trame);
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
