//! Nommer un element sans en remplacer un autre.
//!
//! Pur, et partage : le montage des cles USB (`cle_usb`) et l'application
//! Fichiers (`userland/apps/fichiers`) nomment de la meme facon.
//! Tests : `tools/gui/test_atelier.rs`.

use alloc::string::String;

/// Premier nom libre : « base », puis « base 2 », « base 3 »... La casse
/// compte (noms exacts).
pub fn nom_libre(base: &str, existants: &[&str]) -> String {
    if !existants.contains(&base) {
        return base.into();
    }
    let mut n = 2usize;
    loop {
        let candidat = alloc::format!("{} {}", base, n);
        if !existants.contains(&candidat.as_str()) {
            return candidat;
        }
        n += 1;
    }
}
