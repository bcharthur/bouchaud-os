// SPDX-License-Identifier: MIT OR Apache-2.0
//! L'etat du Bluetooth et les ordres qu'on peut lui donner. Le travail est fait par
//! `bluetoothd` (`service`), relance s'il est tombe.

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use super::protocole::vers;
use super::service::{self, Service};
use super::transport;
use crate::drivers::xhci_active;
use crate::kernel::sync::SleepMutex;
use crate::kernel::{task, timer};

/// Les numeros sont ceux que dit `bluetoothd`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Etape { Aucune, Detecte, VersionLue, FirmwareCharge, Operationnel, Amorce }

struct Etat { etape: Etape, echec: Option<String>, remarque: String }

static ETAT: SleepMutex<Etat> = SleepMutex::new(Etat { etape: Etape::Aucune, echec: None, remarque: String::new() });
/// Tenu pendant un ordre : la radio n'a qu'un client a la fois.
static SERVICE: SleepMutex<Option<Service>> = SleepMutex::new(None);

pub fn etape_atteinte(n: u8, remarque: String) {
    let etape = match n { 1 => Etape::Detecte, 2 => Etape::VersionLue, 3 => Etape::FirmwareCharge, 4 => Etape::Operationnel, 5 => Etape::Amorce, _ => return };
    let mut s = ETAT.lock();
    (s.etape, s.echec) = (etape, None);
    if !remarque.is_empty() { s.remarque = remarque; }
}

fn echec(raison: String) {
    let mut s = ETAT.lock();
    crate::serial_println!("BOUCHAUD_BT etape={:?} statut=ECHEC raison={}", s.etape, raison);
    s.echec = Some(raison);
}

fn attend_present(ms: u64) -> bool {
    let fin = timer::monotonic_ms() + ms;
    while !xhci_active::bt_present() {
        if timer::monotonic_ms() >= fin { return false; }
        xhci_active::poll();
        task::sleep_ticks(timer::ms_to_ticks(10).max(1));
    }
    true
}

/// BOUCHAUD_NOYAU_RELEVE_V1 : les verrous du pilote que tient le fil appelant.
pub fn verrous_a_moi() -> u32 { ETAT.est_a_moi() as u32 + SERVICE.est_a_moi() as u32 }
/// # Safety
/// Voir `SleepMutex::rend_abandonne`.
pub unsafe fn rend_verrous() { ETAT.rend_abandonne(); SERVICE.rend_abandonne(); }

/// Un ordre, au service deja lance ou relance. S'il tombe, il repart sans ce qu'il
/// faisait.
fn ordre(place: &mut Option<Service>, genre: u8, charge: &[u8], max_ms: u64, garde: &mut dyn FnMut(bool) -> bool) -> Result<String, String> {
    if place.as_ref().is_none_or(|s| !s.vivant()) { *place = Some(Service::lance(service::PROGRAMME, "Bluetooth")?); }
    let Some(s) = place.as_mut() else { return Err(String::from(service::TOMBE)) };
    service::ordre(s, genre, charge, max_ms, garde).map_err(|(raison, tombe)| {
        if tombe {
            crate::serial_println!("BOUCHAUD_BLUETOOTHD tombe ordre={}", genre);
            *place = None;
            ETAT.lock().etape = Etape::Aucune;
            crate::drivers::radio_pilotage::bluetooth_releve(genre != vers::DEMARRE);
        }
        raison
    })
}

fn demarre_dans(place: &mut Option<Service>) -> Etape {
    {
        let mut s = ETAT.lock();
        (s.etape, s.echec) = (Etape::Aucune, None);
        s.remarque.clear();
    }
    if !attend_present(3000) {
        echec(String::from("aucun controleur Bluetooth USB (classe E0/01/01) enumere"));
        return Etape::Aucune;
    }
    let usb = xhci_active::BT_IDENTITE.load(Ordering::Relaxed).to_le_bytes();
    // Le firmware se charge en quelques secondes.
    if let Err(raison) = ordre(place, vers::DEMARRE, &usb, 60_000, &mut |_| true) { echec(raison); }
    ETAT.lock().etape
}

pub fn demarre() -> Etape {
    let Some(mut place) = SERVICE.try_lock() else {
        crate::serial_println!("BOUCHAUD_BT deja occupe");
        return ETAT.lock().etape;
    };
    demarre_dans(&mut place)
}

fn occupe<T>() -> Result<T, String> { Err(String::from("Bluetooth occup\u{e9}")) }

/// Un ordre a une radio en marche ; le service reparti a neuf est d'abord amorce.
fn ordre_en_marche(genre: u8, charge: &[u8], max_ms: u64, garde: &mut dyn FnMut(bool) -> bool) -> Result<String, String> {
    let Some(mut place) = SERVICE.try_lock() else { return occupe() };
    if ETAT.lock().etape != Etape::Amorce { return Err(String::from("Bluetooth \u{e9}teint")); }
    if place.as_ref().is_none_or(|s| !s.vivant()) && demarre_dans(&mut place) != Etape::Amorce { return Err(String::from("Bluetooth ne r\u{e9}pond pas")); }
    ordre(&mut place, genre, charge, max_ms, garde)
}

pub fn pret() -> bool { ETAT.try_lock().is_some_and(|e| e.etape == Etape::Amorce) }

/// Remet le controleur a zero : plus de recherche, d'annonce ni de liaison.
pub fn eteint() -> bool {
    let fait = ordre_en_marche(vers::ETEINT, &[], 10_000, &mut |_| true).is_ok();
    if fait { ETAT.lock().etape = Etape::Aucune; }
    fait
}

/// Les appareils a portee, un par ligne.
pub fn cherche() -> Result<String, String> { ordre_en_marche(vers::CHERCHE, &[], 45_000, &mut |_| true) }

/// Connecte un clavier, une souris (type 0 ou 1) ou une enceinte (2), et le sert
/// tant que `garde(actif)` le demande (`actif` : il est connecte).
pub fn connecte(adresse: [u8; 6], genre: u8, mut garde: impl FnMut(bool) -> bool) -> Result<String, String> {
    let mut charge = Vec::from([genre.min(2)]);
    charge.extend_from_slice(&adresse);
    charge.extend_from_slice(&crate::net::security::tls::rng::random32()[..16]);
    if genre == 2 { charge.extend(crate::fs::secrets::relis(service::SECRET).unwrap_or_default()); }
    ordre_en_marche(vers::CONNECTE, &charge, u64::MAX, &mut garde)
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
    alloc::format!("etape={:?} transferts_perdus={}{}{}{}", s.etape, transport::perdus(),
        if s.remarque.is_empty() { "" } else { " " }, s.remarque,
        match &s.echec { Some(r) => alloc::format!(" ECHEC={}", r), None => String::new() })
}
