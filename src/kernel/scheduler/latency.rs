//! Observatoire de la latence reveil -> sur un coeur.
//!
//! # Ce qu'une moyenne et un maximum ne disent pas
//!
//! `avg_ns` et `max_ns` bornaient deja les figements de plusieurs secondes.
//! Ils ne disent rien de ce que l'utilisateur RESSENT : une moyenne noie les
//! quelques pour cent de reveils lents qui font qu'une interface « accroche »,
//! et un maximum unique peut venir d'un seul evenement de boot.
//!
//! Ce qui se voit a l'ecran est le CENTILE. Un p99 a 30 ms, c'est un clic sur
//! cent qui repond en retard -- visible, et invisible dans la moyenne.
//!
//! # Pourquoi un histogramme, et pas des echantillons
//!
//! `record` s'execute a chaque installation de tache sur un coeur, sur le
//! chemin de commutation, interruptions potentiellement masquees. Il n'y a ni
//! allocation ni verrou possibles. Un histogramme a cases fixes -- `SOUS`
//! cases par puissance de deux de nanosecondes -- se met a jour avec un
//! `leading_zeros`, un decalage et un `fetch_add`, et se lit a froid.
//!
//! # Resolution : pourquoi pas une case par puissance de deux
//!
//! Avec une case par octave, la resolution etait un facteur DEUX : tout p99
//! reel entre 134,2 et 268,4 ms etait rapporte 268,4 ms. Un budget p99 de
//! 250 ms n'etait alors representable que par « au plus 134,2 » ou « au moins
//! 268,4 » -- jamais par une valeur voisine de 250 --, et chaque campagne dont
//! le p99 reel valait, disons, 170 ms sortait « REGRESSION STRUCTURELLE
//! p99=268.4 > 250 » : un defaut de l'INSTRUMENT, pas du noyau.
//!
//! Chaque octave est desormais coupee en `SOUS` = 8 cases : la surestimation
//! d'un centile est au plus de 12,5 %. Un centile lu ici reste une BORNE
//! SUPERIEURE de la vraie valeur, jamais une sous-estimation -- le bon sens de
//! l'erreur pour un budget --, mais une borne serree. Les budgets ne changent
//! pas.
//!
//! # Separees par classe
//!
//! Interactive et Normale ont des histogrammes distincts. Melangees, la classe
//! interactive -- minoritaire en nombre d'evenements -- disparaissait dans la
//! masse du travail de fond, et c'est precisement elle que le chantier 2
//! cherche a ameliorer.

use core::sync::atomic::{AtomicU64, Ordering};

/// Cases par puissance de deux (2^`SOUS_BITS`). Un centile surestime au plus
/// de `1 / SOUS`, soit 12,5 %.
pub const SOUS_BITS: u32 = 3;
pub const SOUS: usize = 1 << SOUS_BITS;

/// Nombre de cases. Les octaves 2^3 .. 2^47 ns -- soit environ 39 heures --
/// ont `SOUS` cases chacune ; les valeurs plus petites que `SOUS` ns ont une
/// case exacte. Rien ne deborde : la derniere case absorbe le reste.
pub const CLASSES: usize = SOUS * (47 - SOUS_BITS as usize + 1 + 1);

/// Les deux classes d'ordonnancement observees separement.
pub const INTERACTIVE: usize = 0;
pub const NORMALE: usize = 1;
const CLASSES_ORDONNANCEMENT: usize = 2;

static COUNT: AtomicU64 = AtomicU64::new(0);
static SUM_NS: AtomicU64 = AtomicU64::new(0);
static MAX_NS: AtomicU64 = AtomicU64::new(0);
static INTERACTIVE_COUNT: AtomicU64 = AtomicU64::new(0);
static INTERACTIVE_MAX_NS: AtomicU64 = AtomicU64::new(0);
static B_LT_100US: AtomicU64 = AtomicU64::new(0);
static B_LT_500US: AtomicU64 = AtomicU64::new(0);
static B_LT_2MS: AtomicU64 = AtomicU64::new(0);
static B_LT_8MS: AtomicU64 = AtomicU64::new(0);
static B_LT_16MS: AtomicU64 = AtomicU64::new(0);
static B_GE_16MS: AtomicU64 = AtomicU64::new(0);

