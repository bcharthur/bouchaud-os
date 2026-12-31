//! Ce qu'un serveur envoie ne doit ni arreter ni remplir la machine.
//!
//! Les modules sont ceux du noyau. Chaque reponse saine est abimee au hasard ;
//! la seule exigence est de rendre la main. Les cas nommes sont ceux qui
//! arretaient le noyau. HTTP est en anneau 3 : ses reponses hostiles sont dans
//! `system/tls-core/src/http.rs`. Lance par `tools/ci/run_host_tests.sh`, debordements
//! verifies comme dans le noyau.
#![allow(dead_code)]
extern crate alloc;

#[path = "../../src/net/encoding/inflate.rs"]
pub mod inflate_reel;
#[path = "../../src/net/application/dns.rs"]
mod dns;

mod net {
    pub use crate::inflate_reel as inflate;
    pub mod ipv4 { pub type Ipv4Addr = [u8; 4]; }
    pub mod tableau {
        pub enum Mesure { DecodeOk, DecodeErreur, Compresse, Decompresse, Http, OctetsHttp }
        impl Mesure { pub fn note(self) {} pub fn ajoute(self, _: u64) {} }
    }
}

#[test]
fn une_reponse_abimee_rend_la_main() {
    let mut e = 0x1234_5678_9abc_def1u64;
    let mut r = move || { e ^= e << 13; e ^= e >> 7; e ^= e << 17; e as usize };
    let saines: [Vec<u8>; 2] = [
        b"\x1f\x8b\x08\0\0\0\0\0\0\x03\x4b\x4c\x4a\x06\0\xc2\x41\x24\x35\x03\0\0\0".to_vec(),
        vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0, 1, b'a', 2, b'f', b'r', 0, 0, 1, 0, 1, 0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4],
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
    }
}
