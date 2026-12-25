//! Acces au GPU AMD : registres, zone du pilote en memoire graphique, et
//! messages au microcontroleur d'alimentation (SMU).
//!
//! Sources : Linux v6.12, amdgpu (MIT) -- smu_v12_0.c, renoir_ip_offset.h.

use super::memoire::{BUREAU, BUREAU_OCTETS, MC, MMHUB, ZONE, ZONE_OCTETS};
use crate::arch::x86_64::pci;
use crate::drivers::dcn_audio::Registres;
use crate::kernel::timer::monotonic_ns;

// Index absolus : base du bloc (renoir_ip_offset.h) + registre.
const SMU_MESSAGE: usize = 0x16282;
const SMU_ARGUMENT: usize = 0x16292;
pub(super) const SMU_REPONSE: usize = 0x1629a;
/// NBIO, HDP_MEM_COHERENCY_FLUSH_CNTL.
const HDP_VIDANGE: usize = 0xd20 + 0xf7;
/// HDP_READ_CACHE_INVALIDATE.
const HDP_RELECTURE: usize = 0xf20 + 0xd1;

/// Suite des ecritures, pour la comparer a celle de Linux
/// (`tools/gpu/registres_gfx.py suite`). Ouverte par l'essai de l'anneau seul :
/// ailleurs, elle ne coute que la lecture d'un drapeau.
pub(super) mod suite {
    use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
    const N: usize = 4096;
    static OUVERTE: AtomicBool = AtomicBool::new(false);
    static RANG: AtomicUsize = AtomicUsize::new(0);
    static ECRITS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

    pub(super) fn note(reg: usize, v: u32) {
        if OUVERTE.load(Relaxed) {
            if let Some(e) = ECRITS.get(RANG.fetch_add(1, Relaxed)) { e.store((reg as u64) << 32 | v as u64, Relaxed); }
        }
    }
    pub(in super::super) fn ouvre() {
        RANG.store(0, Relaxed);
        OUVERTE.store(true, Relaxed);
    }
    pub(in super::super) fn annonce() {
        OUVERTE.store(false, Relaxed);
        let n = RANG.load(Relaxed);
        for e in &ECRITS[..n.min(N)] {
            let e = e.load(Relaxed);
            crate::serial_println!("BOUCHAUD_AMD_ECRIT r={:x} v={:x}", e >> 32, e as u32);
        }
        crate::serial_println!("BOUCHAUD_AMD_SUITE ecritures={} perdues={}", n, n.saturating_sub(N));
    }
}

#[derive(Clone, Copy)]
pub(super) struct Gpu {
    r: Registres,
    /// Zone du pilote (`memoire::ZONE`), non cachable, vue du processeur.
    cpu: u64,
}
impl Gpu {
    pub(super) fn lit(self, reg: usize) -> u32 { self.r.lis(0, reg) }
    pub(super) fn ecrit(self, reg: usize, v: u32) {
        suite::note(reg, v);
        self.r.ecris(0, reg, v)
    }
    pub(super) fn maj(self, reg: usize, masque: u32, v: u32) {
        self.ecrit(reg, self.lit(reg) & !masque | v & masque);
    }
    pub(super) fn mem(self, o: u64) -> *mut u32 { (self.cpu + o) as *mut u32 }
    pub(super) fn pose(self, o: u64, v: u32) { unsafe { core::ptr::write_volatile(self.mem(o), v) } }
    /// Dans la place du bureau (`memoire::BUREAU`), qui precede la zone.
    pub(super) fn mem_bureau(self, o: u64) -> *mut u32 {
        debug_assert!(o < BUREAU_OCTETS);
        (self.cpu - ZONE + BUREAU + o) as *mut u32
    }
    pub(super) fn pose_bureau(self, o: u64, v: u32) { unsafe { core::ptr::write_volatile(self.mem_bureau(o), v) } }
    pub(super) fn relit_bureau(self, o: u64) -> u32 { unsafe { core::ptr::read_volatile(self.mem_bureau(o)) } }
    /// Les ecritures du processeur deviennent visibles des moteurs.
    pub(super) fn vidange(self) {
        self.ecrit(HDP_VIDANGE, 0);
        self.lit(HDP_VIDANGE);
    }
    /// Les ecritures des moteurs deviennent visibles du processeur.
    pub(super) fn relecture(self) {
        // Hors de la suite notee : l'attente d'une borne la repete sans fin.
        self.r.ecris(0, HDP_RELECTURE, 1);
    }
    pub(super) fn relit(self, o: u64) -> u32 { unsafe { core::ptr::read_volatile(self.mem(o)) } }
}
pub(super) fn jusqua(ms: u64, mut vrai: impl FnMut() -> bool) -> bool {
    let fin = monotonic_ns() + ms * 1_000_000;
    loop {
        if vrai() { return true; }
        if monotonic_ns() > fin { return false; }
        core::hint::spin_loop();
    }
}
pub(super) fn pause(ms: u64) { jusqua(ms, || false); }

pub(super) fn ouvre() -> Result<Gpu, &'static str> {
    let g = pci::find_display().filter(|g| (g.vendor, g.device) == (0x1002, 0x1638)).ok_or("puce-inconnue")?;
    let pci::Bar::Memoire64 { adresse, prefetch: true } = pci::bar_decode(&g, 0) else { return Err("bar0") };
    let r = Registres::ouvre().ok_or("bar5")?;
    if r.lis(0xd20, 0xc3) != 3072 || r.lis(0, MMHUB + 0x82c) & 0xffffff != (MC >> 24) as u32 {
        return Err("vram-inattendue");
    }
    // Non cachable : anneaux et bornes sont lus par les deux cotes.
    let cpu = crate::kernel::memory::mappe_mmio(adresse + ZONE, ZONE_OCTETS).map_err(|_| "projection")? as u64;
    // La vue des adresses physiques est lineaire : `mem_bureau` s'y repere.
    let bureau = crate::kernel::memory::mappe_mmio(adresse + BUREAU, BUREAU_OCTETS).map_err(|_| "projection")? as u64;
    if bureau.checked_add(ZONE - BUREAU) != Some(cpu) {
        return Err("projection");
    }
    Ok(Gpu { r, cpu })
}

/// Une seule boite aux lettres pour tous : une question a la fois.
pub(super) fn smu(g: Gpu, message: u32, argument: u32) -> Result<u32, &'static str> {
    static BOITE: crate::kernel::sync::SleepMutex<()> = crate::kernel::sync::SleepMutex::new(());
    let _seul = BOITE.lock();
    if !jusqua(100, || g.lit(SMU_REPONSE) != 0) {
        return Err("smu-occupe");
    }
    g.ecrit(SMU_REPONSE, 0);
    g.ecrit(SMU_ARGUMENT, argument);
    g.ecrit(SMU_MESSAGE, message);
    if !jusqua(200, || g.lit(SMU_REPONSE) != 0) {
        return Err("smu-muet");
    }
    if g.lit(SMU_REPONSE) != 1 {
        return Err("smu-refus");
    }
    Ok(g.lit(SMU_ARGUMENT))
}
