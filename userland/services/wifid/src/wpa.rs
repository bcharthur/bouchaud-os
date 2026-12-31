// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cles WPA2-Personnel (BOUCHAUD_WIFI_WPA_V1), PURES : SHA-1, HMAC-SHA1,
//! PBKDF2 (IEEE 802.11i, annexe H.4) et la PRF-512 qui derive la PTK.
//!
//! Ce que le Wi-Fi demande avant meme de parler a une puce : transformer
//! « mot de passe + SSID » en PMK, puis, apres l'echange de nonces de la
//! poignee de main a quatre messages, en PTK ; et verifier le MIC des messages
//! EAPOL. Rien ici ne touche au materiel : tout est verifie contre les vecteurs
//! de la norme et de la RFC 2202 (`tools/wifi/test_wifi.rs`).

extern crate alloc;
use alloc::vec::Vec;

pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for bloc in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([bloc[4 * i], bloc[4 * i + 1], bloc[4 * i + 2], bloc[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d; d = c; c = b.rotate_left(30); b = a; a = t;
        }
        h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b); h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d); h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

pub fn hmac_sha1(cle: &[u8], data: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if cle.len() > 64 {
        k[..20].copy_from_slice(&sha1(cle));
    } else {
        k[..cle.len()].copy_from_slice(cle);
    }
    let mut interne: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    interne.extend_from_slice(data);
    let h1 = sha1(&interne);
    let mut externe: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    externe.extend_from_slice(&h1);
    sha1(&externe)
}

/// PMK = PBKDF2-HMAC-SHA1(mot de passe, SSID, 4096 iterations, 32 octets).
pub fn pmk(mot_de_passe: &[u8], ssid: &[u8]) -> [u8; 32] {
    let mut sortie = [0u8; 32];
    for (bloc, morceau) in sortie.chunks_mut(20).enumerate() {
        let mut sel = ssid.to_vec();
        sel.extend_from_slice(&((bloc as u32) + 1).to_be_bytes());
        let mut u = hmac_sha1(mot_de_passe, &sel);
        let mut t = u;
        for _ in 1..4096 {
            u = hmac_sha1(mot_de_passe, &u);
            for (a, b) in t.iter_mut().zip(u.iter()) {
                *a ^= b;
            }
        }
        morceau.copy_from_slice(&t[..morceau.len()]);
    }
    sortie
}

/// PRF de 802.11i : `longueur` octets (<= 80) pour `etiquette`, `donnees`.
pub fn prf(cle: &[u8], etiquette: &[u8], donnees: &[u8], longueur: usize) -> Vec<u8> {
    let mut r = Vec::new();
    let mut i = 0u8;
    while r.len() < longueur {
        let mut m = etiquette.to_vec();
        m.push(0);
        m.extend_from_slice(donnees);
        m.push(i);
        r.extend_from_slice(&hmac_sha1(cle, &m));
        i += 1;
    }
    r.truncate(longueur);
    r
}

/// PTK CCMP (384 bits : KCK 16 | KEK 16 | TK 16) depuis la PMK, les adresses
/// MAC (AA = point d'acces, SPA = station) et les nonces (ANonce, SNonce).
pub fn ptk(pmk: &[u8; 32], aa: &[u8; 6], spa: &[u8; 6], anonce: &[u8; 32], snonce: &[u8; 32]) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(core::cmp::min(aa, spa));
    d.extend_from_slice(core::cmp::max(aa, spa));
    d.extend_from_slice(core::cmp::min(anonce, snonce));
    d.extend_from_slice(core::cmp::max(anonce, snonce));
    prf(pmk, b"Pairwise key expansion", &d, 48)
}

/// MIC d'un message EAPOL-Key (version 2 : HMAC-SHA1 tronque a 16 octets) ;
/// le champ MIC de `eapol` doit etre a zero.
pub fn mic(kck: &[u8], eapol: &[u8]) -> [u8; 16] {
    let h = hmac_sha1(&kck[..16], eapol);
    let mut m = [0u8; 16];
    m.copy_from_slice(&h[..16]);
    m
}
