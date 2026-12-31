//! Ce que le noyau garde de la cryptographie : le condensat, le chiffre des
//! fichiers et l'aleatoire.
//!
//! BOUCHAUD_NOYAU_SANS_WEB_V1 : TLS, X.509 et HTTP vivent en anneau 3
//! (`system/tls-core`). Une faute dans la lecture d'un certificat arrete un
//! programme, plus la machine.

pub mod sha256;
pub mod bignum;
pub mod chacha;
pub mod rng;

/// `tls-selftest` : les primitives du noyau contre leurs vecteurs. Le reste se
/// verifie en anneau 3 (`bo-ota --autotest`).
pub fn selftest() {
    let tests: [(&str, fn() -> Result<(), &'static str>); 2] =
        [("SHA-256/HMAC/HKDF", sha256::selftest), ("ChaCha20-Poly1305", chacha::selftest)];
    let mut ok = 0;
    for (name, f) in &tests {
        match f() {
            Ok(()) => { println!("  [OK]   {}", name); ok += 1; }
            Err(e) => println!("  [FAIL] {} : {}", name, e),
        }
    }
    println!("tls-selftest : {}/{} modules crypto valides", ok, tests.len());
}
