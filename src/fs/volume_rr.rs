//! Volumes RustRover et Rust, optionnels, du LAB. Leur index de confiance est
//! incorpore au noyau, jamais telecharge. Aucune ecriture sur le support de boot.
//! Le volume « outils » (Claude Code) se met a jour seul : son index, signe, peut
//! venir du miroir (`outils_index.rs`, fin de ce fichier).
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
static LECTURE_NS: AtomicU64 = AtomicU64::new(0);
static DECOMPRESSION_NS: AtomicU64 = AtomicU64::new(0);
static CHARGEMENTS: AtomicU64 = AtomicU64::new(0);
/// Blocs compresses que STATE n'a pas pu garder.
static EN_RAM: SpinLock<BTreeMap<usize, Arc<Vec<u8>>>> = SpinLock::new(BTreeMap::new());

/// (entree de l'index signe, longueur decompressee) du bloc global `n`.
fn entree(mut n: usize) -> Option<(&'static [u8], usize)> {
    #[cfg(volume_outils)]
    if n >= blocs() {
        return outils::entree(n);
    }
    for index in VOLUMES {
        let blocs = octets(index).div_ceil(BLOC);
        if n < blocs {
            return Some((&index[10 + 36 * n..46 + 36 * n], (octets(index) - n * BLOC).min(BLOC)));
        }
        n -= blocs;
    }
    None
}

/// Un volume de ce demarrage se sert-il de ce bloc ?
fn sert(empreinte: &[u8; 32]) -> bool {
    #[cfg(volume_outils)]
    if outils::sert(empreinte) {
        return true;
    }
    VOLUMES.iter().any(|index| index[10..].chunks_exact(36).any(|e| e[4..] == empreinte[..]))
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
        let horloge = crate::kernel::timer::monotonic_ns;
        let debut = horloge();
        let compresse = obtiens(n, entree);
        let lu = horloge();
        resultat = compresse.and_then(|c| crate::net::inflate::gzip_decode_dans(&c, dest).map(|_| ()));
        DECOMPRESSION_NS.fetch_add(horloge().saturating_sub(lu), Relaxed);
        LECTURE_NS.fetch_add(lu.saturating_sub(debut), Relaxed);
        let Err(e) = resultat else { break };
        crate::serial_println!("VOLUME_RR bloc={} essai={} erreur={}", n, essai, e);
        task::sleep_ticks(500);
    }
    let charges = CHARGEMENTS.fetch_add(1, Relaxed) + 1;
    if charges % 64 == 0 {
        crate::serial_println!("VOLUME_RR blocs_charges={} cases={} lecture_verifiee_ms_cumul={} decompression_ms_cumul={}",
            charges, CASES, LECTURE_NS.load(Relaxed) / 1_000_000, DECOMPRESSION_NS.load(Relaxed) / 1_000_000);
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
    if !OCCUPE.swap(true, AcqRel) && !task::spawn_noyau_volume(travailleur, "volume-rr") {
        INTERROMPU.store(true, Release);
        OCCUPE.store(false, Release);
        return 1;
    }
    0
}

fn recupere(entree: &[u8]) -> Result<Vec<u8>, &'static str> {
    use core::fmt::Write;
    let longueur = u32::from_be_bytes(entree[..4].try_into().unwrap()) as usize;
    if longueur == 0 || longueur > BLOC + 65536 {
        return Err("taille");
    }
    let mut nom = alloc::string::String::new();
    for b in &entree[4..] {
        let _ = write!(nom, "{b:02x}");
    }
    nom.push_str(".gz");
    let comp = telecharge(&nom, longueur)?;
    if comp.len() != longueur {
        return Err("reponse");
    }
    if sha256(&comp) != entree[4..] {
        return Err("sha256");
    }
    Ok(comp)
}

