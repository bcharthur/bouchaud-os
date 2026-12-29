//! Le client TLS du noyau face a un serveur qui ment.
//!
//! Un certificat est PUBLIC : n'importe qui peut l'envoyer. Ce qui prouve
//! l'identite du serveur est `CertificateVerify`, signe avec la cle privee.
//! Ces epreuves jouent un intermediaire qui envoie la vraie chaine
//! d'example.com sans posseder sa cle, ou des messages hors sequence.
//!
//! La pile est celle du noyau (`system/tls-core`), racines comprises. Le cas
//! honnete, avec un vrai serveur OpenSSL, est joue par
//! `tools/ci/test_bo_ota_tls.sh`. Lance par `tools/ci/run_host_tests.sh`.

extern crate alloc;

#[path = "../../system/tls-core/src/lib.rs"]
#[allow(dead_code, unused_attributes, unused_imports)]
mod tls;

use tls::handshake::{self, EtatFlux, Plateforme, Transport};
use tls::record::{self, CipherSuite, DirKeys, KeySchedule};
use tls::{hash, x25519};

/// Le jour ou la chaine a ete relevee : la date de l'epreuve ne vieillit pas.
const JOUR: u64 = 2026_12_29_12_00_00;
const CHAINE: [&[u8]; 3] = [
    include_bytes!("chaine-publique/1.der"),
    include_bytes!("chaine-publique/2.der"),
    include_bytes!("chaine-publique/3.der"),
];

/// Les messages que le faux serveur chiffre apres son ServerHello.
#[derive(Clone)]
enum Message {
    Extensions,
    Certificat(Vec<Vec<u8>>),
    /// `CertificateVerify` avec cette signature.
    Verifie(Vec<u8>),
    /// `Finished` juste : l'intermediaire connait le secret ECDHE.
    Fini,
    Brut(u8, Vec<u8>),
}

struct Menteur {
    vol: Vec<Message>,
    recu: Vec<u8>,
    repondu: bool,
}

fn message(genre: u8, corps: &[u8]) -> Vec<u8> {
    let l = corps.len();
    let mut m = vec![genre, (l >> 16) as u8, (l >> 8) as u8, l as u8];
    m.extend_from_slice(corps);
    m
}

fn certificat(chaine: &[Vec<u8>]) -> Vec<u8> {
    let mut liste = Vec::new();
    for c in chaine {
        liste.extend_from_slice(&[(c.len() >> 16) as u8, (c.len() >> 8) as u8, c.len() as u8]);
        liste.extend_from_slice(c);
        liste.extend_from_slice(&[0, 0]);
    }
    let mut corps = vec![0, (liste.len() >> 16) as u8, (liste.len() >> 8) as u8, liste.len() as u8];
    corps.extend_from_slice(&liste);
    message(11, &corps)
}

impl Transport for Menteur {
    fn fill(&mut self, voulu: usize) -> bool { self.recu.len() >= voulu }
    fn rx(&self) -> &[u8] { &self.recu }
    fn take(&mut self, n: usize) -> Vec<u8> { let n = n.min(self.recu.len()); self.recu.drain(..n).collect() }
    fn etat(&self) -> EtatFlux { EtatFlux::default() }
    fn close(&mut self) {}
    fn send(&mut self, trame: &[u8]) -> bool {
        if self.repondu { return true; }
        self.repondu = true;
        let bonjour = &trame[5..];
        let i = bonjour.windows(4).position(|w| w == [0x00, 0x1d, 0x00, 0x20]).expect("cle X25519");
        let client: [u8; 32] = bonjour[i + 4..i + 36].try_into().unwrap();
        let prive = [0x42u8; 32];
        let mut corps = vec![3, 3];
        corps.extend_from_slice(&[7; 32]);
        corps.extend_from_slice(&[0, 0x13, 0x01, 0, 0, 46, 0, 43, 0, 2, 3, 4, 0, 51, 0, 36, 0, 0x1d, 0, 32]);
        corps.extend_from_slice(&x25519::base_mul(&prive));
        let reponse = message(2, &corps);
        self.recu.extend_from_slice(&[22, 3, 3, (reponse.len() >> 8) as u8, reponse.len() as u8]);
        self.recu.extend_from_slice(&reponse);

        let suite = CipherSuite::from_id(record::TLS_AES_128_GCM_SHA256_ID).unwrap();
        let mut copie = bonjour.to_vec();
        copie.extend_from_slice(&reponse);
        let condensat = |c: &[u8]| hash::digest(suite.hash_alg(), c);
        let ks = KeySchedule::derive_handshake(suite, &x25519::x25519(&prive, &client), &condensat(&copie));
        let mut cles = DirKeys::new(suite, &ks.server_hs);
        for m in self.vol.clone() {
            let m = match m {
                Message::Extensions => message(8, &[0, 0]),
                Message::Certificat(c) => certificat(&c),
                Message::Verifie(s) => {
                    let mut corps = vec![0x04, 0x03, (s.len() >> 8) as u8, s.len() as u8];
                    corps.extend_from_slice(&s);
                    message(15, &corps)
                }
                Message::Fini => message(20, &record::finished_verify(suite, &ks.server_hs, &condensat(&copie))),
                Message::Brut(genre, corps) => message(genre, &corps),
            };
            copie.extend_from_slice(&m);
            for bout in m.chunks(16_000) { self.recu.extend_from_slice(&cles.encrypt(22, bout)); }
        }
        true
    }
}

fn aleatoire(o: &mut [u8]) { o.fill(0x24); }

