//! Volume RustRover optionnel du LAB. L'index de confiance est incorpore
//! au noyau, jamais telecharge. Aucune ecriture sur le support de boot.
use crate::{
    kernel::task,
    net::{tcp::TcpConn, tls::sha256::sha256},
};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

static INDEX: &[u8] = include_bytes!(env!("BO_RR_EMBARQUE"));
// Les deux USTAR ont chacun leur dernier bloc, souvent incomplet.
// L'adresse et le port sont verifies identiques par build.rs.
static VOLUMES: &[&[u8]] = &[
    INDEX,
    #[cfg(volume_rr_rust)]
    include_bytes!(env!("BO_RR_RUST_EMBARQUE")),
];
const BLOC: usize = 8 << 20;
static OCCUPE: AtomicBool = AtomicBool::new(false);
static MONTE: AtomicBool = AtomicBool::new(false);
static OUVRE: AtomicBool = AtomicBool::new(false);
static DISCRET: AtomicBool = AtomicBool::new(false);
static PROGRES: AtomicUsize = AtomicUsize::new(0);
static REPRISE: crate::kernel::sync::SpinLock<Option<&'static mut [u8]>> =
    crate::kernel::sync::SpinLock::new(None);
static INTERROMPU: AtomicBool = AtomicBool::new(false);
static REFUS: AtomicBool = AtomicBool::new(false);

fn octets(index: &[u8]) -> usize {
    u32::from_be_bytes(index[6..10].try_into().unwrap()) as usize
}

pub fn taille() -> usize {
    VOLUMES.iter().map(|index| octets(index)).sum()
}

fn blocs() -> usize {
    VOLUMES.iter().map(|index| octets(index).div_ceil(BLOC)).sum()
}

pub fn ouverture() -> bool {
    OUVRE.swap(false, AcqRel)
}

/// Etats du lanceur Logiciels. La présence d'un pont ne prouve pas que
/// la JVM a fini son démarrage.
pub fn etat(fenetre: bool) -> [u32; 3] {
    let code = if crate::users::session().uid() != 0 || REFUS.load(Acquire) {
        5
    } else if fenetre {
        4
    } else if MONTE.load(Acquire) {
        3
    } else if OCCUPE.load(Acquire) {
        2
    } else if INTERROMPU.load(Acquire) {
        6
    } else {
        1
    };
    [
        code,
        PROGRES.load(Acquire) as u32,
        blocs() as u32,
    ]
}

pub fn commande() -> i32 {
    let code = demande();
    if code != 0 && REFUS.load(Acquire) {
        crate::println!("Volume refuse. Consulter le journal VOLUME_RR.");
    }
    if code == 0 && !MONTE.load(Acquire) {
        crate::println!(
            "RustRover {} / {} blocs",
            PROGRES.load(Acquire),
            blocs()
        );
    }
    code
}

pub fn demande() -> i32 {
    if crate::users::session().uid() != 0 {
        return 1;
    }
    if REFUS.load(Acquire) {
        return 1;
    }
    if MONTE.load(Acquire) {
        OUVRE.store(true, Release);
        return 0;
    }
    // Une demande pendant le chargement du demarrage ouvrira la fenetre.
    DISCRET.store(false, Release);
    if !OCCUPE.swap(true, AcqRel) && !task::spawn_noyau(travailleur, "volume-rr") {
        INTERROMPU.store(true, Release);
        OCCUPE.store(false, Release);
        return 1;
    }
    0
}

fn recupere(entree: &[u8], dest: &mut [u8]) -> Result<(), &'static str> {
    use core::fmt::Write;
    let ip: [u8; 4] = INDEX[..4].try_into().unwrap();
    let port = u16::from_be_bytes([INDEX[4], INDEX[5]]);
    let longueur = u32::from_be_bytes(entree[..4].try_into().unwrap()) as usize;
    if longueur == 0 || longueur > BLOC + 65536 {
        return Err("taille");
    }
    let mut nom = alloc::string::String::new();
    for b in &entree[4..] {
        let _ = write!(nom, "{b:02x}");
    }
    let requete = alloc::format!(
        "GET /rr/{}.gz HTTP/1.0\r\nHost: {}.{}.{}.{}:{}\r\nConnection: close\r\n\r\n",
        nom,
        ip[0],
        ip[1],
        ip[2],
        ip[3],
        port
    );
    let mut c = TcpConn::connect(ip, port).ok_or("connexion")?;
    // Une reponse HTTP ne doit pas determiner la taille d'allocation.
    // Limiter aussi le temps total et le nombre de segments par pompe.
    let fin = crate::kernel::timer::monotonic_ms() + 30000;
    if c.send(requete.as_bytes()) {
        while !c.peer_fin
            && !c.closed
            && c.rx.len() < longueur + 4096
            && crate::kernel::timer::monotonic_ms() < fin
        {
            let avant = c.rx.len();
            c.pump(128);
            if avant == c.rx.len() {
                crate::net::attente_cedante();
            }
        }
    }
    let debut =
        c.rx.windows(4)
            .take(4096)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| i + 4);
    let complet = debut.is_some_and(|p| p + longueur == c.rx.len());
    c.close();
    if !complet || !(c.rx.starts_with(b"HTTP/1.0 200 ") || c.rx.starts_with(b"HTTP/1.1 200 ")) {
        return Err("reponse");
    }
    let p = debut.ok_or("entete")?;
    let comp = &c.rx[p..p + longueur];
    if sha256(comp) != entree[4..] {
        return Err("sha256");
    }
    crate::net::inflate::gzip_decode_dans(comp, dest)?;
    super::atelier::cache_ecrit(&entree[4..], comp);
    Ok(())
}

