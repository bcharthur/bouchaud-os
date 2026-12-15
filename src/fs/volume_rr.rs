//! Volume RustRover optionnel du LAB. L'index de confiance est incorpore
//! au noyau, jamais telecharge. Aucune ecriture sur le support de boot.
//!
//! Les volumes font plusieurs Gio : ils ne resident pas en memoire. Leurs blocs
//! compresses restent sur STATE ; un bloc est relu, VERIFIE contre l'index signe
//! et decompresse a la demande dans l'une des [`CASES`] (la moins recemment
//! utilisee cede sa place). Sans STATE, les blocs compresses restent en RAM.
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};
use crate::{
    kernel::{sync::{SpinLock, WaitQueue}, task},
    net::{tcp::TcpConn, tls::sha256::sha256},
};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};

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
static INTERROMPU: AtomicBool = AtomicBool::new(false);
static REFUS: AtomicBool = AtomicBool::new(false);

fn octets(index: &[u8]) -> usize {
    u32::from_be_bytes(index[6..10].try_into().unwrap()) as usize
}

/// Blocs decompresses gardes en memoire.
const CASES: usize = 96;
/// Plage physique que `memory::physical` met de cote pour eux.
pub const RESERVE: usize = CASES * BLOC;

struct Case {
    /// Numero du bloc, `usize::MAX` si la case est vide.
    bloc: usize,
    pret: bool,
    /// Lecteurs en cours, plus le chargeur : la case ne peut pas ceder.
    tenue: u32,
    rang: u64,
}
static TABLE: SpinLock<[Case; CASES]> =
    SpinLock::new([const { Case { bloc: usize::MAX, pret: false, tenue: 0, rang: 0 } }; CASES]);
static ATTENTE: WaitQueue = WaitQueue::new();
static MEMOIRE: AtomicU64 = AtomicU64::new(0);
static RANG: AtomicU64 = AtomicU64::new(0);
static CHARGEMENTS: AtomicU64 = AtomicU64::new(0);
/// Blocs compresses que STATE n'a pas pu garder.
static EN_RAM: SpinLock<BTreeMap<usize, Arc<Vec<u8>>>> = SpinLock::new(BTreeMap::new());

/// (entree de l'index signe, longueur decompressee) du bloc global `n`.
fn entree(mut n: usize) -> Option<(&'static [u8], usize)> {
    for index in VOLUMES {
        let blocs = octets(index).div_ceil(BLOC);
        if n < blocs {
            return Some((&index[10 + 36 * n..46 + 36 * n], (octets(index) - n * BLOC).min(BLOC)));
        }
        n -= blocs;
    }
    None
}

/// La case qui tient le bloc `n`, chargee au besoin ; a rendre par [`rends`].
fn tiens(n: usize) -> Option<usize> {
    let (entree, longueur) = entree(n)?;
    let memoire = MEMOIRE.load(Acquire);
    if memoire == 0 {
        return None;
    }
    let case = loop {
        let ticket = ATTENTE.ticket();
        let mut table = TABLE.lock();
        if let Some(i) = table.iter().position(|c| c.bloc == n) {
            if table[i].pret {
                table[i].tenue += 1;
                table[i].rang = RANG.fetch_add(1, Relaxed);
                return Some(i);
            }
        } else if let Some(i) = (0..CASES).filter(|&i| table[i].tenue == 0).min_by_key(|&i| table[i].rang) {
            table[i] = Case { bloc: n, pret: false, tenue: 1, rang: RANG.fetch_add(1, Relaxed) };
            break i;
        }
        drop(table);
        ATTENTE.wait_noyau(ticket);
    };
    // SAFETY: plage reservee de RESERVE octets ; la case est tenue, non prete :
    // ce fil est le seul a y acceder.
    let dest = unsafe { core::slice::from_raw_parts_mut((memoire as *mut u8).add(case * BLOC), longueur) };
    let mut resultat = Err("absent");
    for essai in 1..=4 {
        resultat = obtiens(n, entree).and_then(|c| crate::net::inflate::gzip_decode_dans(&c, dest).map(|_| ()));
        let Err(e) = resultat else { break };
        crate::serial_println!("VOLUME_RR bloc={} essai={} erreur={}", n, essai, e);
        task::sleep_ticks(500);
    }
    let charges = CHARGEMENTS.fetch_add(1, Relaxed) + 1;
    if charges % 64 == 0 {
        crate::serial_println!("VOLUME_RR blocs_charges={} cases={}", charges, CASES);
    }
    {
        let mut table = TABLE.lock();
        if resultat.is_ok() {
            table[case].pret = true;
        } else {
            table[case] = Case { bloc: usize::MAX, pret: false, tenue: 0, rang: 0 };
        }
    }
    ATTENTE.wake_all();
    resultat.ok().map(|_| case)
}

