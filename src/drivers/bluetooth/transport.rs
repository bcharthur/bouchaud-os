// SPDX-License-Identifier: MIT OR Apache-2.0
//! Transport HCI sur USB (BOUCHAUD_BT_TRANSPORT_V1) : commandes par controle
//! classe (`xhci_active::bt_envoie_commande`), evenements et ACL recus par les
//! points interruption/bulk IN armes par le pilote xHCI et deposes ici.
//!
//! NIVEAU : compile. Jamais execute sur un controleur reel.

extern crate alloc;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use super::hci::{Remontage, Transport};
use crate::kernel::sync::SpinLock;

const PROFONDEUR: usize = 64;

struct Files {
    evenements: VecDeque<Vec<u8>>,
    acl: VecDeque<Vec<u8>>,
    perdus: u32,
    morceaux: [Remontage; 2],
}

/// Pendant l'amorcage, le bulk IN porte des evenements HCI et non de l'ACL.
static AMORCE: AtomicBool = AtomicBool::new(false);

pub fn mode_amorce(actif: bool) {
    FILES.lock().morceaux = [Remontage::new(), Remontage::new()];
    AMORCE.store(actif, Ordering::Release);
}

static FILES: SpinLock<Files> = SpinLock::new(Files { evenements: VecDeque::new(), acl: VecDeque::new(), perdus: 0, morceaux: [Remontage::new(), Remontage::new()] });

/// Appele par le pilote xHCI pour chaque transfert termine (kind 9 : evenement, 10 : ACL).
/// `paquet` : taille maximale d'un paquet du point, qui dit ou finit un transfert.
pub fn recu(kind: u8, donnees: &[u8], paquet: usize) {
    if donnees.is_empty() { return; }
    let kind = if AMORCE.load(Ordering::Acquire) { 9 } else { kind };
    let mut f = FILES.lock();
    let Some(entier) = f.morceaux[(kind != 9) as usize].recoit(kind != 9, donnees, paquet) else { return };
    let file = if kind == 9 { &mut f.evenements } else { &mut f.acl };
    if file.len() >= PROFONDEUR {
        file.pop_front();
        f.perdus += 1;
        // `file` emprunte `f` : le compteur est incremente apres.
    }
    let file = if kind == 9 { &mut f.evenements } else { &mut f.acl };
    file.push_back(entier);
}

pub fn evenements_perdus() -> u32 { FILES.lock().perdus }

pub fn prend_evenement() -> Option<Vec<u8>> { FILES.lock().evenements.pop_front() }
pub fn prend_acl() -> Option<Vec<u8>> { FILES.lock().acl.pop_front() }

/// Le controleur USB reel, vu comme un `Transport` HCI.
pub struct Usb;

impl Transport for Usb {
    fn envoie_commande(&mut self, octets: &[u8]) -> bool {
        crate::drivers::xhci_active::bt_envoie_commande(octets)
    }
    fn lit_evenement(&mut self) -> Option<Vec<u8>> {
        // Les evenements arrivent par la scrutation HID ; on laisse le temps de passer.
        for _ in 0..20 {
            if let Some(e) = prend_evenement() { return Some(e); }
            crate::drivers::xhci_active::poll();
            // Dormir : une recherche dure des secondes, et une tache du noyau
            // qui tourne garde son coeur.
            crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(1));
        }
        None
    }
}

impl super::intel::TransportAmorce for Usb {
    fn envoie_secure_send(&mut self, commande: &[u8]) -> bool {
        crate::drivers::xhci_active::bt_envoie_acl(commande)
    }
}

impl super::lien::Liaison for Usb {
    fn envoie_acl(&mut self, trame: &[u8]) -> bool { crate::drivers::xhci_active::bt_envoie_acl(trame) }
    fn lit_acl(&mut self) -> Option<Vec<u8>> { prend_acl() }
}