/// Au demarrage : si STATE garde deja TOUS les blocs de l'index signe, monter
/// les volumes sans reseau, sans PC et sans ouvrir de fenetre.
pub fn charge_depuis_le_cache() {
    let complet = VOLUMES.iter().all(|index| {
        index[10..].chunks_exact(36).all(|e| super::atelier::cache_contient(&e[4..]))
    });
    crate::serial_println!("VOLUME_RR cache_complet={}", complet as u8);
    if complet && crate::users::session().uid() == 0 && !OCCUPE.swap(true, AcqRel) {
        DISCRET.store(true, Release);
        if !task::spawn_noyau(travailleur, "volume-rr") {
            OCCUPE.store(false, Release);
        }
    }
}

/// Le bloc garde sur STATE, sinon le miroir. L'empreinte signee tranche
/// dans les deux cas ; un bloc telecharge est garde pour le prochain demarrage.
fn obtient(entree: &[u8], dest: &mut [u8]) -> Result<(), &'static str> {
    let octets = u32::from_be_bytes(entree[..4].try_into().unwrap()) as usize;
    if let Some(comp) = super::atelier::cache_lit(&entree[4..], octets) {
        if sha256(&comp) == entree[4..] && crate::net::inflate::gzip_decode_dans(&comp, dest).is_ok() {
            return Ok(());
        }
        crate::serial_println!("VOLUME_RR cache_altere");
    }
    recupere(entree, dest)
}

fn charge() -> Result<(), &'static str> {
    let volume = REPRISE
        .lock()
        .take()
        .or_else(crate::kernel::memory::prends_volume_rr)
        .ok_or("memoire")?;
    if let Err(e) = telecharge(volume) {
        *REPRISE.lock() = Some(volume);
        return Err(e);
    }
    // Ne jamais publier un fichier (meme de l'IDE) avant validation de
    // toutes les empreintes des deux archives.
    let mut reste: &'static [u8] = volume;
    let mut fichiers = 0;
    for (numero, index) in VOLUMES.iter().enumerate() {
        let (archive, suite) = reste.split_at(octets(index));
        reste = suite;
        let bilan = super::tar::index_application(archive, numero != 0).ok_or("indexation")?;
        if bilan.truncated || bilan.skipped != 0 || bilan.files == 0 {
            return Err("archive");
        }
        fichiers += bilan.files;
    }
    crate::serial_println!("VOLUME_RR monte fichiers={}", fichiers);
    MONTE.store(true, Release);
    OUVRE.store(!DISCRET.swap(false, AcqRel), Release);
    Ok(())
}

fn travailleur() -> ! {
    // Les blocs gardes sur STATE d'abord : ne pas aller au reseau parce que
    // l'icone a ete cliquee avant la fin du montage.
    for _ in 0..600 {
        if !crate::platform::pc::installation::montage_en_cours() {
            break;
        }
        task::sleep_ticks((crate::kernel::timer::TICKS_PER_SECOND / 10).max(1));
    }
    let code = match charge() {
        Ok(()) => 0,
        Err(e) => {
            crate::serial_println!("VOLUME_RR refus={}", e);
            if REPRISE.lock().is_none() {
                REFUS.store(true, Release);
            } else {
                INTERROMPU.store(true, Release);
                OCCUPE.store(false, Release);
            }
            1
        }
    };
    task::exit_current(code)
}

fn telecharge(mut reste: &mut [u8]) -> Result<(), &'static str> {
    let reprise = PROGRES.load(Acquire);
    let mut base = 0;
    for index in VOLUMES {
        let (archive, suite) = reste.split_at_mut(octets(index));
        reste = suite;
        let blocs = archive.chunks_mut(BLOC).zip(index[10..].chunks_exact(36));
        for (i, (dest, entree)) in blocs.enumerate().skip(reprise.saturating_sub(base)) {
            let numero = base + i;
            for essai in 1..=4 {
                match obtient(entree, dest) {
                    Ok(()) => break,
                    Err(e) => {
                        crate::serial_println!("VOLUME_RR bloc={} essai={} erreur={}", numero, essai, e);
                        if essai == 4 || e == "sha256" {
                            return Err(e);
                        }
                        task::sleep_ticks(500);
                    }
                }
            }
            PROGRES.store(numero + 1, Release);
            if numero % 16 == 0 {
                crate::serial_println!("VOLUME_RR recus={}", numero + 1);
            }
            task::sleep_ticks(1);
        }
        base += octets(index).div_ceil(BLOC);
    }
    Ok(())
}
