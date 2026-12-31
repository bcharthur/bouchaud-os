// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ce qu'un appareil dit de lui-meme : interfaces HID, rapports, radio Bluetooth.
//! PUR : des octets que n'importe quel appareil branche peut choisir.

use crate::protocole::Point;

/// Une interface HID et son point d'entree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Hid {
    pub point: Point,
    pub sous_classe: u8,
    /// Longueur du descripteur de rapport ; 0 : non annonce.
    pub rapport_octets: u16,
}

/// Chaque descripteur d'une configuration, avec son genre. Une longueur impossible arrete tout.
fn chaque<'a>(octets: &'a [u8], mut vu: impl FnMut(u8, &'a [u8])) {
    let mut reste = octets;
    while let [l, genre, ..] = *reste {
        let l = l as usize;
        if l < 2 || l > reste.len() { return; }
        vu(genre, &reste[..l]);
        reste = &reste[l..];
    }
}

fn paquet(d: &[u8]) -> u16 { u16::from_le_bytes([d[4], d[5]]) & 0x07ff }

/// La valeur de configuration, et les interfaces HID a reglage zero.
pub fn interfaces_hid(octets: &[u8]) -> (u8, Vec<Hid>) {
    if octets.len() < 9 || octets[1] != 2 { return (0, Vec::new()); }
    let (mut trouves, mut ici) = (Vec::new(), None::<Hid>);
    chaque(octets, |genre, d| match genre {
        4 if d.len() >= 9 => {
            ici = (d[3] == 0 && d[5] == 3).then(|| Hid {
                point: Point { interface: d[2], protocole: d[7], genre: crate::hid::genre_interface(d[6], d[7]), ..Point::default() },
                sous_classe: d[6], rapport_octets: 0,
            });
        }
        0x21 if d.len() >= 9 => if let Some(i) = &mut ici {
            if let Some(r) = d[6..].chunks_exact(3).take(d[5] as usize).find(|r| r[0] == 0x22) {
                i.rapport_octets = u16::from_le_bytes([r[1], r[2]]);
            }
        },
        5 if d.len() >= 7 && d[2] & 0x80 != 0 && d[3] & 3 == 3 => if let Some(i) = ici {
            trouves.push(Hid { point: Point { adresse: d[2], paquet: paquet(d), intervalle: d[6], ..i.point }, ..i });
        },
        _ => {}
    });
    (octets[5], trouves)
}

/// Les trois points d'un controleur Bluetooth (classe E0, sous-classe 1, protocole 1).
pub fn points_bluetooth(octets: &[u8]) -> Vec<Point> {
    let (mut trouves, mut interface) = (Vec::new(), None);
    chaque(octets, |genre, d| match genre {
        4 if d.len() >= 9 => interface = (d[3] == 0 && d[5..8] == [0xE0, 1, 1]).then_some(d[2]),
        5 if d.len() >= 7 => if let Some(interface) = interface {
            let genre = match (d[2] & 0x80 != 0, d[3] & 3) { (true, 3) => 9, (true, 2) => 10, (false, 2) => 11, _ => return };
            trouves.push(Point { interface, protocole: 0, genre, rapport: 0, adresse: d[2], paquet: paquet(d), intervalle: d[6] });
        },
        _ => {}
    });
    trouves
}

/// Un clavier (1), une souris (2) ou autre chose (0), d'apres le descripteur de
/// rapport ; et l'identifiant des rapports, 0 quand il n'y en a pas.
pub fn classe_le_rapport(octets: &[u8]) -> (u8, u8) {
    let (mut i, mut page, mut usage, mut genre, mut identifiant) = (0usize, 0u32, 0u32, 0u8, 0u8);
    let (mut pointeur, mut x, mut y, mut boutons, mut touches) = (false, false, false, false, false);
    while let Some(&tete) = octets.get(i) {
        i += 1;
        // Element long : longueur, etiquette, puis des octets que personne ne definit.
        if tete == 0xfe {
            let Some(&l) = octets.get(i) else { break };
            i += 2 + l as usize;
            continue;
        }
        let taille = [0, 1, 2, 4][(tete & 3) as usize];
        let Some(valeur) = octets.get(i..i + taille) else { break };
        let valeur = valeur.iter().rev().fold(0u32, |v, o| v << 8 | *o as u32);
        i += taille;
        match ((tete >> 2) & 3, tete >> 4) {
            (1, 0) => {
                page = valeur;
                touches |= page == 7;
                boutons |= page == 9;
            }
            (1, 8) if identifiant == 0 => identifiant = valeur as u8,
            (2, 0) => {
                usage = valeur;
                if page == 1 {
                    match valeur { 1 | 2 => pointeur = true, 0x30 => x = true, 0x31 => y = true, 6 => genre = 1, _ => {} }
                }
            }
            (0, 10) => {
                match (page, usage) { (1, 2) => genre = 2, (1, 6) => genre = 1, _ => {} }
                usage = 0;
            }
            (0, _) => usage = 0,
            _ => {}
        }
    }
    if genre == 0 && touches { genre = 1; }
    if genre == 0 && (pointeur || (x && y) || (boutons && (x || y))) { genre = 2; }
    (genre, identifiant)
}
