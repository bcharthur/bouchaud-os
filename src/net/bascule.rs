//! Internet par le Wi-Fi, pilotage par Ethernet (BOUCHAUD_NET_BASCULE_V1).
//!
//! La pile normale (DHCP, DNS, TCP, Ladybird) n'a qu'une interface. Cette
//! bascule la fait passer sur la radio pendant que le canal de pilotage reste
//! sur la carte filaire, avec le bail filaire fige tel qu'il etait.
//!
//! Elle ne dure jamais indefiniment : retour a Ethernet a l'echeance ou si la
//! liaison Wi-Fi tombe, et rien n'est conserve apres un redemarrage. Une radio
//! defaillante ne doit pas pouvoir couper la machine de son pilotage.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::drivers::e1000;
use crate::kernel::sync::SleepMutex;

#[derive(Clone, Copy)]
struct Filaire {
    ip: [u8; 4],
    passerelle: [u8; 4],
    dns: [u8; 4],
    masque: [u8; 4],
}

static FILAIRE: SleepMutex<Option<Filaire>> = SleepMutex::new(None);
static ECHEANCE_MS: AtomicU64 = AtomicU64::new(0);

/// Fait passer la pile normale sur le Wi-Fi pendant `duree_ms`.
pub fn vers_wifi(duree_ms: u64) -> Result<(), &'static str> {
    if !crate::drivers::iwx::pilote::wifi_connecte() {
        return Err("wifi non connecte");
    }
    let mut memoire = FILAIRE.lock();
    let echeance = crate::kernel::timer::monotonic_ms().saturating_add(duree_ms);
    if memoire.is_some() {
        ECHEANCE_MS.store(echeance, Ordering::Release);
        return Ok(());
    }
    if !super::bail_obtenu() {
        return Err("pas de bail filaire a preserver pour le pilotage");
    }
    let f = Filaire { ip: super::our_ip(), passerelle: super::gateway(), dns: super::dns_server(), masque: super::masque() };
    crate::net::diag_distant::fige_bail(f.ip, f.masque, f.passerelle);
    e1000::prefere_wifi(true);
    super::oublie_bail();
    if super::dhcp::negocie().is_none() {
        restaure(f);
        return Err("aucun bail DHCP par le wifi ; retour a Ethernet");
    }
    *memoire = Some(f);
    ECHEANCE_MS.store(echeance, Ordering::Release);
    super::pose_le_verdict(super::Demarrage::Pret);
    crate::kernel::sysroot::refresh_resolver();
    crate::serial_println!("BOUCHAUD_NET_BASCULE internet=wifi pilotage=ethernet");
    Ok(())
}

/// Rend la pile normale a Ethernet, avec le bail d'avant.
pub fn vers_ethernet() {
    if let Some(f) = FILAIRE.lock().take() {
        restaure(f);
    }
}

fn restaure(f: Filaire) {
    e1000::prefere_wifi(false);
    super::oublie_bail();
    super::set_config(f.ip, f.passerelle, f.dns);
    super::pose_identite_reseau(&[], f.masque);
    crate::net::diag_distant::libere_bail();
    super::pose_le_verdict(super::Demarrage::Pret);
    crate::kernel::sysroot::refresh_resolver();
    crate::serial_println!("BOUCHAUD_NET_BASCULE internet=ethernet");
}

/// Appele par le veilleur de lien.
pub fn surveille() {
    if !e1000::wifi_prefere() {
        return;
    }
    let echue = crate::kernel::timer::monotonic_ms() >= ECHEANCE_MS.load(Ordering::Acquire);
    // L'echeance n'est posee qu'une fois le bail Wi-Fi obtenu : pendant la
    // negociation, le verrou est tenu et il n'y a rien a surveiller.
    if FILAIRE.try_lock().is_some_and(|f| f.is_some()) && (echue || !crate::drivers::iwx::pilote::wifi_connecte()) {
        vers_ethernet();
    }
}