/// `GET /rr/<nom>` sur le miroir : `plafond` octets au plus, NON verifies.
fn telecharge(nom: &str, plafond: usize) -> Result<Vec<u8>, &'static str> {
    let ip: [u8; 4] = INDEX[..4].try_into().unwrap();
    let port = u16::from_be_bytes([INDEX[4], INDEX[5]]);
    let requete = alloc::format!(
        "GET /rr/{} HTTP/1.0\r\nHost: {}.{}.{}.{}:{}\r\nConnection: close\r\n\r\n",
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
    // Lu au fil de l'eau : la connexion ne garde qu'une fenetre.
    let mut r: Vec<u8> = Vec::new();
    if c.send(requete.as_bytes()) {
        while r.len() < plafond + 4096 && crate::kernel::timer::monotonic_ms() < fin {
            c.pump(128);
            let n = c.rx().len();
            if n != 0 {
                r.extend_from_slice(&c.take(n));
            } else if c.peer_fin || c.closed {
                break;
            } else {
                crate::net::attente_cedante();
            }
        }
    }
    c.close();
    let debut = r.windows(4).take(4096).position(|w| w == b"\r\n\r\n").map(|i| i + 4);
    if !(r.starts_with(b"HTTP/1.0 200 ") || r.starts_with(b"HTTP/1.1 200 ")) {
        return Err("reponse");
    }
    let p = debut.ok_or("entete")?;
    if r.len() - p > plafond {
        return Err("reponse");
    }
    Ok(r[p..].to_vec())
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
        if !task::spawn_noyau_volume(travailleur, "volume-rr") {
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
    super::atelier::cache_ecrit(&entree[4..], &comp, &sert);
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
        let genre = if numero == 0 { super::tar::GenreVolume::Ide } else { super::tar::GenreVolume::Rust };
        let entrees = super::tar::index_volume(octets(volume), genre,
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
    // Apres, et a part : l'absence de Claude ne retient jamais l'IDE.
    #[cfg(volume_outils)]
    if !task::spawn_noyau_volume(outils::travailleur, "volume-outils") {
        crate::serial_println!("VOLUME_OUTILS refus=fil");
    }
    Ok(())
}

/// Telecharge ce que STATE n'a pas. Une reprise repart du premier bloc absent.
fn rassemble() -> Result<(), &'static str> {
    for n in 0..blocs() {
        rassemble_bloc(n).inspect_err(|e| if *e == "sha256" { REFUS.store(true, Release) })?;
        PROGRES.store(n + 1, Release);
    }
    Ok(())
}

fn rassemble_bloc(n: usize) -> Result<(), &'static str> {
    let (entree, _) = entree(n).ok_or("index")?;
    if super::atelier::cache_contient(&entree[4..]) || EN_RAM.lock().contains_key(&n) {
        return Ok(());
    }
    for essai in 1..=4 {
        match obtiens(n, entree) {
            Ok(_) => break,
            Err(e) => {
                crate::serial_println!("VOLUME_RR bloc={} essai={} erreur={}", n, essai, e);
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

/// BOUCHAUD_VOLUME_OUTILS_V1 -- monte la version la plus recente dont tous les
/// blocs sont la, puis prepare la suivante, active au prochain demarrage : un
/// Claude en cours ne change jamais de binaire sous ses pieds.
#[cfg(volume_outils)]
mod outils {
    use super::*;
    use crate::fs::{atelier, outils_index::{self as format, Index}, tar};

    /// Index de repli, couvert par la signature du noyau.
    static EMBARQUE: &[u8] = include_bytes!(env!("BO_OUTILS_EMBARQUE"));
    const NOM: &str = "outils.index";
    /// Deux places sur STATE : la version en service reste lisible pendant
    /// l'ecriture de la suivante.
    const PLACES: [[u8; 32]; 2] = [*b"BOUCHAUD index volume outils (A)", *b"BOUCHAUD index volume outils (B)"];
    const PERIODE_MS: u64 = 3_600_000;
    const REPRISE_MS: u64 = 30_000;

    struct Volume {
        /// Numero global de son premier bloc, jamais reutilise : une case ne
        /// peut pas servir le bloc d'un candidat abandonne.
        premier: usize,
        index: Index<'static>,
    }
    static VOLUME: SpinLock<Option<Volume>> = SpinLock::new(None);
    /// Version en preparation : ses blocs ne doivent pas s'entre-chasser.
    static ATTENDU: SpinLock<Option<Index<'static>>> = SpinLock::new(None);

    fn nombre(index: &Index) -> usize {
        index.entrees.len() / format::ENTREE
    }

    pub(super) fn entree(n: usize) -> Option<(&'static [u8], usize)> {
        let garde = VOLUME.lock();
        let v = garde.as_ref()?;
        let i = n.checked_sub(v.premier).filter(|&i| i < nombre(&v.index))?;
        Some((&v.index.entrees[36 * i..36 * (i + 1)], (v.index.octets - i * BLOC).min(BLOC)))
    }

    pub(super) fn sert(empreinte: &[u8; 32]) -> bool {
        let dans = |i: &Index| i.entrees.chunks_exact(36).any(|e| e[4..] == empreinte[..]);
        PLACES.contains(empreinte)
            || VOLUME.lock().as_ref().is_some_and(|v| dans(&v.index))
            || ATTENDU.lock().as_ref().is_some_and(dans)
    }

    fn embarque() -> Option<Index<'static>> {
        format::lis(EMBARQUE, BLOC, false)
    }

    /// Verifie un index venu du disque ou du reseau, et le garde pour la vie
    /// du systeme (un ou deux par demarrage, quelques Kio).
    fn admis(brut: Vec<u8>, complete: bool, plancher: u64) -> Result<Index<'static>, &'static str> {
        format::admis(&brut, BLOC, complete, plancher, |m, s| {
            crate::kernel::update::cles_de_confiance().iter()
                .any(|c| bouchaud_update_core::ed25519::verifie(&c.publique, m, s))
        })?;
        format::lis(Vec::leak(brut), BLOC, complete).ok_or("forme")
    }

    /// Les index gardes sur STATE, avec leur place.
    fn gardes(plancher: u64) -> Vec<(usize, Index<'static>)> {
        PLACES.iter().enumerate().filter_map(|(i, place)| {
            let brut = atelier::cache_lit(place, format::PLACE)?;
            admis(brut, true, plancher)
                .inspect_err(|e| crate::serial_println!("VOLUME_OUTILS index_garde place={} refus={}", i, e))
                .ok().map(|index| (i, index))
        }).collect()
    }

    fn en_cache(index: &Index) -> bool {
        index.entrees.chunks_exact(36).all(|e| atelier::cache_contient(&e[4..]))
    }

    fn monte(index: Index<'static>) -> Result<(), &'static str> {
        let premier = {
            let mut v = VOLUME.lock();
            let premier = v.as_ref().map_or(blocs(), |v| v.premier + nombre(&v.index));
            *v = Some(Volume { premier, index });
            premier
        };
        for n in premier..premier + nombre(&index) {
            rassemble_bloc(n)?;
        }
        let base = premier * BLOC;
        let entrees = tar::index_volume(index.octets, tar::GenreVolume::Outils,
            &|position, out| lit(base + position, out) == out.len()).ok_or("archive")?;
        if !tar::publie_volume(&entrees, base) {
            return Err("publication");
        }
        crate::serial_println!("VOLUME_OUTILS monte sequence={} fichiers={} octets={}",
            index.sequence, entrees.len(), index.octets);
        Ok(())
    }

    /// Une version plus recente est-elle publiee ? Rend sa sequence une fois
    /// l'index ET tous ses blocs sur STATE.
    fn prepare(connue: u64) -> Result<Option<u64>, &'static str> {
        let brut = telecharge(NOM, format::PLACE)?;
        // Le miroir sert d'ordinaire la version connue : rien a verifier.
        if format::lis(&brut, BLOC, false).is_some_and(|i| i.sequence <= connue) {
            return Ok(None);
        }
        let index = admis(brut, false, connue + 1)?;
        *ATTENDU.lock() = Some(index);
        crate::serial_println!("VOLUME_OUTILS nouvelle sequence={} blocs={}", index.sequence, nombre(&index));
        for e in index.entrees.chunks_exact(36) {
            if !atelier::cache_contient(&e[4..]) {
                let comp = recupere(e)?;
                atelier::cache_ecrit(&e[4..], &comp, &super::sert);
                task::sleep_ticks(1);
            }
        }
        if !en_cache(&index) {
            return Err("cache");
        }
        // La place la moins recente : l'autre decrit la version en service.
        let gardes = gardes(0);
        let place = (0..PLACES.len())
            .min_by_key(|p| gardes.iter().find(|(i, _)| i == p).map_or(0, |(_, g)| g.sequence)).unwrap_or(0);
        let mut page = index.brut.to_vec();
        page.resize(format::PLACE, 0);
        atelier::cache_ecrit(&PLACES[place], &page, &super::sert);
        if atelier::cache_lit(&PLACES[place], format::PLACE).as_deref() != Some(&page[..]) {
            return Err("cache");
        }
        Ok(Some(index.sequence))
    }

    fn dors(ms: u64) {
        task::sleep_ticks((crate::kernel::timer::TICKS_PER_SECOND * ms / 1000).max(1));
    }

    pub(super) fn travailleur() -> ! {
        let Some(embarque) = embarque() else {
            crate::serial_println!("VOLUME_OUTILS refus=index_embarque");
            task::exit_current(1)
        };
        let mut candidats: Vec<Index<'static>> = gardes(embarque.sequence).into_iter().map(|(_, i)| i).collect();
        candidats.push(embarque);
        // D'abord ce qui est entier sur le disque, puis le plus recent.
        candidats.sort_by_key(|i| core::cmp::Reverse((en_cache(i), i.sequence)));
        let mut connue = candidats.iter().map(|i| i.sequence).max().unwrap_or(0);
        'monte: loop {
            let mut reseau = false;
            for &index in &candidats {
                match monte(index) {
                    Ok(()) => break 'monte,
                    Err(e) => {
                        crate::serial_println!("VOLUME_OUTILS sequence={} refus={}", index.sequence, e);
                        reseau |= matches!(e, "connexion" | "reponse" | "entete");
                    }
                }
            }
            // Un contenu refuse le restera ; un miroir eteint, non.
            if !reseau {
                break;
            }
            dors(REPRISE_MS);
        }
        loop {
            match prepare(connue) {
                Ok(Some(sequence)) => {
                    connue = sequence;
                    crate::serial_println!("VOLUME_OUTILS prete sequence={} active=prochain_demarrage", sequence);
                }
                Ok(None) => {}
                // PC eteint : le cas ordinaire, sans bruit.
                Err("connexion") => {}
                Err(e) => crate::serial_println!("VOLUME_OUTILS mise_a_jour=reportee raison={}", e),
            }
            *ATTENDU.lock() = None;
            dors(PERIODE_MS);
        }
    }
}