/// L'histogramme par classe d'ordonnancement.
static HISTOGRAMME: [[AtomicU64; CLASSES]; CLASSES_ORDONNANCEMENT] =
    [const { [const { AtomicU64::new(0) }; CLASSES] }; CLASSES_ORDONNANCEMENT];
static MAX_PAR_CLASSE: [AtomicU64; CLASSES_ORDONNANCEMENT] =
    [const { AtomicU64::new(0) }; CLASSES_ORDONNANCEMENT];

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub count: u64,
    pub average_ns: u64,
    pub max_ns: u64,
    pub interactive_count: u64,
    pub interactive_max_ns: u64,
    pub buckets: [u64; 6],
}

/// Les centiles d'une classe d'ordonnancement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Centiles {
    pub count: u64,
    pub p50_ns: u64,
    pub p95_ns: u64,
    pub p99_ns: u64,
    pub max_ns: u64,
}

/// La case d'histogramme d'une duree : son octave et ses `SOUS_BITS` bits
/// suivants.
///
/// `0 ns` tombe dans la case 0, dont la borne superieure est 1 ns. Une
/// latence nulle est donc rapportee comme « au plus 1 ns », ce qui est vrai.
#[inline]
pub const fn classe(ns: u64) -> usize {
    if ns < SOUS as u64 {
        return ns as usize;
    }
    let octave = 63 - ns.leading_zeros(); // >= SOUS_BITS
    let sous = ((ns >> (octave - SOUS_BITS)) as usize) & (SOUS - 1);
    let indice = SOUS * (octave - SOUS_BITS + 1) as usize + sous;
    if indice >= CLASSES { CLASSES - 1 } else { indice }
}

/// La borne SUPERIEURE d'une case, en nanosecondes : toute duree rangee dans
/// la case lui est inferieure ou egale.
#[inline]
pub const fn borne_superieure(classe: usize) -> u64 {
    if classe == 0 {
        return 1;
    }
    if classe < SOUS {
        return classe as u64;
    }
    let groupe = classe / SOUS; // >= 1
    let sous = (classe % SOUS) as u64;
    let decalage = (groupe - 1) as u32;
    // Plafond de la case : la case contient [(SOUS + sous) << d, (SOUS + sous + 1) << d).
    ((SOUS as u64) + sous + 1) << decalage
}

// QUI A ATTENDU, ET PAS SEULEMENT COMBIEN.
//
// L'endurance du 30 septembre a publie `max_ns=27640277726` en classe normale
// sur SMP1 : une tache prete a attendu vingt-sept secondes un coeur. Ni le
// maximum ni l'histogramme ne disent laquelle, ni quand -- donc ni si c'est
// une famine, une tache prete jamais mise en file, ou une affinite vers un
// coeur absent. Le pire cas de chaque classe garde desormais son identite.
//
// Cout : rien sur le chemin ordinaire. Les champs ne sont ecrits que par
// l'appel qui FAIT MONTER le maximum de sa classe -- quelques fois par
// campagne. Deux records simultanes peuvent entrelacer leurs champs ; le
// champ `ns` lu avec eux dit alors lequel a gagne, et le relevé le signale
// par `coherent=0`.
struct PireAttribue {
    ns: AtomicU64,
    tid: AtomicU64,
    pid: AtomicU64,
    cpu: AtomicU64,
    elu_ns: AtomicU64,
    ecrit_pour_ns: AtomicU64,
}

impl PireAttribue {
    const fn vide() -> Self {
        Self {
            ns: AtomicU64::new(0),
            tid: AtomicU64::new(0),
            pid: AtomicU64::new(0),
            cpu: AtomicU64::new(0),
            elu_ns: AtomicU64::new(0),
            ecrit_pour_ns: AtomicU64::new(0),
        }
    }
}

static PIRE: [PireAttribue; CLASSES_ORDONNANCEMENT] =
    [const { PireAttribue::vide() }; CLASSES_ORDONNANCEMENT];