fn rends(case: usize) {
    let libre = {
        let mut table = TABLE.lock();
        table[case].tenue -= 1;
        table[case].tenue == 0
    };
    if libre {
        ATTENTE.wake_all();
    }
}

/// Copie la plage `position..` des volumes. Rend les octets copies : moins que
/// demande si un bloc ne peut plus etre obtenu.
pub fn lit(position: usize, out: &mut [u8]) -> usize {
    let mut fait = 0;
    while fait < out.len() {
        let (bloc, debut) = ((position + fait) / BLOC, (position + fait) % BLOC);
        let Some(case) = tiens(bloc) else { break };
        let n = (BLOC - debut).min(out.len() - fait);
        // SAFETY: case prete et tenue, jamais ecrite tant qu'elle l'est ; la
        // plage reste dans la case.
        unsafe {
            core::ptr::copy_nonoverlapping(
                (MEMOIRE.load(Acquire) as *const u8).add(case * BLOC + debut), out[fait..].as_mut_ptr(), n);
        }
        rends(case);
        fait += n;
    }
    fait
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

fn recupere(entree: &[u8]) -> Result<Vec<u8>, &'static str> {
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
    Ok(comp.to_vec())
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

/// Le bloc compresse, conforme a l'index signe : RAM, STATE, sinon le miroir.
fn obtiens(n: usize, entree: &[u8]) -> Result<Arc<Vec<u8>>, &'static str> {
    if let Some(comp) = EN_RAM.lock().get(&n) {
        return Ok(comp.clone());
    }
    let octets = u32::from_be_bytes(entree[..4].try_into().unwrap()) as usize;
    if let Some(comp) = super::atelier::cache_lit(&entree[4..], octets) {
        if sha256(&comp) == entree[4..] {
            return Ok(Arc::new(comp));
        }
        crate::serial_println!("VOLUME_RR cache_altere");
    }
    let comp = Arc::new(recupere(entree)?);
    super::atelier::cache_ecrit(&entree[4..], &comp);
    if !super::atelier::cache_contient(&entree[4..]) {
        EN_RAM.lock().insert(n, comp.clone());
    }
    Ok(comp)
}

fn charge() -> Result<(), &'static str> {
    if MEMOIRE.load(Acquire) == 0 {
        let plage = crate::kernel::memory::prends_volume_rr().ok_or("memoire")?;
        MEMOIRE.store(plage as u64, Release);
    }
    rassemble()?;
    // Ne rien publier (meme de l'IDE) avant d'avoir relu tous les en-tetes des
    // deux archives. Le contenu d'un fichier est verifie a chaque chargement
    // de son bloc.
    let mut base = 0;
    let mut index = Vec::new();
    for (numero, volume) in VOLUMES.iter().enumerate() {
        let entrees = super::tar::index_volume(octets(volume), numero != 0,
            &|position, out| lit(base + position, out) == out.len()).ok_or("archive")?;
        index.push((base, entrees));
        base += octets(volume).div_ceil(BLOC) * BLOC;
    }
    for (base, entrees) in &index {
        if !super::tar::publie_volume(entrees, *base) {
            REFUS.store(true, Release);
            return Err("publication");
        }
    }
    crate::serial_println!("VOLUME_RR monte fichiers={}", index.iter().map(|(_, e)| e.len()).sum::<usize>());
    MONTE.store(true, Release);
    OUVRE.store(!DISCRET.swap(false, AcqRel), Release);
    Ok(())
}

/// Telecharge ce que STATE n'a pas. Une reprise repart du premier bloc absent.
fn rassemble() -> Result<(), &'static str> {
    for n in 0..blocs() {
        let (entree, _) = entree(n).ok_or("index")?;
        if !super::atelier::cache_contient(&entree[4..]) && !EN_RAM.lock().contains_key(&n) {
            for essai in 1..=4 {
                match obtiens(n, entree) {
                    Ok(_) => break,
                    Err(e) => {
                        crate::serial_println!("VOLUME_RR bloc={} essai={} erreur={}", n, essai, e);
                        if e == "sha256" {
                            REFUS.store(true, Release);
                        }
                        if essai == 4 || e == "sha256" {
                            return Err(e);
                        }
                        task::sleep_ticks(500);
                    }
                }
            }
            if n % 16 == 0 {
                crate::serial_println!("VOLUME_RR recus={}", n + 1);
            }
            task::sleep_ticks(1);
        }
        PROGRES.store(n + 1, Release);
    }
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
            // Une coupure reseau se reprend ; un contenu refuse, non.
            if !REFUS.load(Acquire) && matches!(e, "connexion" | "reponse" | "entete") {
                INTERROMPU.store(true, Release);
                OCCUPE.store(false, Release);
            } else {
                REFUS.store(true, Release);
            }
            1
        }
    };
    task::exit_current(code)
}
