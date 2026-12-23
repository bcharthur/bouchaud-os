//! Le reseau a rejoindre au demarrage (BOUCHAUD_WIFI_MEMOIRE_V1). PUR.
//!
//! On garde le nom et la cle derivee (PMK), jamais le mot de passe.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

const ENTETE: &str = "bouchaud-wifi/1";

/// `pmk` absente : reseau ouvert, la ligne reste vide.
pub fn encode(ssid: &[u8], pmk: Option<&[u8; 32]>) -> String {
    let mut s = String::from(ENTETE);
    s.push('\n');
    for champ in [ssid, pmk.map_or(&[][..], |p| &p[..])] {
        for o in champ {
            let _ = write!(s, "{:02x}", o);
        }
        s.push('\n');
    }
    s
}

fn hexa(t: &str) -> Option<Vec<u8>> {
    if t.len() % 2 != 0 || !t.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).ok()).collect()
}

/// `(ssid, pmk)`, ou `None` pour un fichier absent, tronque ou etranger.
pub fn decode(texte: &[u8]) -> Option<(Vec<u8>, Option<[u8; 32]>)> {
    let mut l = core::str::from_utf8(texte).ok()?.lines();
    if l.next()? != ENTETE {
        return None;
    }
    let ssid = hexa(l.next()?)?;
    let pmk = match hexa(l.next()?)? {
        vide if vide.is_empty() => None,
        cle => Some(cle.try_into().ok()?),
    };
    (!ssid.is_empty() && ssid.len() <= 32).then_some((ssid, pmk))
}
