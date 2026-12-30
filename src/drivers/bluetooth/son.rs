// SPDX-License-Identifier: MIT OR Apache-2.0
//! L'enceinte Bluetooth sur la vraie radio (BOUCHAUD_BT_ENCEINTE_V1) : fait
//! tourner l'automate d'`enceinte` et y verse le son de la carte
//! (`hda::vers_enceinte`). Le protocole est dans `enceinte`, le codec dans `sbc`.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;

use super::enceinte::{preparation, relit, retient, Enceinte, Envoi, Etat, Recherche, Trouvee, OP_TAILLES};
use super::hci::{execute, Transport};
use super::lien::Liaison;
use super::transport::Usb;
use super::{pilote, sbc};
use crate::drivers::{hda, radio_pilotage, xhci_active};
use crate::kernel::{task, timer};

const FICHIER: &str = "bluetooth";
/// 5 x 1,28 s d'ecoute, puis les noms qui manquent.
const ECOUTE: u8 = 5;
const RECHERCHE_MAX_MS: u64 = 15_000;

fn prepare(t: &mut Usb) -> bool { preparation().iter().all(|(op, p)| execute(t, *op, p, 100).is_ok()) }

fn souffle() {
    xhci_active::poll();
    task::sleep_ticks(timer::ms_to_ticks(2).max(1));
}

/// Les enceintes et casques en mode appairage, a portee.
pub fn cherche() -> Vec<Trouvee> {
    let mut t = Usb;
    let mut r = Recherche::default();
    if !prepare(&mut t) || !t.envoie_commande(&Recherche::lance(ECOUTE)) { return r.vues; }
    let fin = timer::monotonic_ms() + RECHERCHE_MAX_MS;
    while timer::monotonic_ms() < fin {
        let Some(e) = t.lit_evenement() else { continue };
        match r.evenement(&e) {
            Ok(None) => {}
            Ok(Some(suite)) => if !t.envoie_commande(&suite) { return r.vues; },
            Err(()) => return r.vues,
        }
    }
    t.envoie_commande(&Recherche::arrete());
    r.vues
}

fn cle_retenue(adresse: &[u8; 6]) -> Option<[u8; 16]> {
    let fs = crate::fs::ramfs::fs();
    let f = fs.resolve("/persist/.bouchaud/bluetooth", 0)?;
    relit(&fs.nodes[f].content).filter(|(a, _)| a == adresse).map(|(_, c)| c)
}

/// Connecte l'enceinte et lui envoie le son tant que `garde(actif)` le demande.
pub fn joue(adresse: [u8; 6], mut garde: impl FnMut(bool) -> bool) -> Result<String, String> {
    let mut t = Usb;
    if !pilote::pret() { return Err(String::from("Bluetooth \u{e9}teint")); }
    if !prepare(&mut t) { return Err(String::from("Bluetooth ne r\u{e9}pond pas")); }
    let tailles = execute(&mut t, OP_TAILLES, &[], 100).unwrap_or_default();
    let mut e = Enceinte::appelle(adresse, cle_retenue(&adresse), &tailles);
    let mut flux: Option<sbc::Codeur> = None;
    let (mut pcm, mut trames) = (Vec::new(), Vec::new());
    let (mut paquets, mut sautes) = (0u64, 0u64);
    let mut vu = e.etat;
    let mut radio = true;
    while radio && garde(e.etat == Etat::Joue) {
        souffle();
        while let Some(v) = super::transport::prend_evenement() { e.evenement(&v); }
        while let Some(a) = t.lit_acl() { e.acl(&a); }
        if e.etat != vu {
            vu = e.etat;
            crate::serial_println!("BOUCHAUD_BT_ENCEINTE etat={:?}", vu);
        }
        if let Etat::Echec(_) = e.etat { break; }
        if let Some(c) = e.cle_neuve.take() {
            crate::serial_println!("BOUCHAUD_BT_ENCEINTE cle={}", radio_pilotage::range(FICHIER, &retient(&adresse, &c)));
        }
        if e.etat == Etat::Joue {
            if flux.is_none() {
                if !hda::vers_enceinte(true) {
                    e.raccroche();
                    envoie(&mut t, &mut e);
                    return Err(String::from("Aucune carte son"));
                }
                crate::serial_println!("BOUCHAUD_BT_ENCEINTE joue bitpool={} trames_par_paquet={}", e.bitpool(), e.par_paquet());
            }
            let codeur = flux.get_or_insert_with(|| sbc::Codeur::new(e.bitpool()));
            let n = e.par_paquet();
            while hda::prend_pour_enceinte(&mut pcm, n * sbc::TRAMES) {
                trames.clear();
                for p in pcm.chunks(2 * sbc::TRAMES) { codeur.code(p, &mut trames); }
                if e.engorgee() { sautes += 1; } else { e.joue(&trames, n); paquets += 1; }
            }
        }
        radio = envoie(&mut t, &mut e);
    }
    if flux.is_some() { hda::vers_enceinte(false); }
    crate::serial_println!("BOUCHAUD_BT_ENCEINTE fin etat={:?} paquets={} sautes={} radio={}", e.etat, paquets, sautes, radio as u8);
    let echec = match e.etat { Etat::Echec(m) => Some(m), _ if !radio => Some("Bluetooth ne r\u{e9}pond plus"), _ => None };
    if radio {
        e.raccroche();
        envoie(&mut t, &mut e);
    }
    echec.map_or(Ok(String::new()), |m| Err(String::from(m)))
}

fn envoie(t: &mut Usb, e: &mut Enceinte) -> bool {
    while let Some(envoi) = e.envoi() {
        let parti = match envoi { Envoi::Commande(m) => t.envoie_commande(&m), Envoi::Acl(a) => t.envoie_acl(&a) };
        if !parti { return false; }
    }
    true
}
