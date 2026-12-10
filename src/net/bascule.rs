//! Internet par le Wi-Fi, pilotage par Ethernet (BOUCHAUD_NET_BASCULE_V1).
//!
//! La pile normale (DHCP, DNS, TCP, Ladybird) n'a qu'une interface. Cette
//! bascule la fait passer sur la radio pendant que le canal de pilotage reste
//! sur la carte filaire, avec le bail filaire fige tel qu'il etait.
//!
//! Elle ne dure jamais indefiniment : retour a Ethernet a l'echeance ou si la
//! liaison Wi-Fi tombe, et rien n'est conserve apres un redemarrage. Une radio
//! defaillante ne doit pas pouvoir couper la machine de son pilotage.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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
static EN_NEGOCIATION: AtomicBool = AtomicBool::new(false);
/// Une box peut mettre plusieurs secondes a offrir une adresse a un nouveau
/// poste (2,1 s mesurees sur le Trigkey par la radio) : trois essais longs.
const ESSAIS_DHCP: u32 = 3;

/// Le veilleur de lien doit alors s'abstenir : deux clients DHCP simultanes se
/// prendraient les reponses.
pub fn en_negociation() -> bool { EN_NEGOCIATION.load(Ordering::Acquire) }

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
    EN_NEGOCIATION.store(true, Ordering::Release);
    e1000::prefere_wifi(true);
    super::oublie_bail();
    let obtenu = (0..ESSAIS_DHCP).any(|_| super::dhcp::negocie_avant(super::dhcp::ATTENTE_COMMANDE_MS).is_some());
    EN_NEGOCIATION.store(false, Ordering::Release);
    if !obtenu {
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
