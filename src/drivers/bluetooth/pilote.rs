// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mise en route du controleur Bluetooth Intel (AX200) sur USB (BOUCHAUD_BT_PILOTE_V1) :
//! detection, version, telechargement du firmware si le controleur est en boot loader,
//! redemarrage, amorce HCI (reset, version, adresse). Etat lisible par `bluetooth etat`.
//!
//! NIVEAU : compile. Pures couches testees sur l'hote ; AUCUNE execution sur controleur reel.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{Ordering};

use super::hci;
use super::intel::{self, Mode, Sfi};
use super::transport::{self, Usb};
use crate::drivers::xhci_active;
use crate::kernel::sync::SleepMutex;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Etape { Aucune, Detecte, VersionLue, FirmwareCharge, Operationnel, Amorce }

struct Etat { etape: Etape, echec: Option<String>, adresse: Option<[u8; 6]>, version: Vec<u8>, remarque: String }

static ETAT: SleepMutex<Etat> = SleepMutex::new(Etat { etape: Etape::Aucune, echec: None, adresse: None, version: Vec::new(), remarque: String::new() });

fn echec(e: Etape, r: String) -> Etape {
    crate::serial_println!("BOUCHAUD_BT etape={:?} statut=ECHEC raison={}", e, r);
    let mut s = ETAT.lock();
    s.echec = Some(r);
    e
}

fn etape(e: Etape, d: &str) -> Etape {
    crate::serial_println!("BOUCHAUD_BT etape={:?} statut=OK {}", e, d);
    let mut s = ETAT.lock();
    s.etape = e;
    s.echec = None;
    e
}

fn attend_ms(ms: u64) {
    let fin = crate::kernel::timer::monotonic_ns() + ms * 1_000_000;
    while crate::kernel::timer::monotonic_ns() < fin {
        xhci_active::poll();
        crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(1));
    }
}

fn attend_present(ms: u64, apres_generation: usize) -> bool {
    let fin = crate::kernel::timer::monotonic_ns() + ms * 1_000_000;
    loop {
        if xhci_active::BT_ENUM.load(Ordering::Relaxed) > apres_generation && xhci_active::bt_present() { return true; }
        if crate::kernel::timer::monotonic_ns() >= fin { return false; }
        attend_ms(20);
    }
}

/// Lit la version et, si le controleur est en boot loader, lui envoie son firmware.
fn amorce_firmware(t: &mut Usb) -> Result<(), (Etape, String)> {
    let usb = xhci_active::BT_IDENTITE.load(Ordering::Relaxed);
    let usb = alloc::format!("usb={:04x}:{:04x}", usb >> 16, usb & 0xffff);
    let brut = match intel::sonde(t, 100)
        .map_err(|e| (Etape::Detecte, alloc::format!("{} version Intel : {}", usb, e)))?
    {
        intel::Sonde::Intel(v) => v,
        intel::Sonde::Standard { fabricant, refus_intel } => {
            // Aucun firmware n'est charge ; l'amorce HCI qui suit dira si le
            // controleur est utilisable tel quel.
            let r = alloc::format!("{} fabricant={} sans chargement de firmware ({})", usb, fabricant, refus_intel);
            crate::serial_println!("BOUCHAUD_BT hci_standard {}", r);
            ETAT.lock().remarque = r;
            return Ok(());
        }
    };
    ETAT.lock().version = brut.clone();
    let Some(v) = intel::lit_version(&brut) else {
        return Err((Etape::Detecte, alloc::format!("version Intel illisible : {:02x?}", brut)));
    };
    etape(Etape::VersionLue, &alloc::format!("variante={:#x} materiel={} firmware={} mode={:?}", v.variante, v.revision_materiel, v.revision_firmware, v.mode));
    match v.mode {
        Mode::Operationnel => Ok(()),
        Mode::BootLoader => {
            let chemin = v.chemin_sfi();
            let octets = crate::drivers::iwx::pilote::lit_firmware(&chemin)
                .ok_or_else(|| (Etape::VersionLue, alloc::format!("firmware absent : {}", chemin)))?;
            let sfi = Sfi::analyse(octets).map_err(|e| (Etape::VersionLue, alloc::format!("firmware invalide : {:?}", e)))?;
            let n = intel::charge(t, &sfi, 250).map_err(|e| (Etape::VersionLue, alloc::format!("chargement {} : {:?}", chemin, e)))?;
            etape(Etape::FirmwareCharge, &alloc::format!("{} morceaux envoyes, firmware demarre", n));
            Ok(())
        }
        Mode::Inconnu(o) => Err((Etape::VersionLue, alloc::format!("mode inconnu {:#x}", o))),
    }
}

/// Un seul demarrage a la fois (fil du boot et `bluetooth demarre`).
static DEMARRAGE_EN_COURS: SleepMutex<()> = SleepMutex::new(());

/// BOUCHAUD_NOYAU_RELEVE_V1 : les verrous du pilote que tient le fil appelant.
pub fn verrous_a_moi() -> u32 { ETAT.est_a_moi() as u32 + DEMARRAGE_EN_COURS.est_a_moi() as u32 }
/// # Safety
/// Voir `SleepMutex::rend_abandonne`.
pub unsafe fn rend_verrous() { ETAT.rend_abandonne(); DEMARRAGE_EN_COURS.rend_abandonne(); }

