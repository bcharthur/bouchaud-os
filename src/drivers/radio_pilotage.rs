//! Pilotage des radios a distance (BOUCHAUD_RADIO_PILOTAGE_V1) : les actions que
//! BRDP peut demander, en LISTE FERMEE, et le releve de leur resultat.
//!
//! Une action dure parfois des dizaines de secondes (scan, firmware) : elle
//! s'execute dans un fil noyau, une a la fois, et le client relit `radio status`.
//! BRDP n'existe que dans une image portant un jeton (profil LAB).
//!
//! La cle Wi-Fi (PMK) provisionnee reste en RAM : ni disque, ni journal.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};

use crate::drivers::bluetooth;
use crate::drivers::iwx::pilote as wifi;
use crate::kernel::sync::SleepMutex;

pub const ACTIONS: [&str; 10] = [
    "wifi-demarre", "wifi-diag", "wifi-scan", "wifi-connecte",
    "wifi-trafic", "bt-demarre", "bt-scan", "bt-diag",
    "wifi-internet", "ethernet-internet",
];

/// Duree de la bascule Internet par Wi-Fi, apres laquelle Ethernet reprend.
const DUREE_BASCULE_MS: u64 = 15 * 60 * 1000;

/// Action en cours (numero dans `ACTIONS`, a partir de 1), 0 si aucune.
static EN_COURS: AtomicU8 = AtomicU8::new(0);
/// Nombre d'actions terminees : le client sait que le releve est le sien.
static TERMINEES: AtomicU32 = AtomicU32::new(0);

struct Releve {
    action: u8,
    reussie: bool,
    texte: String,
}

static RELEVE: SleepMutex<Releve> = SleepMutex::new(Releve { action: 0, reussie: false, texte: String::new() });
static IDENTIFIANTS: SleepMutex<Option<(Vec<u8>, [u8; 32])>> = SleepMutex::new(None);

/// Retient le reseau a joindre (ecrase le precedent).
pub fn provisionne(ssid: &[u8], pmk: [u8; 32]) {
    *IDENTIFIANTS.lock() = Some((ssid.to_vec(), pmk));
    crate::serial_println!("BOUCHAUD_RADIO identifiants wifi recus (ssid de {} octets)", ssid.len());
}

pub fn provisionne_deja() -> bool {
    IDENTIFIANTS.try_lock().map_or(true, |i| i.is_some())
}

/// Lance l'action `n` (a partir de 1). `false` si une autre tourne ou si le fil est refuse.
pub fn lance(n: u8) -> bool {
    if n == 0 || n as usize > ACTIONS.len() {
        return false;
    }
    if EN_COURS.compare_exchange(0, n, Ordering::AcqRel, Ordering::Relaxed).is_err() {
        return false;
    }
    if !crate::kernel::task::spawn_noyau(fil, "radio-action") {
        EN_COURS.store(0, Ordering::Release);
        return false;
    }
    true
}

pub fn en_cours() -> u8 { EN_COURS.load(Ordering::Acquire) }
pub fn terminees() -> u32 { TERMINEES.load(Ordering::Acquire) }

/// (action, reussie, texte) de la derniere action terminee, sans bloquer.
pub fn dernier() -> Option<(u8, bool, String)> {
    let r = RELEVE.try_lock()?;
    Some((r.action, r.reussie, r.texte.clone()))
}

fn fil() -> ! {
    let n = EN_COURS.load(Ordering::Acquire);
    let (reussie, texte) = execute(n);
    crate::serial_println!("BOUCHAUD_RADIO action={} reussie={}\n{}", ACTIONS[n as usize - 1], reussie, texte);
    *RELEVE.lock() = Releve { action: n, reussie, texte };
    TERMINEES.fetch_add(1, Ordering::AcqRel);
    EN_COURS.store(0, Ordering::Release);
    crate::kernel::task::exit_current(0)
}

