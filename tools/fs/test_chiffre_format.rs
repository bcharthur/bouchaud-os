//! BOUCHAUD_CHIFFREMENT_V1 -- le chiffre du grand volume, par le code du noyau.
//!
//! Les reponses attendues viennent d'ailleurs : IEEE 1619-2007 (vecteur 10),
//! RFC 7914, et OpenSSL (par `cryptography` et `hashlib` de Python).

extern crate alloc;
#[path = "../../src/fs/chiffre_format.rs"]
mod chiffre;
#[path = "../../src/net/security/tls"]
#[allow(dead_code)]
mod tls { pub mod bignum; pub mod chacha; pub mod sha256; }
use chiffre::*;
use tls::{chacha, sha256::{hmac, sha256}};

fn hex(o: &[u8]) -> String { o.iter().map(|b| format!("{b:02x}")).collect() }
fn octets(h: &str) -> Vec<u8> { (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect() }
fn somme(o: &[u8]) -> u32 { u32::from_le_bytes(sha256(o)[..4].try_into().unwrap()) }

#[test]
fn xts_comme_la_norme() {
    if !processeur() { panic!("ce test exige AES-NI"); }
    let cle = octets("27182818284590452353602874713526624977572470936999595749669676273141592653589793238462643383279502884197169399375105820974944592");
    let x = Xts::neuf(&cle.try_into().unwrap()).unwrap();
    let clair: Vec<u8> = (0..512).map(|i| i as u8).collect();
    let mut d = clair.clone();
    x.chiffre(0xff, &mut d);
    assert_eq!(hex(&d[..32]), "1c3b3a102f770386e4836c99e370cf9bea00803f5e482357a4ae12d414a3e63b");
    x.dechiffre(0xff, &mut d);
    assert_eq!(d, clair);
}

#[test]
fn xts_comme_openssl_sur_vingt_secteurs() {
    let cle: [u8; 64] = core::array::from_fn(|i| (i * 7 + 3) as u8);
    let x = Xts::neuf(&cle).unwrap();
    let clair: Vec<u8> = (0..20).flat_map(|s| (0..512).map(move |i| (i * 31 + s * 5 + (i >> 8)) as u8)).collect();
    let mut d = clair.clone();
    x.chiffre(0x1_2345_6789, &mut d);
    assert_eq!(hex(&sha256(&d)), "20a49ec10860ca4977409ab97c365cde78da2368506087c3f57d7a6d2c775e6a");
    // Lire un seul secteur, n'importe lequel, suffit.
    for s in [0, 7, 8, 19] {
        let mut un = d[s * 512..s * 512 + 512].to_vec();
        x.dechiffre(0x1_2345_6789 + s as u64, &mut un);
        assert_eq!(un, clair[s * 512..s * 512 + 512], "secteur {s}");
        x.dechiffre(3, &mut un);
        assert_ne!(un, clair[s * 512..s * 512 + 512]);
    }
    x.dechiffre(0x1_2345_6789, &mut d);
    assert_eq!(d, clair);
}

// Les copies du noyau, sans XMM. Celles de la libc prennent XMM5 a XMM7 sur certains
// processeurs : le test jugerait la libc du PC, pas le chiffre.
#[no_mangle]
unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    core::arch::asm!("rep movsb", inout("rcx") n => _, inout("rdi") d => _, inout("rsi") s => _, options(nostack, preserves_flags));
    d
}
#[no_mangle]
unsafe extern "C" fn memset(d: *mut u8, o: i32, n: usize) -> *mut u8 {
    core::arch::asm!("rep stosb", inout("rcx") n => _, inout("rdi") d => _, in("al") o as u8, options(nostack, preserves_flags));
    d
}

/// Le noyau chiffre au milieu d'un programme : ses registres doivent lui revenir.
#[test]
fn les_registres_du_programme_lui_reviennent() {
    let x = Xts::neuf(&[9; 64]).unwrap();
    let mut d = vec![0u8; 4096];
    let mut avant = [[0u8; 16]; 16];
    for (i, r) in avant.iter_mut().enumerate() { *r = [i as u8 + 1; 16]; }
    let mut apres = [[0u8; 16]; 16];
    extern "sysv64" fn appelle(x: &Xts, d: *mut u8) { x.chiffre(1, unsafe { core::slice::from_raw_parts_mut(d, 4096) }) }
    unsafe {
        core::arch::asm!(
            "movdqu xmm0, [{a}]", "movdqu xmm1, [{a}+16]", "movdqu xmm2, [{a}+32]", "movdqu xmm3, [{a}+48]",
            "movdqu xmm4, [{a}+64]", "movdqu xmm5, [{a}+80]", "movdqu xmm6, [{a}+96]", "movdqu xmm7, [{a}+112]",
            "call {f}",
            "movdqu [r12], xmm0", "movdqu [r12+16], xmm1", "movdqu [r12+32], xmm2", "movdqu [r12+48], xmm3",
            "movdqu [r12+64], xmm4", "movdqu [r12+80], xmm5", "movdqu [r12+96], xmm6", "movdqu [r12+112], xmm7",
            a = in(reg) avant.as_ptr(), f = sym appelle,
            in("r12") apres.as_mut_ptr(), in("rdi") &x, in("rsi") d.as_mut_ptr(), clobber_abi("sysv64"));
    }
    // Hors du noyau, le code Rust autour se sert lui-meme de XMM : seuls ceux que
    // l'assembleur seul touche (4 a 7) se jugent ici.
    assert_eq!(apres[5..8], avant[5..8]);
}

