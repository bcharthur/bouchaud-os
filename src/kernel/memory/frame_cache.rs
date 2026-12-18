//! Magasins de frames physiques par CPU (BOUCHAUD_MAGASINS_FRAMES_V1).
//!
//! # Le defaut
//!
//! Toute frame -- defaut de page anonyme, copie de `fork`, table de pages,
//! cache de pages -- passait par `FRAMES`, UN verrou tournant global qui
//! masque les interruptions, pris et rendu une fois par frame. Sur le Trigkey
//! (16 coeurs), `cargo` lance 16 `rustc` qui fautent leurs tas en parallele :
//! chaque defaut se serialise sur la meme ligne de cache.
//!
//! # Le remede (Linux `per_cpu_pages`, magasins de Bonwick/mimalloc)
//!
//! Chaque coeur garde au plus `LOCAL_CAPACITY` frames. Allouer et liberer y
//! sont locaux. Le verrou global n'est pris qu'aux bords, et par LOT :
//!
//!   * magasin vide  -> `vmm::recharge_magasin`, UNE prise, `LOT` frames ;
//!   * magasin plein -> `vmm::vide_magasin`, UNE prise, `LOT` frames.
//!
//! Le trafic sur `FRAMES` est divise par `LOT` en regime etabli.
//!
//! # Ce qui ne change pas
//!
//! Une frame de magasin appartient a l'ALLOCATEUR : son bit est pose dans le
//! bitmap atomique de `frames_libres`, elle compte comme libre. Le double
//! `free` reste detecte exactement par `vmm::free_frame`, AVANT d'atteindre un
//! magasin, y compris entre coeurs. La mise a zero reste faite par
//! `vmm::alloc_frame` a chaque sortie.
//!
//! # Ordre des verrous
//!
//! Magasin -> `FRAMES`, jamais l'inverse. Deux magasins ne sont jamais tenus
//! ensemble (le vol relache le sien d'abord) : aucun cycle possible.

use crate::arch::x86_64::smp;
use crate::kernel::sync::SpinLockIrq;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const LOCAL_CAPACITY: usize = 64;
/// Frames echangees avec la liste globale par prise du verrou.
const LOT: usize = 32;

struct LocalCache {
    pages: [u64; LOCAL_CAPACITY],
    len: usize,
    hits: u64,
    misses: u64,
    returns: u64,
    spills: u64,
}

impl LocalCache {
    const fn new() -> Self {
        Self { pages: [0; LOCAL_CAPACITY], len: 0, hits: 0, misses: 0, returns: 0, spills: 0 }
    }
    fn pop(&mut self) -> Option<u64> {
        if self.len == 0 { None } else {
            self.len -= 1;
            Some(self.pages[self.len])
        }
    }
}

/// Une ligne de cache par coeur : le magasin d'un coeur ne doit pas partager
/// sa ligne avec le verrou du voisin.
#[repr(align(64))]
struct Magasin {
    cache: SpinLockIrq<LocalCache>,
    /// Miroir de `len`, lisible sans verrou (boite noire, panique).
    garnis: AtomicUsize,
}

static LOCAL: [Magasin; smp::MAX_CPUS] = [const {
    Magasin { cache: SpinLockIrq::new(LocalCache::new()), garnis: AtomicUsize::new(0) }
}; smp::MAX_CPUS];
static VOLS: AtomicU64 = AtomicU64::new(0);
static DRAINS: AtomicU64 = AtomicU64::new(0);

fn cpu() -> usize { smp::cpu_index().min(smp::MAX_CPUS - 1) }

/// Une frame du magasin local (bit pose : l'appelant `vmm` la marque
/// occupee). Appele uniquement par `vmm::alloc_frame_a_recouvrir`.
pub(crate) fn prend() -> Option<u64> {
    let m = &LOCAL[cpu()];
    {
        let mut l = m.cache.lock();
        if let Some(page) = l.pop() {
            l.hits += 1;
            m.garnis.store(l.len, Ordering::Relaxed);
            return Some(page);
        }
        l.misses += 1;
        let n = crate::kernel::vmm::recharge_magasin(&mut l.pages[..LOT]);
        l.len = n;
        let page = l.pop();
        m.garnis.store(l.len, Ordering::Relaxed);
        if page.is_some() { return page; }
    }
    // Liste globale epuisee : les frames dormant dans les magasins des autres
    // coeurs sont libres. Un seul magasin tenu a la fois.
    for autre in LOCAL.iter() {
        if autre.garnis.load(Ordering::Relaxed) == 0 { continue; }
        let mut l = autre.cache.lock();
        if let Some(page) = l.pop() {
            autre.garnis.store(l.len, Ordering::Relaxed);
            VOLS.fetch_add(1, Ordering::Relaxed);
            return Some(page);
        }
    }
    None
}

/// Range une frame rendue (bit deja pose par `vmm::free_frame`).
pub(crate) fn depose(page: u64) {
    let m = &LOCAL[cpu()];
    let mut l = m.cache.lock();
    if l.len == LOCAL_CAPACITY {
        // On rend les frames les plus ANCIENNES (bas de pile) et on garde
        // les plus recentes, encore chaudes en cache.
        crate::kernel::vmm::vide_magasin(&l.pages[..LOT]);
        l.pages.copy_within(LOT.., 0);
        l.len -= LOT;
        l.spills += 1;
    }
    let len = l.len;
    l.pages[len] = page;
    l.len += 1;
    l.returns += 1;
    m.garnis.store(l.len, Ordering::Relaxed);
}

/// API historique du cache de pages : identique a `vmm::alloc_frame`.
pub fn alloc_frame() -> Option<u64> {
    crate::kernel::vmm::alloc_frame()
}

pub fn free_frame(page: u64) {
    crate::kernel::vmm::free_frame(page);
}

/// Rendre a la liste globale sans passer par le magasin local (reclamation).
pub fn free_frame_global(page: u64) {
    crate::kernel::vmm::free_frame_hors_magasin(page);
}

/// Rend les frames des magasins a la liste globale (pression memoire).
pub fn drain(limit: usize) -> usize {
    let mut drained = 0usize;
    let mut tampon = [0u64; LOT];
    for m in LOCAL.iter() {
        while drained < limit {
            let n = {
                let mut l = m.cache.lock();
                let n = l.len.min(LOT).min(limit - drained);
                let debut = l.len - n;
                tampon[..n].copy_from_slice(&l.pages[debut..l.len]);
                l.len = debut;
                m.garnis.store(l.len, Ordering::Relaxed);
                n
            };
            if n == 0 { break; }
            crate::kernel::vmm::vide_magasin(&tampon[..n]);
            drained += n;
        }
        if drained >= limit { break; }
    }
    if drained != 0 { DRAINS.fetch_add(drained as u64, Ordering::Relaxed); }
    drained
}

pub fn cached_pages() -> usize {
    LOCAL.iter().map(|m| m.garnis.load(Ordering::Relaxed)).sum()
}

pub fn log_stats() {
    let (mut hits, mut misses, mut returns, mut spills) = (0u64, 0u64, 0u64, 0u64);
    for m in LOCAL.iter() {
        let l = m.cache.lock();
        hits += l.hits;
        misses += l.misses;
        returns += l.returns;
        spills += l.spills;
    }
    crate::serial_println!(
        "[MEM-NG-FRAMECACHE] cached={} hits={} misses={} returns={} spills={} vols={} drained={} lot={}",
        cached_pages(), hits, misses, returns, spills,
        VOLS.load(Ordering::Relaxed), DRAINS.load(Ordering::Relaxed), LOT
    );
}