fn execute(n: u8) -> (bool, String) {
    match n {
        1 => {
            let e = wifi::demarre();
            (e == wifi::Etape::Pret, wifi::resume())
        }
        2 => (true, wifi::resume()),
        3 => match wifi::scanne(&[]) {
            Ok(liste) => {
                let mut s = alloc::format!("{} reseau(x)\n", liste.len());
                for r in liste.iter().take(24) {
                    let _ = writeln!(s, "{} canal={} rssi={} {:?}", core::str::from_utf8(&r.ssid).unwrap_or("?"), r.canal, r.rssi, r.securite);
                }
                (!liste.is_empty(), s)
            }
            Err(e) => (false, alloc::format!("{}\n{}", e, wifi::resume())),
        },
        4 => {
            let Some((ssid, pmk)) = IDENTIFIANTS.lock().clone() else {
                return (false, String::from("aucun reseau provisionne"));
            };
            match wifi::connecte_pmk(&ssid, Some(pmk)) {
                Ok(m) => (true, m),
                Err(e) => (false, alloc::format!("{}\n{}", e, wifi::resume())),
            }
        }
        5 => essai_trafic(),
        6 => {
            let e = bluetooth::pilote::demarre();
            (e == bluetooth::pilote::Etape::Amorce, bluetooth::pilote::resume())
        }
        7 => match bluetooth::hci::scanne(&mut bluetooth::transport::Usb, 400) {
            Ok(vus) => {
                let mut s = alloc::format!("{} peripherique(s)\n", vus.len());
                for p in vus.iter().take(32) {
                    let a = p.adresse;
                    let _ = writeln!(s, "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} rssi={} {}", a[0], a[1], a[2], a[3], a[4], a[5], p.rssi,
                        p.nom.as_deref().and_then(|n| core::str::from_utf8(n).ok()).unwrap_or(""));
                }
                (true, s)
            }
            Err(e) => (false, alloc::format!("scan : {:?}\n{}", e, bluetooth::pilote::resume())),
        },
        8 => (true, bluetooth::pilote::resume()),
        9 => internet_par_wifi(),
        10 => {
            crate::net::bascule::vers_ethernet();
            (true, String::from("Internet par Ethernet"))
        }
        _ => (false, String::from("action inconnue")),
    }
}

/// Passe Internet sur le Wi-Fi puis exerce toute la chaine par la pile normale :
/// ARP, DNS, TCP, TLS verifie, HTTP. Les compteurs de la radio prouvent la voie.
fn internet_par_wifi() -> (bool, String) {
    use crate::net::preuve_internet as preuve;
    if let Err(e) = crate::net::bascule::vers_wifi(DUREE_BASCULE_MS) {
        return (false, String::from(e));
    }
    let (tx0, rx0) = crate::drivers::e1000::compteurs_wifi();
    if !preuve::lance() {
        return (false, String::from("preuve Internet deja en cours ou refusee"));
    }
    let fin = crate::kernel::timer::monotonic_ms() + 60_000;
    while preuve::releve().en_cours && crate::kernel::timer::monotonic_ms() < fin {
        crate::kernel::task::sleep_ticks(20);
    }
    let r = preuve::releve();
    let (tx, rx) = crate::drivers::e1000::compteurs_wifi();
    let texte = alloc::format!(
        "chaine_ok={} etape={} premier_echec={}\narp={} dns={} ({} ms) tcp80={} tcp443={} tls={} certificat_verifie={} http={} octets={}\ntrames par la radio pendant l'essai : emises={} recues={}\nbascule de {} min puis retour a Ethernet",
        r.chaine_ok, preuve::etape_nom(r.etape), preuve::echec_nom(r.premier_echec),
        r.arp_ok, r.dns_ok, r.dns_ms, r.tcp80_ok, r.tcp443_ok, r.tls_ok, r.tls_trusted && r.tls_hostname_ok,
        r.http_status, r.http_raw, tx - tx0, rx - rx0, DUREE_BASCULE_MS / 60_000);
    (r.chaine_ok && rx > rx0, texte)
}

/// DHCPDISCOVER emis et OFFER recue PAR LA RADIO, Ethernet restant en place.
fn essai_trafic() -> (bool, String) {
    use crate::net::wifi::essai;
    if !wifi::wifi_connecte() {
        return (false, String::from("wifi non connecte"));
    }
    let mac = wifi::wifi_mac();
    let xid = u32::from_le_bytes({
        let a = crate::net::security::tls::rng::random32();
        [a[0], a[1], a[2], a[3]]
    });
    let trame = essai::decouverte(mac, xid);
    let mut tampon = alloc::vec![0u8; 2048];
    let (mut emises, mut recues) = (0u32, 0u32);
    let debut = crate::kernel::timer::monotonic_ms();
    for _ in 0..4 {
        if wifi::wifi_envoie(&trame) {
            emises += 1;
        }
        let fin = crate::kernel::timer::monotonic_ms() + 2_000;
        while crate::kernel::timer::monotonic_ms() < fin {
            match wifi::wifi_recoit(&mut tampon) {
                Some(n) => {
                    recues += 1;
                    if let Some(o) = essai::offre(&tampon[..n], xid) {
                        let p = |a: [u8; 4]| alloc::format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]);
                        return (true, alloc::format!(
                            "OFFER par wifi en {} ms : adresse={} serveur={} routeur={} dns={} (trames emises={} recues={})",
                            crate::kernel::timer::monotonic_ms() - debut, p(o.adresse), p(o.serveur),
                            o.routeur.map(p).unwrap_or_default(), o.dns.map(p).unwrap_or_default(), emises, recues));
                    }
                }
                None => crate::kernel::task::sleep_ticks(2),
            }
        }
    }
    (false, alloc::format!("aucune OFFER (trames emises={} recues={})\n{}", emises, recues, wifi::resume()))
}
