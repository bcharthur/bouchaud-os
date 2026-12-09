// SPDX-License-Identifier: MIT OR Apache-2.0
//! Raccord des rapports HID Bluetooth a la couche d'entree existante
//! (BOUCHAUD_BT_ENTREE_V1) : un clavier ou une souris Bluetooth produit les
//! MEMES evenements qu'un clavier ou une souris USB, par le meme decodeur
//! (`xhci_active::hid`, i.e. `usb/hid/decodage.rs`) et les memes files (`keyboard::push_scancode`,
//! `mouse::inject_usb_report`). Aucune file d'entree parallele.

use super::att::{GenreRapport, Rapport};
use crate::drivers::xhci_active::hid;

/// Etat d'un peripherique HID Bluetooth connecte.
pub struct Peripherique {
    source_souris: usize,
    clavier: hid::EtatClavier,
}

impl Peripherique {
    pub fn new() -> Self {
        Peripherique { source_souris: crate::drivers::mouse::reserve_source_souris(), clavier: hid::EtatClavier::default() }
    }

    /// Injecte un rapport recu en notification ; rend le nombre d'evenements produits.
    pub fn injecte(&mut self, r: &Rapport) -> usize {
        match r.genre {
            GenreRapport::Clavier => {
                let mut sortie = [hid::Evenement { code: 0, etendu: false, appui: false }; hid::EVENEMENTS_MAX];
                let Some(n) = hid::evenements_clavier(&mut self.clavier, 0, &r.octets, &mut sortie) else { return 0 };
                for e in &sortie[..n] {
                    if e.etendu {
                        crate::drivers::keyboard::push_scancode(0xe0);
                    }
                    crate::drivers::keyboard::push_scancode(if e.appui { e.code } else { e.code | 0x80 });
                }
                n
            }
            GenreRapport::Souris => {
                let Some(s) = hid::decode_souris(0, &r.octets) else { return 0 };
                crate::drivers::mouse::inject_usb_report(self.source_souris, s.boutons, s.dx, s.dy, s.roue);
                1
            }
        }
    }
}

impl Drop for Peripherique {
    fn drop(&mut self) {
        crate::drivers::mouse::libere_source_souris(self.source_souris);
    }
}
