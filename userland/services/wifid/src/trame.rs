// SPDX-License-Identifier: MIT OR Apache-2.0
//! Trames de gestion 802.11 (BOUCHAUD_WIFI_TRAME_V1), PURES : decodage des
//! balises (beacon) et reponses de sondage, d'ou sort la liste des reseaux
//! visibles (SSID, canal, securite, RSSI). C'est la moitie « lecture » d'un
//! scan ; l'envoi des requetes et la reception passent par la puce.

extern crate alloc;
use alloc::vec::Vec;

pub use super::protocole::{Reseau, Securite};

const MGMT: u8 = 0;
const SOUS_PROBE_RESP: u8 = 5;
const SOUS_BEACON: u8 = 8;
const IE_SSID: u8 = 0;
const IE_DS: u8 = 3;
const IE_RSN: u8 = 48;
const IE_VENDEUR: u8 = 221;

/// Une balise 5 GHz n'annonce pas son canal (pas d'element « DS Parameter Set ») :
/// celui sur lequel la radio l'a recue fait foi. Sans cela le reseau sort au
/// « canal 0 », sur lequel on ne peut pas se connecter.
pub fn sur_canal(mut r: Reseau, canal: u8) -> Reseau {
    if r.canal == 0 { r.canal = canal; }
    r
}

/// Decode une balise ou une reponse de sondage. `None` : autre trame, ou tronquee.
pub fn decode_balise(trame: &[u8], rssi: i8) -> Option<Reseau> {
    if trame.len() < 24 + 12 {
        return None;
    }
    let fc = trame[0];
    let (type_, sous) = ((fc >> 2) & 3, fc >> 4);
    if type_ != MGMT || !matches!(sous, SOUS_BEACON | SOUS_PROBE_RESP) {
        return None;
    }
    let mut bssid = [0u8; 6];
    bssid.copy_from_slice(&trame[16..22]);
    let capacite = u16::from_le_bytes([trame[34], trame[35]]);
    let mut r = Reseau {
        bssid,
        ssid: Vec::new(),
        canal: 0,
        securite: if capacite & 0x0010 != 0 { Securite::Wep } else { Securite::Ouvert },
        rssi,
    };
    let mut i = 36;
    while i + 2 <= trame.len() {
        let (id, l) = (trame[i], trame[i + 1] as usize);
        if i + 2 + l > trame.len() {
            return None;
        }
        let v = &trame[i + 2..i + 2 + l];
        match id {
            IE_SSID => r.ssid = v.to_vec(),
            IE_DS if l == 1 => r.canal = v[0],
            IE_RSN => r.securite = securite_rsn(v),
            IE_VENDEUR if v.len() >= 4 && v[..4] == [0x00, 0x50, 0xF2, 0x01]
                && r.securite != Securite::Wpa2 && r.securite != Securite::Wpa3 => r.securite = Securite::Wpa,
            _ => {}
        }
        i += 2 + l;
    }
    Some(r)
}

/// RSN : WPA3 si la suite d'authentification SAE (8) est annoncee, sinon WPA2.
fn securite_rsn(v: &[u8]) -> Securite {
    // version(2) groupe(4) n_paires(2) paires(4*n) n_akm(2) akm(4*m)
    if v.len() >= 8 {
        let n = u16::from_le_bytes([v[6], v[7]]) as usize;
        let a = 8 + 4 * n;
        if v.len() >= a + 2 {
            let m = u16::from_le_bytes([v[a], v[a + 1]]) as usize;
            for k in 0..m {
                let o = a + 2 + 4 * k;
                if v.len() >= o + 4 && v[o..o + 3] == [0x00, 0x0F, 0xAC] && v[o + 3] == 8 {
                    return Securite::Wpa3;
                }
            }
        }
    }
    Securite::Wpa2
}

/// N'importe qui peut emettre des balises : au-dela, le plus faible cede sa place.
const RESEAUX_MAX: usize = 128;

/// Fusionne un reseau vu : un BSSID deja connu garde son meilleur RSSI.
pub fn fusionne(liste: &mut Vec<Reseau>, r: Reseau) {
    if let Some(x) = liste.iter_mut().find(|x| x.bssid == r.bssid) {
        x.rssi = x.rssi.max(r.rssi);
        if x.ssid.is_empty() { x.ssid = r.ssid; }
    } else if liste.len() < RESEAUX_MAX {
        liste.push(r);
    } else if let Some(faible) = liste.iter_mut().min_by_key(|x| x.rssi).filter(|x| x.rssi < r.rssi) {
        *faible = r;
    }
}

/// IE RSN (48) d'une balise de `bssid`, octets complets (identifiant et longueur compris).
pub fn ie_rsn(t: &[u8], bssid: &[u8; 6]) -> Option<Vec<u8>> {
    if t.len() < 36 || t[16..22] != bssid[..] || (t[0] >> 4) != 8 {
        return None;
    }
    let mut i = 36;
    while i + 2 <= t.len() {
        let l = t[i + 1] as usize;
        if i + 2 + l > t.len() {
            return None;
        }
        if t[i] == 48 {
            return Some(t[i..i + 2 + l].to_vec());
        }
        i += 2 + l;
    }
    None
}