/// Le verdict du client : (de confiance, nom couvert, expire), ou son refus.
fn joue(vol: Vec<Message>) -> Result<(bool, bool, bool), &'static str> {
    let hote = Plateforme { aleatoire, maintenant: JOUR };
    handshake::connect(Menteur { vol, recu: Vec::new(), repondu: false }, "example.com", &hote)
        .map(|s| (s.report.trusted, s.report.hostname_ok, s.report.expired))
}

fn vraie_chaine() -> Message { Message::Certificat(CHAINE.iter().map(|c| c.to_vec()).collect()) }

/// Temoin : la chaine relevee est bien de confiance. Sans lui, les refus qui
/// suivent ne prouveraient rien.
#[test]
fn la_chaine_publique_est_de_confiance() {
    let chaine = tls::validate::parse_chain(&CHAINE.iter().map(|c| c.to_vec()).collect::<Vec<_>>());
    let v = tls::validate::validate(&chaine, "example.com", JOUR);
    assert!(v.trusted && v.hostname_ok && !v.expired, "{}", v.detail);
}

#[test]
fn un_certificat_sans_preuve_de_la_cle_est_refuse() {
    let r = joue(vec![Message::Extensions, vraie_chaine(), Message::Fini]);
    assert!(r.is_err(), "usurpation acceptee : {r:?}");
}

#[test]
fn une_fausse_preuve_est_refusee() {
    let fausse = vec![0x30, 6, 2, 1, 1, 2, 1, 1];
    assert!(joue(vec![Message::Extensions, vraie_chaine(), Message::Verifie(fausse), Message::Fini]).is_err());
}

#[test]
fn un_serveur_sans_certificat_est_refuse() {
    assert!(joue(vec![Message::Extensions, Message::Fini]).is_err());
    assert!(joue(vec![Message::Fini]).is_err());
}

/// Un second certificat, apres la preuve, ne remplace pas le premier.
#[test]
fn un_message_hors_sequence_est_refuse() {
    let r = joue(vec![Message::Extensions, vraie_chaine(), vraie_chaine(), Message::Fini]);
    assert_eq!(r, Err("message serveur hors sequence"));
    let r = joue(vec![Message::Extensions, Message::Brut(4, vec![0; 8]), vraie_chaine()]);
    assert_eq!(r, Err("message serveur hors sequence"));
}

fn hasard() -> impl FnMut() -> usize {
    let mut e = 0x9e37_79b9_7f4a_7c15u64;
    move || { e ^= e << 13; e ^= e >> 7; e ^= e << 17; e as usize }
}

/// Aucun certificat abime n'arrete la machine, ni n'est cru.
#[test]
fn un_certificat_abime_ne_panique_pas() {
    let mut r = hasard();
    let mut lus = 0;
    for _ in 0..200_000 {
        let mut c = CHAINE[r() % 3].to_vec();
        for _ in 0..1 + r() % 4 { let i = r() % c.len(); c[i] = r() as u8; }
        if r() % 16 == 0 { let l = r() % c.len(); c.truncate(l); }
        lus += tls::x509::parse(&c).is_some() as usize;
    }
    assert!(lus > 1000, "l'epreuve doit aussi passer par des certificats lisibles : {lus}");
    for _ in 0..60 {
        let mut chaine: Vec<Vec<u8>> = CHAINE.iter().map(|c| c.to_vec()).collect();
        // Dans la partie signee de la feuille.
        let i = 8 + r() % (chaine[0].len() - 120);
        chaine[0][i] ^= 1 << (r() % 8);
        let v = tls::validate::validate(&tls::validate::parse_chain(&chaine), "example.com", JOUR);
        assert!(!(v.trusted && v.hostname_ok), "octet {i} modifie, chaine crue");
    }
}

/// Des cles que seul un serveur hostile envoie : refusees, et vite.
#[test]
fn les_cles_absurdes_sont_refusees() {
    use tls::rsa::{verify_pkcs1_sha256, verify_pss_sha256, RsaPubKey};
    for (n, e) in [(vec![], vec![]), (vec![0], vec![3]), (vec![1], vec![3]), (vec![0xff; 1 << 20], vec![1, 0, 1]),
                   (vec![0xff; 256], vec![0xff; 256]), (vec![0xff; 256], vec![2])] {
        let cle = RsaPubKey::new(&n, &e);
        for l in [0, 1, n.len()] {
            assert!(!verify_pss_sha256(&cle, b"m", &vec![0; l]));
            assert!(!verify_pkcs1_sha256(&cle, b"m", &vec![0; l]));
        }
    }
    let mut hors_courbe = [5u8; 65];
    hors_courbe[0] = 4;
    assert!(tls::p256::ecdh(&[9; 32], &hors_courbe).is_none());
    assert!(tls::p256::ecdh(&[9; 32], &tls::p256::derive_pubkey(&[7; 32])).is_some());
}

/// Un vol entier abime : un refus, jamais un arret.
#[test]
fn un_vol_abime_ne_panique_pas() {
    let mut r = hasard();
    for _ in 0..3_000 {
        let vol = (0..1 + r() % 5).map(|_| match r() % 5 {
            0 => Message::Extensions,
            1 => { let mut c = CHAINE[0].to_vec(); let i = r() % c.len(); c[i] = r() as u8; Message::Certificat(vec![c]) }
            2 => Message::Verifie((0..r() % 80).map(|_| r() as u8).collect()),
            3 => Message::Fini,
            _ => Message::Brut([8, 11, 13, 15, 20][r() % 5], (0..r() % 64).map(|_| r() as u8).collect()),
        }).collect();
        assert!(joue(vol).is_err());
    }
}
