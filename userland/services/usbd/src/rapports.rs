// SPDX-License-Identifier: MIT OR Apache-2.0
//! Les rapports de clavier et de souris, devenus touches et mouvements.

use std::collections::HashMap;

use crate::hid;
use crate::protocole::de;

/// controleur, slot, point de terminaison.
type Cle = [u8; 3];

struct Point { genre: u8, rapport: u8, source: u8, clavier: hid::EtatClavier, inconnue: u8 }

#[derive(Default)]
pub struct Rapports { points: HashMap<Cle, Point> }

/// Ce qui va au noyau : le genre du message, et ses morceaux.
type Dit<'a> = &'a mut dyn FnMut(u8, &[&[u8]]);

impl Rapports {
    pub fn ajoute(&mut self, cle: Cle, genre: u8, rapport: u8, source: u8) {
        self.points.insert(cle, Point { genre, rapport, source, clavier: hid::EtatClavier::default(), inconnue: 0 });
    }

    pub fn lit(&mut self, cle: Cle, octets: &[u8], dit: Dit) {
        match self.points.get_mut(&cle) {
            Some(p) if p.genre == 1 => process_keyboard_report(p, octets, dit),
            Some(p) if p.genre == 2 => process_mouse_report(p, octets, dit),
            _ => {}
        }
    }

    /// L'appareil est parti : ses touches se relachent, sinon elles se repeteraient sans fin.
    pub fn retire(&mut self, appareil: [u8; 2], dit: Dit) {
        self.points.retain(|cle, p| {
            let reste = cle[..2] != appareil;
            if !reste && p.genre == 1 { p.rapport = 0; process_keyboard_report(p, &[0; 8], dit); }
            reste
        });
    }
}

fn process_keyboard_report(p: &mut Point, octets: &[u8], dit: Dit) {
    let mut sortie = [hid::Evenement { code: 0, etendu: false, appui: false }; hid::EVENEMENTS_MAX];
    let Some(n) = hid::evenements_clavier(&mut p.clavier, p.rapport, octets, &mut sortie) else { return };
    for e in &sortie[..n] { dit(de::TOUCHE, &[&[e.code, e.etendu as u8, e.appui as u8]]); }
    if let Some(usage) = hid::usage_inconnu(p.rapport, octets).filter(|u| *u != p.inconnue) {
        p.inconnue = usage;
        dit(de::JOURNAL, &[format!("BOUCHAUD_CLAVIER_TOUCHE_INCONNUE usage={usage:#04x}").as_bytes()]);
    }
}

fn process_mouse_report(p: &Point, octets: &[u8], dit: Dit) {
    let Some(s) = hid::decode_souris(p.rapport, octets) else { return };
    dit(de::SOURIS, &[&[p.source, s.boutons, s.dx as u8, s.dy as u8, s.roue as u8]]);
}