/// `record`, plus l'identite de la tache si elle bat le pire de sa classe.
pub fn record_attribue(ns: u64, interactive: bool, tid: u64, pid: u64, cpu: usize, elu_ns: u64) {
    record(ns, interactive);
    let pire = &PIRE[if interactive { INTERACTIVE } else { NORMALE }];
    if pire.ns.fetch_max(ns, Ordering::AcqRel) < ns {
        pire.tid.store(tid, Ordering::Relaxed);
        pire.pid.store(pid, Ordering::Relaxed);
        pire.cpu.store(cpu as u64, Ordering::Relaxed);
        pire.elu_ns.store(elu_ns, Ordering::Relaxed);
        pire.ecrit_pour_ns.store(ns, Ordering::Release);
    }
}

pub fn record(ns: u64, interactive: bool) {
    COUNT.fetch_add(1, Ordering::Relaxed);
    SUM_NS.fetch_add(ns, Ordering::Relaxed);
    MAX_NS.fetch_max(ns, Ordering::Relaxed);
    if interactive {
        INTERACTIVE_COUNT.fetch_add(1, Ordering::Relaxed);
        INTERACTIVE_MAX_NS.fetch_max(ns, Ordering::Relaxed);
    }
    let classe_ordo = if interactive { INTERACTIVE } else { NORMALE };
    HISTOGRAMME[classe_ordo][classe(ns)].fetch_add(1, Ordering::Relaxed);
    MAX_PAR_CLASSE[classe_ordo].fetch_max(ns, Ordering::Relaxed);
    match ns {
        0..=99_999 => { B_LT_100US.fetch_add(1, Ordering::Relaxed); }
        100_000..=499_999 => { B_LT_500US.fetch_add(1, Ordering::Relaxed); }
        500_000..=1_999_999 => { B_LT_2MS.fetch_add(1, Ordering::Relaxed); }
        2_000_000..=7_999_999 => { B_LT_8MS.fetch_add(1, Ordering::Relaxed); }
        8_000_000..=15_999_999 => { B_LT_16MS.fetch_add(1, Ordering::Relaxed); }
        _ => { B_GE_16MS.fetch_add(1, Ordering::Relaxed); }
    }
}

/// Efface tous les echantillons.
///
/// # Pourquoi cela existe
///
/// Les compteurs sont globaux et vivent depuis l'amorcage. Une sonde qui
/// mesurerait sans effacer melangerait sa charge au bruit du demarrage --
/// pendant lequel une poignee de taches se reveillent sur une machine vide,
/// avec des latences que rien ne represente. Comparer deux classes exige que
/// les echantillons des deux viennent de la MEME periode.
pub fn remise_a_zero() {
    COUNT.store(0, Ordering::Relaxed);
    SUM_NS.store(0, Ordering::Relaxed);
    MAX_NS.store(0, Ordering::Relaxed);
    INTERACTIVE_COUNT.store(0, Ordering::Relaxed);
    INTERACTIVE_MAX_NS.store(0, Ordering::Relaxed);
    for compteur in [&B_LT_100US, &B_LT_500US, &B_LT_2MS, &B_LT_8MS, &B_LT_16MS, &B_GE_16MS] {
        compteur.store(0, Ordering::Relaxed);
    }
    for classe_ordo in 0..CLASSES_ORDONNANCEMENT {
        MAX_PAR_CLASSE[classe_ordo].store(0, Ordering::Relaxed);
        PIRE[classe_ordo].ns.store(0, Ordering::Relaxed);
        PIRE[classe_ordo].ecrit_pour_ns.store(0, Ordering::Relaxed);
        for case in HISTOGRAMME[classe_ordo].iter() {
            case.store(0, Ordering::Relaxed);
        }
    }
}

