//! Ce qu'un serveur envoie ne doit ni arreter ni remplir la machine.
//!
//! Les modules sont les vrais : ceux du noyau, et la lecture HTTP des programmes
//! (`system/tls-core/src/http.rs`), sortie du noyau. Chaque reponse saine est
//! abimee au hasard ; la seule exigence est de rendre la main. Lance par
//! `tools/ci/run_host_tests.sh`, debordements verifies comme dans le noyau.
#![allow(dead_code)]
extern crate alloc;

#[path = "../../src/net/encoding/inflate.rs"]
pub mod inflate_reel;
#[path = "../../src/net/application/dns.rs"]
mod dns;
#[path = "../../system/tls-core/src/http.rs"]
mod http;
/// La date des certificats, que ces epreuves ne lisent pas.
mod validate { pub fn stamp(_: u64, _: u64, _: u64, _: u64, _: u64, _: u64) -> u64 { 0 } }

mod net {
    pub use crate::inflate_reel as inflate;
    pub mod ipv4 { pub type Ipv4Addr = [u8; 4]; }
    pub mod tableau {
        pub enum Mesure { DecodeOk, DecodeErreur, Compresse, Decompresse, Http, OctetsHttp }
        impl Mesure { pub fn note(self) {} pub fn ajoute(self, _: u64) {} }
    }
}

const TETE: &str = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";

#[test]
fn une_taille_de_morceau_demesuree_est_un_morceau_incomplet() {
    for taille in ["ffffffffffffffff", "fffffffffffffff0", "7fffffffffffffff"] {
        let brut = format!("{TETE}{taille}\r\nabc\r\n0\r\n\r\n");
        assert!(!http::http_complet(brut.as_bytes()));
        assert!(http::analyse(brut.as_bytes()).unwrap().corps.len() <= 10, "rien de plus que ce qui est arrive");
    }
    // Plus grande que ce qui se compte : la reponse est refusee.
    let brut = format!("{TETE}1ffffffffffffffffffff\r\nabc\r\n0\r\n\r\n");
    assert!(!http::http_complet(brut.as_bytes()) && http::analyse(brut.as_bytes()).is_none());
    let sain = format!("{TETE}3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n");
    assert!(http::http_complet(sain.as_bytes()));
    assert_eq!(http::analyse(sain.as_bytes()).unwrap().corps, b"abcde");
}

#[test]
fn un_accent_dans_un_en_tete_ne_coupe_pas_un_caractere() {
    let r = http::analyse("HTTP/1.1 200 OK\r\nabcdefghij\u{e9}: 1\r\nLocation: /\u{e9}t\u{e9}\r\n\r\n".as_bytes()).unwrap();
    assert_eq!(r.entete("location"), Some("/\u{e9}t\u{e9}"));
    // Un octet isole n'est pas du texte : la reponse est refusee, sans arret.
    assert!(http::analyse(b"HTTP/1.1 200 OK\r\nabcdefghij\xe9: 1\r\n\r\n").is_none());
}

#[test]
fn une_longueur_mensongere_ne_fait_pas_passer_un_corps_coupe_pour_entier() {
    let tete = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n";
    assert!(!http::http_complet(format!("{tete}5\r\nabc").as_bytes()));
    let entier = format!("{tete}5\r\nabcde\r\n0\r\n\r\n");
    assert!(http::http_complet(entier.as_bytes()));
    assert_eq!(http::analyse(entier.as_bytes()).unwrap().corps, b"abcde");
    let demesuree = b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\nabc";
    assert!(!http::http_complet(demesuree));
    assert_eq!(http::analyse(demesuree).unwrap().corps, b"abc");
}

#[test]
fn une_reponse_abimee_rend_la_main() {
    let mut e = 0x1234_5678_9abc_def1u64;
    let mut r = move || { e ^= e << 13; e ^= e >> 7; e ^= e << 17; e as usize };
    let saines: [Vec<u8>; 4] = [
        b"\x1f\x8b\x08\0\0\0\0\0\0\x03\x4b\x4c\x4a\x06\0\xc2\x41\x24\x35\x03\0\0\0".to_vec(),
        vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0, 1, b'a', 2, b'f', b'r', 0, 0, 1, 0, 1, 0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4],
        format!("{TETE}5;e=1\r\n<html\r\n1\r\n>\r\n0\r\n\r\n").into_bytes(),
        b"HTTP/1.1 302 Found\r\nLocation: //a/b\r\nContent-Length: 9\r\n\r\nabcdefghi".to_vec(),
    ];
    assert_eq!(inflate_reel::gzip_decode(&saines[0]).unwrap(), b"abc");
    for _ in 0..60_000 {
        let mut o = saines[r() % saines.len()].clone();
        for _ in 0..1 + r() % 5 {
            let i = r() % o.len();
            match r() % 4 {
                0 => o[i] = r() as u8,
                1 => o[i] = [0, 255, b'<', b'&', b';', b'\n', b'f', 0xc0][r() % 8],
                2 => { o.insert(i, r() as u8); }
                _ => { let j = i + r() % (o.len() - i); let bout = o[i..j].to_vec(); o.extend_from_slice(&bout); }
            }
        }
        if r() % 8 == 0 { let l = r() % o.len(); o.truncate(l); }
        let _ = inflate_reel::gzip_decode(&o);
        let _ = dns::parse_response(&o, 0x1234);
        let _ = dns::nom_et_adresses(&o);
        let _ = http::http_complet(&o);
        if let Some(r) = http::analyse(&o) { assert!(r.corps.len() <= o.len()); }
    }
}