pub fn demarre() -> Etape {
    let Some(_seul) = DEMARRAGE_EN_COURS.try_lock() else {
        crate::serial_println!("BOUCHAUD_BT demarrage deja en cours");
        return ETAT.lock().etape;
    };
    demarre_exclusif()
}

fn demarre_exclusif() -> Etape {
    ETAT.lock().echec = None;
    let g0 = xhci_active::BT_ENUM.load(Ordering::Relaxed).saturating_sub(1);
    if !attend_present(3000, g0) {
        return echec(Etape::Aucune, String::from("aucun controleur Bluetooth USB (classe E0/01/01) enumere"));
    }
    etape(Etape::Detecte, "controleur HCI USB arme");
    let mut t = Usb;
    // Un boot loader repond par l'interruption OU par le bulk IN : tant que le
    // mode n'est pas connu comme operationnel, les deux portent des evenements.
    transport::mode_amorce(true);
    let verdict = amorce_firmware(&mut t);
    transport::mode_amorce(false);
    if let Err((e, raison)) = verdict {
        return echec(e, raison);
    }
    etape(Etape::Operationnel, "firmware operationnel");
    match hci::amorce(&mut t, 300) {
        Ok(i) => {
            ETAT.lock().adresse = Some(i.adresse);
            let a = i.adresse;
            etape(Etape::Amorce, &alloc::format!("hci={} fabricant={} adresse={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", i.version_hci, i.fabricant, a[0], a[1], a[2], a[3], a[4], a[5]))
        }
        Err(e) => echec(Etape::Operationnel, alloc::format!("amorce HCI : {:?}", e)),
    }
}

pub fn pret() -> bool { ETAT.try_lock().is_some_and(|e| e.etape == Etape::Amorce) }

/// Remet le controleur a zero : plus de recherche, d'annonce ni de liaison.
pub fn eteint() -> bool {
    let Some(_seul) = DEMARRAGE_EN_COURS.try_lock() else { return false };
    let fait = hci::execute(&mut Usb, hci::OP_RESET, &[], 300).is_ok();
    if fait { etape(Etape::Aucune, "radio eteinte"); }
    fait
}

/// Etat en un mot pour le centre de controle.
pub fn etat_court() -> &'static str {
    match ETAT.try_lock() {
        None => "en cours",
        Some(e) => match e.etape {
            Etape::Amorce => "pr\u{ea}t (bluetooth scan)",
            Etape::Aucune if e.echec.is_some() => "contr\u{f4}leur absent ou en \u{e9}chec",
            Etape::Aucune => "non d\u{e9}marr\u{e9} (bluetooth demarre)",
            _ if e.echec.is_some() => "\u{e9}chec au d\u{e9}marrage",
            _ => "d\u{e9}marrage",
        },
    }
}

pub fn resume() -> String {
    let s = ETAT.lock();
    alloc::format!("etape={:?} evenements_perdus={}{}{}{}", s.etape, transport::evenements_perdus(),
        if s.remarque.is_empty() { "" } else { " " }, s.remarque,
        match &s.echec { Some(r) => alloc::format!(" ECHEC={}", r), None => String::new() })
}

/// Connecte un clavier/souris LE, l'appaire, decouvre HOGP, puis injecte ses rapports
/// dans les files d'entree existantes tant que `garde(actif)` le demande
/// (`actif` : ses rapports arrivent). Rend un message de verdict.
pub fn connecte_hid(pair: [u8; 6], type_pair: u8, mut garde: impl FnMut(bool) -> bool) -> Result<String, String> {
    use super::entree::Peripherique;
    use super::lien::{self, Etat};
    let Some(locale) = ETAT.lock().adresse else { return Err(String::from("controleur non amorce : `bluetooth demarre` d'abord")) };
    let mut a = [0u8; 16];
    a.copy_from_slice(&crate::net::security::tls::rng::random32()[..16]);
    // Les adresses HCI sont en ordre du fil (poids faible en premier) ; `adresse` est stockee poids fort en premier.
    let (mut l_fil, p_fil) = (locale, pair);
    l_fil.reverse();
    let mut p_fil2 = p_fil;
    p_fil2.reverse();
    let mut t = Usb;
    let mut l = lien::connecte(&mut t, p_fil2, type_pair, l_fil, a, 600).map_err(String::from)?;
    if !l.appaire(&mut t) { return Err(String::from("envoi de la demande d'appairage")); }
    let mut per = Peripherique::new();
    let mut rapports = 0usize;
    while garde(l.etat == Etat::Actif) {
        xhci_active::poll();
        if !l.pompe(&mut t, &mut |r| { rapports += per.injecte(r); }) { break; }
    }
    match l.etat {
        Etat::Echec(m) => Err(alloc::format!("{} (rapports injectes : {})", m, rapports)),
        e => Ok(alloc::format!("etat={:?} evenements_d_entree={}", e, rapports)),
    }
}
