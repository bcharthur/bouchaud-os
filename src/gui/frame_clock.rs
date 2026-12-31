//! Telemetrie de fluidite graphique de Bouchaud OS.
//!
//! `FPS` signifie ici : trames UTILES composees par seconde. Une trame dont le
//! seul changement est l'horloge de la barre systeme n'est pas comptee. C'est
//! donc une mesure de l'activite visuelle effectivement produite par le
//! compositeur, pas la frequence physique de l'ecran et pas, a elle seule, un
//! score de performance du navigateur.
//!
//! V16 conserve volontairement le pseudo-`Hz` de V14.1 : sans vblank/VSYNC/EDID
//! fiable, ce nombre ressemblait trop a une frequence d'ecran alors qu'il ne
//! mesurait que la cadence logique du compositeur.
//!
//! Le chemin chaud reste sans verrou et sans allocation. V15 ajoute seulement
//! une lecture du tick sur les trames utiles afin de mesurer le plus grand trou
//! entre deux trames -- metrique plus parlante qu'une moyenne FPS lorsqu'une UI
//! se fige pendant plusieurs secondes.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

const SAMPLE_MIN_TICKS: u64 = 500;
const MAX_RATE_X10: u64 = 9_999;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static FRAMES_USEFUL: AtomicU64 = AtomicU64::new(0);
static LAST_USEFUL_TICK: AtomicU64 = AtomicU64::new(0);
static MAX_USEFUL_GAP_MS: AtomicU64 = AtomicU64::new(0);

static SAMPLE_TICK: AtomicU64 = AtomicU64::new(0);
static SAMPLE_USEFUL: AtomicU64 = AtomicU64::new(0);
static CACHE_FPS_X10: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    pub active: bool,
    pub fps_x10: u16,
    pub frames_useful: u64,
    pub useful_gap_max_ms: u64,
    pub since_useful_ms: u64,
}

impl Snapshot {
    #[inline]
    pub fn fps_arrondi(self) -> u16 {
        (self.fps_x10.saturating_add(5) / 10).min(999)
    }
}

#[inline]
fn publie_max(maximum: &AtomicU64, valeur: u64) {
    let mut courant = maximum.load(Ordering::Relaxed);
    while valeur > courant {
        match maximum.compare_exchange_weak(
            courant,
            valeur,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(observe) => courant = observe,
        }
    }
}

#[inline]
pub fn note_frame(horloge_seule: bool) {
    if horloge_seule {
        return;
    }

    let maintenant = crate::kernel::timer::ticks().max(1);
    let precedent = LAST_USEFUL_TICK.swap(maintenant, Ordering::Relaxed);
    if precedent != 0 {
        publie_max(&MAX_USEFUL_GAP_MS, maintenant.wrapping_sub(precedent));
    }
    FRAMES_USEFUL.fetch_add(1, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Release);
}

#[inline]
fn rate_x10(delta: u64, elapsed_ticks: u64) -> u16 {
    if elapsed_ticks == 0 {
        return 0;
    }
    delta
        .saturating_mul(10_000)
        .saturating_add(elapsed_ticks / 2)
        .saturating_div(elapsed_ticks)
        .min(MAX_RATE_X10) as u16
}

/// Instantane sans verrou. Le taux est recalcule au plus tous les 500 ms.
pub fn snapshot() -> Snapshot {
    #[cfg(not(bureau_ring3))]
    if let Some(v) = crate::gui::vu_du_bureau::lis(|v| Snapshot {
        active: v.actif, fps_x10: v.ips_x10, frames_useful: v.utiles, useful_gap_max_ms: v.ecart_max_ms, since_useful_ms: v.depuis_ms }) { return v; }
    let active = ACTIVE.load(Ordering::Acquire);
    let useful = FRAMES_USEFUL.load(Ordering::Relaxed);
    let now = if active { crate::kernel::timer::ticks() } else { 0 };

    if active {
        let last = SAMPLE_TICK.load(Ordering::Acquire);
        if last == 0 {
            if SAMPLE_TICK
                .compare_exchange(0, now.max(1), Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                SAMPLE_USEFUL.store(useful, Ordering::Relaxed);
            }
        } else {
            let elapsed = now.wrapping_sub(last);
            if elapsed >= SAMPLE_MIN_TICKS
                && SAMPLE_TICK
                    .compare_exchange(last, now.max(1), Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                let previous_useful = SAMPLE_USEFUL.swap(useful, Ordering::Relaxed);
                let fps_x10 = rate_x10(useful.saturating_sub(previous_useful), elapsed);
                CACHE_FPS_X10.store(fps_x10 as u32, Ordering::Release);
            }
        }
    }

    let last_useful = LAST_USEFUL_TICK.load(Ordering::Relaxed);
    Snapshot {
        active,
        fps_x10: CACHE_FPS_X10.load(Ordering::Acquire) as u16,
        frames_useful: useful,
        useful_gap_max_ms: MAX_USEFUL_GAP_MS.load(Ordering::Relaxed),
        since_useful_ms: if active && last_useful != 0 {
            now.wrapping_sub(last_useful)
        } else {
            0
        },
    }
}

// BOUCHAUD_ATELIER_CADENCE_PHASE_V1 : le bilan de `gui::cadence`, publie par
// le seul fil compositeur, lu par le releve. Trames PRODUITES, EN RETARD
// (plus d'une demi-periode apres leur creneau alors qu'elles l'attendaient)
// et creneaux MANQUES. Ce n'est pas la frequence de l'ecran.
static CADENCE_PERIODE_NS: AtomicU64 = AtomicU64::new(0);
static CADENCE_TRAMES: AtomicU64 = AtomicU64::new(0);
static CADENCE_EN_RETARD: AtomicU64 = AtomicU64::new(0);
static CADENCE_MANQUES: AtomicU64 = AtomicU64::new(0);
static CADENCE_RETARD_MAX_NS: AtomicU64 = AtomicU64::new(0);