#[test]
fn scrypt_comme_la_rfc_7914() {
    let mut s = [0u8; 64];
    scrypt(hmac, b"password", b"NaCl", 10, 8, 16, &mut s).unwrap();
    assert_eq!(hex(&s), "fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b3731622eaf30d92e22a3886ff109279d9830dac727afb94a83ee6d8360cbdfa2cc0640");
    let mut s = [0u8; 32];
    let sel: [u8; 16] = core::array::from_fn(|i| i as u8);
    scrypt(hmac, b"mot de passe", &sel, LN, R, P, &mut s).unwrap();
    assert_eq!(hex(&s), "083c5e12ee426f34260e7ba8011f40e0405eae1e15661f032e46f66b7a0cd8ad");
    assert!(scrypt(hmac, b"x", b"y", 40, 8, 1, &mut s).is_none(), "un en-tete mal forme ne reserve pas la memoire");
}

#[test]
fn seul_le_bon_secret_ouvre() {
    let cle: [u8; 64] = core::array::from_fn(|i| i as u8 ^ 0x5a);
    let p = scelle(0, "clé à moi".as_bytes(), &cle, [1; 16], [2; 12], hmac, chacha::seal).unwrap();
    assert!(!p.scelle.windows(8).any(|w| cle.windows(8).any(|c| c == w)), "la cle n'est pas en clair");
    assert_eq!(ouvre(0, &p, "clé à moi".as_bytes(), hmac, chacha::open), Some(cle));
    assert_eq!(ouvre(0, &p, b"cle a moi", hmac, chacha::open), None);
    assert_eq!(ouvre(1, &p, "clé à moi".as_bytes(), hmac, chacha::open), None, "une place ne se deplace pas");
    let mut faux = p;
    faux.scelle[3] ^= 1;
    assert_eq!(ouvre(0, &faux, "clé à moi".as_bytes(), hmac, chacha::open), None);
    // Un cout abaisse par qui tient le disque ne donne pas une autre cle valable.
    let mut faible = p;
    faible.ln = 4;
    assert_eq!(ouvre(0, &faible, "clé à moi".as_bytes(), hmac, chacha::open), None);
    assert_eq!(ouvre(0, &Place::VIDE, b"", hmac, chacha::open), None);
}

#[test]
fn l_entete_survit_a_une_coupure() {
    let p = Place { ln: 15, r: 8, p: 3, sel: [3; 16], nonce: [4; 12], scelle: [5; 80] };
    let vieux = Entete { rang: 6, frontiere: 4096, attente: 16384, places: [p, Place::VIDE] };
    let neuf = Entete { rang: 7, frontiere: FINI, attente: 0, places: [p, p] };
    let (a, b) = (vieux.encode(somme), neuf.encode(somme));
    assert_eq!(Entete::decode(&a, somme), Some(vieux));
    assert_eq!(Entete::choisit(&a, &b, somme), Some(neuf));
    assert_eq!(Entete::choisit(&b, &a, somme), Some(neuf));
    let mut dechire = b;
    dechire[200] ^= 1;
    assert_eq!(Entete::choisit(&dechire, &a, somme), Some(vieux));
    assert_eq!(Entete::choisit(&dechire, &[0; 512], somme), None);
}

#[test]
fn la_cle_de_secours_se_recopie_a_la_main() {
    let alea: [u8; 25] = core::array::from_fn(|i| (i * 11 + 200) as u8);
    let s = secours(&alea);
    assert_eq!(s.len(), 29);
    let v = lit_secours(&s).unwrap();
    assert_eq!(lit_secours(&s.to_lowercase().replace('-', " ")), Some(v));
    assert_eq!(lit_secours(&s.replace('0', "O").replace('1', "l")), Some(v));
    assert_eq!(secours(&v), s);
    for non in ["", "mot de passe", &s[..28], &format!("{s}A"), &s.replace('-', "U")] { assert_eq!(lit_secours(non), None, "{non}"); }
}
