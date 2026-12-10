//! Essai de trafic Wi-Fi ISOLE (BOUCHAUD_WIFI_ESSAI_V1). PUR.
//!
//! La pile reseau n'a qu'une interface active et Ethernet porte le canal de
//! pilotage. Pour prouver que le Wi-Fi achemine vraiment des trames, on emet un
//! DHCPDISCOVER directement sur la radio et on attend l'OFFER : cela exige
//! l'association, les cles installees, l'emission et la reception. Rien n'est
//! configure (pas de DHCPREQUEST).

extern crate alloc;
use alloc::vec::Vec;

const MAGIE: [u8; 4] = [99, 130, 83, 99];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Offre {
    pub adresse: [u8; 4],
    pub serveur: [u8; 4],
    pub routeur: Option<[u8; 4]>,
    pub dns: Option<[u8; 4]>,
}

fn somme_ip(entete: &[u8]) -> u16 {
    let mut s: u32 = entete.chunks(2).map(|m| u16::from_be_bytes([m[0], m[1]]) as u32).sum();
    while s > 0xffff {
        s = (s & 0xffff) + (s >> 16);
    }
    !(s as u16)
}

/// Trame Ethernet complete d'un DHCPDISCOVER (reponse demandee en diffusion).
pub fn decouverte(mac: [u8; 6], xid: u32) -> Vec<u8> {
    let mut bootp = alloc::vec![0u8; 236];
    bootp[0] = 1; // requete
    bootp[1] = 1; // Ethernet
    bootp[2] = 6;
    bootp[4..8].copy_from_slice(&xid.to_be_bytes());
    bootp[10] = 0x80; // diffusion
    bootp[28..34].copy_from_slice(&mac);
    bootp.extend_from_slice(&MAGIE);
    bootp.extend_from_slice(&[53, 1, 1, 55, 3, 1, 3, 6, 255]);
    bootp.resize(300, 0);

    let longueur_udp = 8 + bootp.len();
    let mut ip = [0u8; 20];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&((20 + longueur_udp) as u16).to_be_bytes());
    ip[8] = 64;
    ip[9] = 17;
    ip[16..20].copy_from_slice(&[255; 4]);
    let s = somme_ip(&ip);
    ip[10..12].copy_from_slice(&s.to_be_bytes());

    let mut t = Vec::with_capacity(14 + 20 + longueur_udp);
    t.extend_from_slice(&[0xff; 6]);
    t.extend_from_slice(&mac);
    t.extend_from_slice(&[0x08, 0x00]);
    t.extend_from_slice(&ip);
    t.extend_from_slice(&[0, 68, 0, 67]);
    t.extend_from_slice(&(longueur_udp as u16).to_be_bytes());
    t.extend_from_slice(&[0, 0]); // somme UDP facultative en IPv4
    t.extend_from_slice(&bootp);
    t
}

/// L'OFFER qui repond a `xid`, ou `None` pour toute autre trame.
pub fn offre(trame: &[u8], xid: u32) -> Option<Offre> {
    if trame.len() < 14 + 20 || trame[12..14] != [0x08, 0x00] {
        return None;
    }
    let ip = &trame[14..];
    let entete = (ip[0] & 0x0f) as usize * 4;
    if entete < 20 || ip.len() < entete + 8 + 240 || ip[9] != 17 {
        return None;
    }
    let udp = &ip[entete..];
    if udp[0..4] != [0, 67, 0, 68] {
        return None;
    }
    let b = &udp[8..];
    if b[0] != 2 || b[4..8] != xid.to_be_bytes() || b[236..240] != MAGIE {
        return None;
    }
    let quatre = |v: &[u8]| -> Option<[u8; 4]> { v.get(..4)?.try_into().ok() };
    let mut o = Offre { adresse: quatre(&b[16..])?, serveur: [0; 4], routeur: None, dns: None };
    let (mut i, mut est_offre) = (240, false);
    while i + 1 < b.len() && b[i] != 255 {
        if b[i] == 0 {
            i += 1;
            continue;
        }
        let l = b[i + 1] as usize;
        let v = b.get(i + 2..i + 2 + l)?;
        match b[i] {
            53 => est_offre = v == [2],
            54 => o.serveur = quatre(v)?,
            3 => o.routeur = quatre(v),
            6 => o.dns = quatre(v),
            _ => {}
        }
        i += 2 + l;
    }
    est_offre.then_some(o)
}
