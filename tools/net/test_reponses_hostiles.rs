//! Ce qu'un serveur envoie ne doit ni arreter ni remplir la machine.
//!
//! Les modules sont ceux du noyau. Chaque reponse saine est abimee au hasard ;
//! la seule exigence est de rendre la main. Les cas nommes sont ceux qui
//! arretaient le noyau. Lance par `tools/ci/run_host_tests.sh`, debordements
//! verifies comme dans le noyau.
#![allow(dead_code)]
extern crate alloc;

#[path = "../../src/net/encoding/inflate.rs"]
pub mod inflate_reel;
#[path = "../../src/net/application/hpack.rs"]
mod hpack;
#[path = "../../src/net/application/html.rs"]
mod html;
#[path = "../../src/net/application/cookies.rs"]
mod cookies;
#[path = "../../src/net/application/dns.rs"]
mod dns;
#[path = "../../src/net/application/http.rs"]
mod http;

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
    for taille in ["ffffffffffffffff", "fffffffffffffff0", "1ffffffffffffffffffff", "7fffffffffffffff"] {
        let brut = format!("{TETE}{taille}\r\nabc\r\n0\r\n\r\n");
        assert!(!http::is_complete(brut.as_bytes()));
        assert!(http::parse_response(brut.as_bytes()).unwrap().body.is_empty());
    }
    let sain = format!("{TETE}3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n");
    assert!(http::is_complete(sain.as_bytes()));
    assert_eq!(http::parse_response(sain.as_bytes()).unwrap().body, b"abcde");
}

#[test]
fn un_accent_dans_un_en_tete_ne_coupe_pas_un_caractere() {
    cookies::store_from_raw("www.ex.org", "HTTP/1.1 200 OK\r\nabcdefghij\u{e9}: 1\r\nSet-Cookie: s=1\r\n\r\n".as_bytes());
    assert_eq!(cookies::header_for("www.ex.org").as_deref(), Some("s=1"));
}

#[test]
fn une_bombe_hpack_est_refusee() {
    // Une entree de 4 Kio, puis des milliers d'octets qui la designent.
    let mut bloc = vec![0x40, 1, b'a', 0x7f, 0xa1, 0x1e];
    bloc.extend_from_slice(&[b'v'; 4000]);
    assert_eq!(hpack::Decoder::new().decode(&bloc).map(|e| e[0].1.len()), Some(4000));
    bloc.extend_from_slice(&[0xbe; 60_000]);
    assert!(hpack::Decoder::new().decode(&bloc).is_none());
    // Agrandir la table au-dela de ce que nous annoncons est une faute.
    assert!(hpack::Decoder::new().decode(&[0x3f, 0xe1, 0xff, 0x03]).is_none());
}

#[test]
fn une_reponse_abimee_rend_la_main() {
    let mut e = 0x1234_5678_9abc_def1u64;
    let mut r = move || { e ^= e << 13; e ^= e >> 7; e ^= e << 17; e as usize };
    let page = "<!doctype html><html><head><title>T&eacute;st</title><style>p{}</style><script>a<b</script></head>\
        <body><h1>Un</h1><p class='x' id=y>a &amp; b &#233; &#x1F600; &#99999999999;<a href=\"/x?y=1\">l</a><img src=i><br/>\
        <!-- c --><table><tr><td>1</td></tr></table><ul><li>z</ul></body></html>";
    let saines: Vec<Vec<u8>> = vec![
        format!("{TETE}5;e=1\r\n<html\r\n1\r\n>\r\n0\r\n\r\n").into_bytes(),
        format!("HTTP/1.1 302 Found\r\nLocation: //a/b\r\nSet-Cookie: a=b; Domain=.ex.org; Max-Age=3\r\nContent-Length: 9\r\n\r\nabcdefghi").into_bytes(),
        b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 23\r\n\r\n\x1f\x8b\x08\0\0\0\0\0\0\x03\x4b\x4c\x4a\x06\0\xc2\x41\x24\x35\x03\0\0\0".to_vec(),
        page.as_bytes().to_vec(),
        vec![0x82, 0x86, 0x84, 0x41, 0x8c, 0xf1, 0xe3, 0xc2, 0xe5, 0xf2, 0x3a, 0x6b, 0xa0, 0xab, 0x90, 0xf4, 0xff, 0x40, 1, b'a', 1, b'b', 0xbe, 0x3f, 0x10],
        vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0, 1, b'a', 2, b'f', b'r', 0, 0, 1, 0, 1, 0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4],
    ];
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
        let _ = http::is_complete(&o);
        if let Some(reponse) = http::parse_response(&o) { let _ = reponse.is_html(); }
        cookies::store_from_raw("hasard.org", &o);
        let _ = cookies::header_for("hasard.org");
        let _ = hpack::Decoder::new().decode(&o);
        let _ = dns::parse_response(&o, 0x1234);
        let _ = dns::nom_et_adresses(&o);
        let _ = html::render(&o, "http://www.ex.org/a");
    }
    assert!(cookies::count() <= 200);
}
