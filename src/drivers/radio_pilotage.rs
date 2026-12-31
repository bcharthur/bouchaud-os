//! Pilotage des radios a distance (BOUCHAUD_RADIO_PILOTAGE_V1) : les actions que
//! BRDP peut demander, en LISTE FERMEE, et le releve de leur resultat.
//!
//! Une action dure parfois des dizaines de secondes (scan, firmware) : elle
//! s'execute dans un fil noyau, une a la fois, et le client relit `radio status`.
//! BRDP n'existe que dans une image portant un jeton (profil LAB).
//!
//! La cle Wi-Fi (PMK) provisionnee n'est jamais journalisee. Elle n'est gardee
//! sur la partition d'etat (fichier 0600) qu'apres une connexion REUSSIE : un
//! mauvais mot de passe n'est pas retenu.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

use crate::drivers::bluetooth;
use crate::drivers::iwx::pilote as wifi;
use crate::kernel::sync::SleepMutex;

pub const ACTIONS: [&str; 17] = [
    "wifi-demarre", "wifi-diag", "wifi-scan", "wifi-connecte",
    "wifi-trafic", "bt-demarre", "bt-scan", "bt-diag",
    "wifi-internet", "ethernet-internet", "wifi-coupe",
    "wifi-rejoint", "wifi-oublie",
    // 14 : le releve d'un appareil Bluetooth (`fil_appareil`), jamais lancee.
    "bt-appareil", "wifi-allume", "wifi-eteint", "bt-eteint",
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
/// Le reseau retenu et sa cle ; `None` : reseau ouvert.
static IDENTIFIANTS: SleepMutex<Option<(Vec<u8>, Option<[u8; 32]>)>> = SleepMutex::new(None);
/// Ce que les Reglages ont demande de rejoindre : le nom, le mot de passe.
static A_REJOINDRE: SleepMutex<Option<(Vec<u8>, Vec<u8>)>> = SleepMutex::new(None);

/// Retient le reseau a joindre (ecrase le precedent).
pub fn provisionne(ssid: &[u8], pmk: [u8; 32]) {
    *IDENTIFIANTS.lock() = Some((ssid.to_vec(), Some(pmk)));
    crate::serial_println!("BOUCHAUD_RADIO identifiants wifi recus (ssid de {} octets)", ssid.len());
}

pub fn provisionne_deja() -> bool {
    IDENTIFIANTS.try_lock().map_or(true, |i| i.is_some())
}

/// Lance l'action `n` (a partir de 1). `false` si une autre tourne ou si le fil est refuse.
pub fn lance(n: u8) -> bool {
    if n == 0 || n == 14 || n as usize > ACTIONS.len() {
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

/// Une demande des Reglages (`Genre::ReglageRadio`). `false` : mal formee, ou
/// une autre action tourne.
pub fn demande(charge: &[u8]) -> bool {
    match charge {
        // Rejoindre : longueur du nom, nom, mot de passe (vide : reseau ouvert).
        [1, l, reste @ ..] => {
            let l = *l as usize;
            if !(1..=32).contains(&l) || reste.len() < l || en_cours() != 0 {
                return false;
            }
            let (ssid, secret) = reste.split_at(l);
            if !(secret.is_empty() || (8..=63).contains(&secret.len())) {
                return false;
            }
            *A_REJOINDRE.lock() = Some((ssid.to_vec(), secret.to_vec()));
            lance(12)
        }
        [2] => lance(13),
        // Connecter un appareil : adresse, type d'adresse.
        [3, a @ .., type_adresse] if a.len() == 6 => connecte_appareil(a.try_into().unwrap_or([0; 6]), (*type_adresse).min(2)),
        [4] => { APPAREIL_VOULU.store(false, Ordering::Release); true }
        _ => false,
    }
}

/// Le nom du reseau rejoint, si la liaison est la.
pub fn reseau() -> Option<String> {
    if !wifi::wifi_connecte() {
        return None;
    }
    IDENTIFIANTS.try_lock()?.as_ref().map(|(s, _)| lisible(s))
}

/// Un nom venu des ondes, sans rien qui puisse passer pour une autre ligne.
fn lisible(octets: &[u8]) -> String {
    core::str::from_utf8(octets).unwrap_or("?").chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

// --- Un clavier ou une souris Bluetooth, dans son propre fil ------------------

static APPAREIL: SleepMutex<Option<([u8; 6], u8)>> = SleepMutex::new(None);
static APPAREIL_VOULU: AtomicBool = AtomicBool::new(false);
static APPAREIL_ACTIF: AtomicBool = AtomicBool::new(false);

fn connecte_appareil(adresse: [u8; 6], type_adresse: u8) -> bool {
    if en_cours() != 0 || APPAREIL_VOULU.swap(true, Ordering::AcqRel) {
        return false;
    }
    *APPAREIL.lock() = Some((adresse, type_adresse));
    let parti = crate::kernel::task::spawn_noyau(fil_appareil, "bluetooth-appareil");
    if !parti {
        APPAREIL.lock().take();
        APPAREIL_VOULU.store(false, Ordering::Release);
    }
    parti
}

fn fil_appareil() -> ! {
    crate::kernel::task::si_panique(appareil_tombe);
    let vise = *APPAREIL.lock();
    if let Some((adresse, type_adresse)) = vise {
        let debut = crate::kernel::timer::monotonic_ms();
        let garde = |actif| {
            if actif && !APPAREIL_ACTIF.swap(true, Ordering::AcqRel) {
                crate::serial_println!("BOUCHAUD_BT_APPAREIL actif=1 en_ms={}", crate::kernel::timer::monotonic_ms() - debut);
            }
            // Un appairage qui n'aboutit pas ne retient pas la radio.
            APPAREIL_VOULU.load(Ordering::Acquire)
                && (actif || crate::kernel::timer::monotonic_ms() - debut < 30_000)
        };
        // Type 2 : une enceinte ou un casque (Bluetooth classique).
        let issue = if type_adresse == 2 { bluetooth::son::joue(adresse, garde) } else { bluetooth::pilote::connecte_hid(adresse, type_adresse, garde) };
        crate::serial_println!("BOUCHAUD_BT_APPAREIL fin={:?}", issue);
        let actif = APPAREIL_ACTIF.swap(false, Ordering::AcqRel);
        *RELEVE.lock() = Releve { action: 14, reussie: actif, texte: match issue {
            Ok(_) if actif => String::from("Appareil d\u{e9}connect\u{e9}"),
            Ok(_) => String::from("L'appareil n'a pas r\u{e9}pondu"),
            Err(e) => e,
        } };
        TERMINEES.fetch_add(1, Ordering::AcqRel);
    }
    APPAREIL.lock().take();
    APPAREIL_VOULU.store(false, Ordering::Release);
    crate::kernel::task::exit_current(0)
}

/// L'appareil Bluetooth en cours, et si ses frappes arrivent.
pub fn appareil() -> Option<(String, bool)> {
    let (a, _) = (*APPAREIL.try_lock()?)?;
    Some((alloc::format!("{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", a[0], a[1], a[2], a[3], a[4], a[5]),
        APPAREIL_ACTIF.load(Ordering::Acquire)))
}

pub fn en_cours() -> u8 { EN_COURS.load(Ordering::Acquire) }
pub fn terminees() -> u32 { TERMINEES.load(Ordering::Acquire) }

/// (action, reussie, texte) de la derniere action terminee, sans bloquer.
pub fn dernier() -> Option<(u8, bool, String)> {
    let r = RELEVE.try_lock()?;
    Some((r.action, r.reussie, r.texte.clone()))
}

// --- Apres une panique (BOUCHAUD_NOYAU_RELEVE_V1) ------------------------------

/// Les pilotes a relancer : 1 le Wi-Fi, 2 le Bluetooth.
static A_RELEVER: AtomicU8 = AtomicU8::new(0);

pub fn wifi_releve(repart: bool) { if repart { A_RELEVER.fetch_or(1, Ordering::AcqRel); } }
pub fn bluetooth_releve(repart: bool) { if repart { A_RELEVER.fetch_or(2, Ordering::AcqRel); } }

/// Appele par le veilleur du reseau. La liaison perdue, `surveille_la_liaison`
/// la rejoint ensuite.
pub fn releves_dues() {
    if A_RELEVER.load(Ordering::Acquire) != 0 && !crate::kernel::task::spawn_noyau(fil_releve, "radio-releve") {
        crate::serial_println!("BOUCHAUD_RADIO releve refusee : nouvel essai");
    }
}

fn fil_releve() -> ! {
    crate::kernel::task::si_panique(|| crate::kernel::task::exit_current(1));
    let quoi = A_RELEVER.swap(0, Ordering::AcqRel);
    if quoi & 1 != 0 { crate::serial_println!("BOUCHAUD_RADIO releve wifi etape={:?}", wifi::demarre()); }
    if quoi & 2 != 0 { crate::serial_println!("BOUCHAUD_RADIO releve bluetooth etape={:?}", bluetooth::pilote::demarre()); }
    crate::kernel::task::exit_current(0)
}

/// Une action qui panique finit en echec, au lieu de rester « en cours ».
fn fil_tombe() -> ! {
    let n = EN_COURS.load(Ordering::Acquire);
    *RELEVE.lock() = Releve { action: n, reussie: false, texte: String::from("Le pilote est tomb\u{e9} ; il repart") };
    TERMINEES.fetch_add(1, Ordering::AcqRel);
    EN_COURS.store(0, Ordering::Release);
    crate::kernel::task::exit_current(1)
}

fn appareil_tombe() -> ! {
    APPAREIL.lock().take();
    APPAREIL_ACTIF.store(false, Ordering::Release);
    APPAREIL_VOULU.store(false, Ordering::Release);
    crate::kernel::task::exit_current(1)
}

fn fil() -> ! {
    crate::kernel::task::si_panique(fil_tombe);
    let n = EN_COURS.load(Ordering::Acquire);
    let (reussie, texte) = execute(n);
    crate::serial_println!("BOUCHAUD_RADIO action={} reussie={}\n{}", ACTIONS[n as usize - 1], reussie, texte);
    *RELEVE.lock() = Releve { action: n, reussie, texte };
    TERMINEES.fetch_add(1, Ordering::AcqRel);
    EN_COURS.store(0, Ordering::Release);
    crate::kernel::task::exit_current(0)
}

fn execute(n: u8) -> (bool, String) {
    // La radio Bluetooth n'a qu'un client a la fois.
    if matches!(n, 6 | 7) && APPAREIL_VOULU.load(Ordering::Acquire) {
        return (false, String::from("Un appareil est connect\u{e9}"));
    }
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
                    let _ = writeln!(s, "{} canal={} rssi={} {:?}", lisible(&r.ssid), r.canal, r.rssi, r.securite);
                }
                (!liste.is_empty(), s)
            }
            Err(e) => (false, alloc::format!("{}\n{}", e, wifi::resume())),
        },
        4 => {
            let Some((ssid, pmk)) = IDENTIFIANTS.lock().clone() else {
                return (false, String::from("aucun reseau provisionne"));
            };
            rejoint(&ssid, pmk)
        }
        5 => essai_trafic(),
        6 => {
            let e = bluetooth::pilote::demarre();
            (e == bluetooth::pilote::Etape::Amorce, bluetooth::pilote::resume())
        }
        7 => match bluetooth::hci::scanne(&mut bluetooth::transport::Usb, 400) {
            Ok(vus) => {
                let audio = bluetooth::son::cherche();
                let mut s = alloc::format!("{} peripherique(s)\n", vus.len() + audio.len());
                for p in audio {
                    let a = p.adresse;
                    let _ = writeln!(s, "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} rssi={} type=2 {}", a[0], a[1], a[2], a[3], a[4], a[5], p.rssi,
                        p.nom.as_deref().map(lisible).unwrap_or_default());
                }
                for p in vus.iter().take(32) {
                    let a = p.adresse;
                    let _ = writeln!(s, "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} rssi={} type={} {}", a[0], a[1], a[2], a[3], a[4], a[5], p.rssi,
                        p.type_adresse, p.nom.as_deref().map(lisible).unwrap_or_default());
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
        11 => {
            if wifi::simule_perte() {
                (true, String::from("liaison coupee ; la reprise automatique doit la retablir"))
            } else {
                (false, String::from("wifi non connecte"))
            }
        }
        12 => {
            let Some((ssid, mut secret)) = A_REJOINDRE.lock().take() else {
                return (false, String::from("aucun reseau choisi"));
            };
            let pmk = (!secret.is_empty()).then(|| crate::net::wifi::wpa::pmk(&secret, &ssid));
            secret.fill(0);
            // Retenu avant l'essai pour la reprise ; rendu s'il echoue.
            let avant = IDENTIFIANTS.lock().replace((ssid.clone(), pmk));
            let (reussie, texte) = rejoint(&ssid, pmk);
            if !reussie {
                *IDENTIFIANTS.lock() = avant;
            }
            (reussie, texte)
        }
        13 => {
            LIAISON_VOULUE.store(false, Ordering::Release);
            *IDENTIFIANTS.lock() = None;
            let oublie = oublie_la_memoire();
            // Le firmware ne sait pas rendre une liaison : une radio neuve.
            if wifi::wifi_connecte() {
                wifi::demarre();
            }
            (oublie, String::from("R\u{e9}seau oubli\u{e9}"))
        }
        // L'interrupteur du bureau : allumer rejoint le reseau retenu.
        15 => match IDENTIFIANTS.lock().clone() {
            Some((ssid, pmk)) => rejoint(&ssid, pmk),
            None => (wifi::demarre() == wifi::Etape::Pret, String::from("Wi-Fi allum\u{e9} : choisissez un r\u{e9}seau dans R\u{e9}glages")),
        },
        16 => {
            LIAISON_VOULUE.store(false, Ordering::Release);
            if crate::drivers::e1000::wifi_porte_le_trafic() { crate::net::bascule::vers_ethernet(); }
            wifi::eteint();
            (true, String::from("Wi-Fi \u{e9}teint"))
        }
        17 => {
            // Le fil de l'appareil rend la radio avant qu'on la coupe.
            APPAREIL_VOULU.store(false, Ordering::Release);
            for _ in 0..300 {
                if APPAREIL.lock().is_none() { break; }
                crate::kernel::task::sleep_ticks(10);
            }
            (bluetooth::pilote::eteint(), String::from("Bluetooth \u{e9}teint"))
        }
        _ => (false, String::from("action inconnue")),
    }
}

pub fn wifi_allume() -> bool { wifi::wifi_connecte() || wifi::pret() }
pub fn bluetooth_allume() -> bool { bluetooth::pilote::pret() }

/// Rejoint un reseau et, s'il repond, le retient pour les demarrages suivants.
fn rejoint(ssid: &[u8], pmk: Option<[u8; 32]>) -> (bool, String) {
    // La carte garde sa liaison d'avant, meme perdue : on repart d'une radio
    // neuve. Au premier emploi, c'est aussi ce qui l'allume.
    if LIAISON_VOULUE.load(Ordering::Acquire) || wifi::wifi_connecte() || !wifi::pret() {
        wifi::demarre();
    }
    match wifi::connecte_pmk(ssid, pmk) {
        Ok(m) => {
            LIAISON_VOULUE.store(true, Ordering::Release);
            (true, alloc::format!("{}\n{}", m, memorise(ssid, pmk.as_ref())))
        }
        Err(e) => (false, alloc::format!("{}\n{}", e, wifi::resume())),
    }
}

/// Une connexion a reussi : si elle tombe, on la retablit.
static LIAISON_VOULUE: AtomicBool = AtomicBool::new(false);
static PERDUE_DEPUIS_MS: AtomicU64 = AtomicU64::new(0);
static PROCHAINE_REPRISE_MS: AtomicU64 = AtomicU64::new(0);
static REPRISES: AtomicU8 = AtomicU8::new(0);
/// Au-dela, on renonce : un point d'acces disparu ne justifie pas de relancer
/// la radio sans fin.
const REPRISES_MAX: u8 = 5;

/// Appele chaque seconde par le veilleur de lien.
pub fn surveille_la_liaison() {
    if wifi::wifi_connecte() {
        PERDUE_DEPUIS_MS.store(0, Ordering::Relaxed);
        REPRISES.store(0, Ordering::Relaxed);
        return;
    }
    if !LIAISON_VOULUE.load(Ordering::Acquire) {
        return;
    }
    let maintenant = crate::kernel::timer::monotonic_ms();
    if PERDUE_DEPUIS_MS.compare_exchange(0, maintenant, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        PROCHAINE_REPRISE_MS.store(maintenant + 5_000, Ordering::Relaxed);
        return;
    }
    if maintenant < PROCHAINE_REPRISE_MS.load(Ordering::Relaxed) || REPRISES.load(Ordering::Relaxed) >= REPRISES_MAX {
        return;
    }
    if lance(4) {
        let n = REPRISES.fetch_add(1, Ordering::Relaxed) + 1;
        PROCHAINE_REPRISE_MS.store(maintenant + 45_000, Ordering::Relaxed);
        crate::serial_println!("BOUCHAUD_RADIO reprise wifi essai={}/{}", n, REPRISES_MAX);
    }
}

const DOSSIER: &str = ".bouchaud";

fn memorise(ssid: &[u8], pmk: Option<&[u8; 32]>) -> &'static str {
    range("wifi", &crate::net::wifi::memoire::encode(ssid, pmk))
}

/// Un secret de radio, lisible du seul systeme.
pub fn range(fichier: &str, texte: &str) -> &'static str {
    if !crate::platform::pc::installation::systeme_monte() {
        return "non memorise : partition d'etat absente";
    }
    // Sous le verrou du RAMFS : aucune E/S.
    let ecrit: Option<()> = (|| {
        let mut fs = crate::fs::ramfs::fs();
        let racine = fs.resolve("/persist", 0)?;
        let d = match fs.find_child(racine, DOSSIER) {
            Some(d) => d,
            None => fs.mkdir_at(racine, DOSSIER).ok()?,
        };
        let f = fs.touch_at(d, fichier).ok()?;
        fs.nodes[f].mode = 0o600;
        if !fs.write_node_bytes(f, texte.as_bytes()) {
            return None;
        }
        Some(())
    })();
    if ecrit.is_none() {
        return "non memorise : ecriture refusee";
    }
    match crate::fs::persistance::synchronise() {
        Ok(_) => "memorise pour le prochain demarrage",
        Err(_) => "non memorise : ecriture sur le disque en echec",
    }
}

fn oublie_la_memoire() -> bool {
    {
        let mut fs = crate::fs::ramfs::fs();
        let Some(f) = fs.resolve("/persist/.bouchaud/wifi", 0) else { return true };
        if !fs.write_node_bytes(f, b"") {
            return false;
        }
    }
    // Une cle encore sur le disque reviendrait au prochain demarrage.
    !crate::fs::durabilite::perte(&crate::fs::persistance::synchronise())
}

fn relit_la_memoire() -> Option<(Vec<u8>, Option<[u8; 32]>)> {
    let fs = crate::fs::ramfs::fs();
    let f = fs.resolve("/persist/.bouchaud/wifi", 0)?;
    crate::net::wifi::memoire::decode(&fs.nodes[f].content)
}

/// Au demarrage : rejoint le reseau memorise, des que la partition d'etat est
/// montee. N'attend jamais plus de 90 s.
pub fn reconnecte_au_demarrage() {
    let fin = crate::kernel::timer::monotonic_ms() + 90_000;
    while !crate::platform::pc::installation::systeme_monte() {
        if crate::kernel::timer::monotonic_ms() >= fin {
            crate::serial_println!("BOUCHAUD_RADIO pas de partition d'etat : aucun reseau a rejoindre");
            return;
        }
        crate::kernel::task::sleep_ticks(50);
    }
    let Some((ssid, pmk)) = relit_la_memoire() else { return };
    *IDENTIFIANTS.lock() = Some((ssid, pmk));
    lance(4);
}

/// Passe Internet sur le Wi-Fi puis exerce toute la chaine par la pile normale :
/// ARP, DNS, TCP, TLS verifie, HTTP. Les compteurs de la radio prouvent la voie.
fn internet_par_wifi() -> (bool, String) {
    use crate::net::preuve_internet as preuve;
    let (avant_tx, avant_rx) = crate::drivers::e1000::compteurs_wifi();
    if let Err(e) = crate::net::bascule::vers_wifi(DUREE_BASCULE_MS) {
        let (tx, rx) = crate::drivers::e1000::compteurs_wifi();
        let d = crate::net::dhcp::compteurs();
        return (false, alloc::format!(
            "{}\ntrames par la radio : emises={} recues={} ; dhcp depuis le demarrage : discover={} offres={}",
            e, tx - avant_tx, rx - avant_rx, d.discover_envoyes, d.offres_vues));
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
