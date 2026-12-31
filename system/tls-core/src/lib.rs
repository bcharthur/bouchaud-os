//! BOUCHAUD_TLS_PARTAGE_V1 -- la pile TLS 1.3 de Bouchaud, en anneau 3.
//!
//! Le noyau n'en a plus (BOUCHAUD_NOYAU_SANS_WEB_V1) : il ne lit ni certificat,
//! ni reponse HTTP. Il garde le condensat, le chiffre des fichiers et
//! l'aleatoire ; tout sauf ce dernier est ici le fichier meme du noyau, par `#[path]`.
//!
//! L'hote fournit son transport et son horloge (`handshake::Transport`,
//! `handshake::Plateforme`), et `getrandom`.
#![no_std]
extern crate alloc;

pub mod http;

#[path = "../../../src/net/security/tls/sha256.rs"]
pub mod sha256;
#[path = "../../../src/net/security/tls/chacha.rs"]
pub mod chacha;
#[path = "../../../src/net/security/tls/bignum.rs"]
pub mod bignum;

pub mod sha512;
pub mod hash;
pub mod aes;
pub mod gcm;
pub mod x25519;
pub mod sha3;
pub mod mlkem;
pub mod ec;
pub mod p256;
pub mod p384;
pub mod rsa;
pub mod asn1;
pub mod x509;
pub mod roots;
pub mod validate;
pub mod record;
pub mod alert;
pub mod handshake;

/// Chaque primitive contre ses vecteurs de reference : nom et verdict.
pub fn autotest() -> alloc::vec::Vec<(&'static str, Result<(), &'static str>)> {
    alloc::vec![
        ("SHA-256/HMAC/HKDF", sha256::selftest()),
        ("SHA-384/SHA-512", sha512::selftest()),
        ("HMAC/HKDF SHA-256/SHA-384", hash::selftest()),
        ("AES-128/256", aes::selftest()),
        ("AES-GCM", gcm::selftest()),
        ("ChaCha20-Poly1305", chacha::selftest()),
        ("X25519", x25519::selftest()),
        ("SHA-3", sha3::selftest()),
        ("ML-KEM-768 (FIPS 203)", mlkem::selftest()),
        ("P-256/ECDSA", p256::selftest()),
        ("P-384/ECDSA", p384::selftest()),
        ("RSA PKCS#1v1.5 + PSS", rsa::selftest()),
        ("Alertes TLS (RFC 8446)", alert::selftest()),
        ("X.509 (racines)", racines()),
    ]
}

/// Les racines embarquees se lisent, et une racine verifie sa propre signature.
fn racines() -> Result<(), &'static str> {
    let lues = roots::parsed();
    if lues.len() != roots::count() { return Err("racine non parsable"); }
    lues.iter().any(|c| c.subject == c.issuer && x509::verify_signed_by(c, &c.pubkey)).then_some(()).ok_or("aucune racine auto-signee verifiee")
}

#[cfg(test)]
mod tests {
    #[test]
    fn chaque_primitive_tient_ses_vecteurs() {
        for (nom, verdict) in super::autotest() { assert_eq!(verdict, Ok(()), "{nom}"); }
    }
}