/// Les centiles d'une classe d'ordonnancement, lus a froid.
///
/// L'histogramme peut bouger pendant la lecture : le total est donc calcule
/// sur les memes valeurs que le parcours, en copiant d'abord.
pub fn centiles(classe_ordo: usize) -> Centiles {
    if classe_ordo >= CLASSES_ORDONNANCEMENT {
        return Centiles::default();
    }
    let mut copie = [0u64; CLASSES];
    let mut total = 0u64;
    for (indice, case) in HISTOGRAMME[classe_ordo].iter().enumerate() {
        copie[indice] = case.load(Ordering::Relaxed);
        total = total.saturating_add(copie[indice]);
    }
    if total == 0 {
        return Centiles::default();
    }
    Centiles {
        count: total,
        p50_ns: centile_depuis(&copie, total, 50),
        p95_ns: centile_depuis(&copie, total, 95),
        p99_ns: centile_depuis(&copie, total, 99),
        max_ns: MAX_PAR_CLASSE[classe_ordo].load(Ordering::Relaxed),
    }
}

/// La borne superieure de la classe qui contient le `centile`-ieme echantillon.
pub(crate) fn centile_depuis(histogramme: &[u64; CLASSES], total: u64, centile: u64) -> u64 {
    // Rang au PLAFOND (methode du rang le plus proche). Avec un plancher, le
    // p95 de dix echantillons serait le neuvieme : le seul retardataire du lot
    // serait invisible, et un budget p95 resterait vert en le contenant. Le
    // plafond fait tomber le centile sur le dixieme, donc sur le retardataire.
    let rang = (total.saturating_mul(centile) + 99) / 100;
    let rang = rang.max(1);
    let mut cumul = 0u64;
    for (indice, compte) in histogramme.iter().enumerate() {
        cumul = cumul.saturating_add(*compte);
        if cumul >= rang {
            return borne_superieure(indice);
        }
    }
    borne_superieure(CLASSES - 1)
}

pub fn stats() -> Stats {
    let count = COUNT.load(Ordering::Relaxed);
    Stats {
        count,
        average_ns: if count == 0 { 0 } else { SUM_NS.load(Ordering::Relaxed) / count },
        max_ns: MAX_NS.load(Ordering::Relaxed),
        interactive_count: INTERACTIVE_COUNT.load(Ordering::Relaxed),
        interactive_max_ns: INTERACTIVE_MAX_NS.load(Ordering::Relaxed),
        buckets: [
            B_LT_100US.load(Ordering::Relaxed),
            B_LT_500US.load(Ordering::Relaxed),
            B_LT_2MS.load(Ordering::Relaxed),
            B_LT_8MS.load(Ordering::Relaxed),
            B_LT_16MS.load(Ordering::Relaxed),
            B_GE_16MS.load(Ordering::Relaxed),
        ],
    }
}

pub fn log_stats() {
    let s = stats();
    crate::serial_println!(
        "[SCHED-NG-LAT] count={} avg_ns={} max_ns={} interactive_count={} interactive_max_ns={} buckets_lt100us={},lt500us={},lt2ms={},lt8ms={},lt16ms={},ge16ms={}",
        s.count, s.average_ns, s.max_ns, s.interactive_count,
        s.interactive_max_ns, s.buckets[0], s.buckets[1], s.buckets[2],
        s.buckets[3], s.buckets[4], s.buckets[5]
    );
    for (classe_ordo, nom) in [(INTERACTIVE, "interactive"), (NORMALE, "normale")] {
        let c = centiles(classe_ordo);
        crate::serial_println!(
            "[SCHED-NG-CENTILES] classe={} count={} p50_ns={} p95_ns={} p99_ns={} max_ns={}",
            nom, c.count, c.p50_ns, c.p95_ns, c.p99_ns, c.max_ns
        );
        let pire = &PIRE[classe_ordo];
        let ns = pire.ns.load(Ordering::Acquire);
        if ns == 0 {
            continue;
        }
        let elu_ns = pire.elu_ns.load(Ordering::Relaxed);
        crate::serial_println!(
            "[SCHED-NG-PIRE] classe={} attente_ns={} tid={} pid={} cpu={} pret_depuis_ms={} elu_a_ms={} coherent={}",
            nom, ns,
            pire.tid.load(Ordering::Relaxed),
            pire.pid.load(Ordering::Relaxed),
            pire.cpu.load(Ordering::Relaxed),
            elu_ns.saturating_sub(ns) / 1_000_000,
            elu_ns / 1_000_000,
            (pire.ecrit_pour_ns.load(Ordering::Acquire) == ns) as u8,
        );
    }
}