#[inline]
pub fn note_cadence(periode_ns: u64, bilan: crate::gui::cadence::Bilan) {
    CADENCE_PERIODE_NS.store(periode_ns, Ordering::Relaxed);
    CADENCE_TRAMES.store(bilan.trames, Ordering::Relaxed);
    CADENCE_EN_RETARD.store(bilan.en_retard, Ordering::Relaxed);
    CADENCE_MANQUES.store(bilan.creneaux_manques, Ordering::Relaxed);
    CADENCE_RETARD_MAX_NS.store(bilan.retard_max_ns, Ordering::Relaxed);
}

struct EcranHz(Option<u64>);

impl core::fmt::Display for EcranHz {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(mhz) => write!(f, "{}.{:03}", mhz / 1000, mhz % 1000),
            None => f.write_str("inconnu"),
        }
    }
}

fn publie_cadence() {
    let periode = CADENCE_PERIODE_NS.load(Ordering::Relaxed);
    let mhz = if periode == 0 { 0 } else { 1_000_000_000_000 / periode };
    crate::serial_println!(
        "[FRAME-CADENCE] cible_hz={}.{:03} ecran_hz={} trames_produites={} en_retard={} creneaux_manques={} retard_max_us={} source=compositor-grille",
        mhz / 1000, mhz % 1000,
        // BOUCHAUD_DCN_CADENCE_V1 : mesuree sur l'OTG AMD, sinon inconnue.
        EcranHz(crate::drivers::dcn_cadence::frequence_mhz_mesuree()),
        CADENCE_TRAMES.load(Ordering::Relaxed),
        CADENCE_EN_RETARD.load(Ordering::Relaxed),
        CADENCE_MANQUES.load(Ordering::Relaxed),
        CADENCE_RETARD_MAX_NS.load(Ordering::Relaxed) / 1000,
    );
}

/// Ligne periodique de fluidite. A rapprocher de `[PERF-BROWSER]` :
/// - FRAME-PERF = ce que le compositeur Bouchaud sort ;
/// - PERF-BROWSER = ce que Ladybird produit et la latence entree -> trame.
pub fn publie() {
    publie_cadence();
    let s = snapshot();
    if !s.active {
        crate::serial_println!(
            "[FRAME-PERF] active=0 fps=-- frames_useful=0 useful_gap_max_ms=0 since_useful_ms=0 sample_ms={} source=compositor-useful",
            SAMPLE_MIN_TICKS,
        );
        return;
    }

    crate::serial_println!(
        "[FRAME-PERF] active=1 fps={}.{} frames_useful={} useful_gap_max_ms={} since_useful_ms={} sample_ms={} source=compositor-useful",
        s.fps_x10 / 10,
        s.fps_x10 % 10,
        s.frames_useful,
        s.useful_gap_max_ms,
        s.since_useful_ms,
        SAMPLE_MIN_TICKS,
    );
}

// Un intervalle sans présentation n'est pas forcément un retard (bureau inactif).
// Compter les fins de composition dans chaque balayage, indépendamment des FPS.
static IMAGE:AtomicU32=AtomicU32::new(u32::MAX);
static MEME:AtomicU64=AtomicU64::new(0);
static SAUTS:AtomicU64=AtomicU64::new(0);
static MIGRATIONS:AtomicU64=AtomicU64::new(0);
static RETARD:AtomicU64=AtomicU64::new(0);
static N_REVEILS:AtomicU64=AtomicU64::new(0);

pub fn presentation_dcn() {
    let Some(n)=crate::drivers::dcn_cadence::compteur() else{return};
    let avant=IMAGE.swap(n,Ordering::Relaxed);
    if avant!=u32::MAX {
        let delta=n.wrapping_sub(avant)&crate::drivers::dcn_cadence::MASQUE_COMPTEUR;
        if delta==0 {MEME.fetch_add(1,Ordering::Relaxed);}
        if delta>1 {SAUTS.fetch_add((delta-1) as u64,Ordering::Relaxed);}
    }
}

pub fn reveil_dcn(cpu:usize,echeance:u64,fin:crate::kernel::sync::reveil::Fin) {
    if cpu!=crate::arch::x86_64::smp::cpu_index(){MIGRATIONS.fetch_add(1,Ordering::Relaxed);}
    if matches!(fin,crate::kernel::sync::reveil::Fin::Echeance){
        let maintenant=crate::kernel::timer::monotonic_ns();
        publie_max(&RETARD,maintenant.saturating_sub(echeance));
        N_REVEILS.fetch_add(1,Ordering::Relaxed);
    }
}
pub fn journal_dcn(t:u64){
    let (a,b,classe,irq)=crate::kernel::sync::lockdep::temps();
    let (signaux,vidages,reveils,_)=crate::kernel::sync::reveil::INTERFACE.irq_statistiques();
    crate::serial_println!("BOUCHAUD_DCN_PHASE t_ms={} meme_balayage={} sans_presentation={} migrations_attente={} echeances={} retard_reveil_max_us={} irq_signaux_total={} irq_vidages_total={} irq_reveils_total={} systeme_attente_max_us={} systeme_verrou_max_us={} rang={} systeme_irq_off_max_us={}",
      t,MEME.swap(0,Ordering::Relaxed),SAUTS.swap(0,Ordering::Relaxed),MIGRATIONS.swap(0,Ordering::Relaxed),N_REVEILS.swap(0,Ordering::Relaxed),RETARD.swap(0,Ordering::Relaxed)/1000,signaux,vidages,reveils,a/1000,b/1000,classe,irq/1000);
}
