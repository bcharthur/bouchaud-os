//! FREQUENCE EFFECTIVE DES COEURS, ET ETAT DE LA POLITIQUE DE PERFORMANCE.
//!
//! Le noyau ne programme aucune frequence : il ne savait donc pas dire a quelle
//! vitesse tournait un Ryzen 7 5800H qui execute le fil principal d'un
//! navigateur a 100 %. `APERF / MPERF` le dit sans rien supposer : MPERF compte
//! a la frequence de reference (celle du TSC), APERF a la frequence reelle du
//! coeur tant qu'il execute. `frequence = frequence_TSC x APERF / MPERF`.
//!
//! Un coeur au repos (HLT) ne compte pas : un rapport n'a de sens que pour un
//! coeur qui travaille, et le releve se fait donc au tic de ce coeur, a raison
//! d'un par seconde.
//!
//! Tout est gardé par CPUID : lire un MSR absent leve une faute de protection
//! generale, et un noyau qui faute au demarrage ne dit rien a personne.

use core::arch::asm;
use core::arch::x86_64::__cpuid;
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use alloc::format;
use alloc::string::String;

const MAX_CPUS: usize = 16;
const MSR_MPERF: u32 = 0xE7;
const MSR_APERF: u32 = 0xE8;
const MSR_AMD_CPPC_CAP1: u32 = 0xC001_02B0;
const MSR_AMD_CPPC_ENABLE: u32 = 0xC001_02B1;
const MSR_AMD_CPPC_REQ: u32 = 0xC001_02B3;

/// 0 : pas encore sonde ; 1 : APERF/MPERF absents ; 2 : presents.
static ETAT: AtomicU8 = AtomicU8::new(0);
static DERNIER_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static DERNIER_APERF: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static DERNIER_MPERF: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// Millièmes : 1000 = frequence de reference, 1375 = 37,5 % au-dessus.
static RATIO_MILLE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

#[inline]
fn lit_msr(msr: u32) -> u64 {
    let (haut, bas): (u32, u32);
    unsafe {
        asm!("rdmsr", in("ecx") msr, out("eax") bas, out("edx") haut,
             options(nomem, nostack, preserves_flags));
    }
    ((haut as u64) << 32) | bas as u64
}

fn aperf_mperf_disponibles() -> bool {
    match ETAT.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            // CPUID.6:ECX[0] : compteurs APERF/MPERF.
            let present = unsafe { __cpuid(0) }.eax >= 6 && unsafe { __cpuid(6) }.ecx & 1 != 0;
            ETAT.store(if present { 2 } else { 1 }, Ordering::Relaxed);
            present
        }
    }
}

/// Appele au tic du coeur `cpu` ; au plus un releve par seconde et par coeur.
pub fn echantillonne(cpu: usize, tsc: u64) {
    if cpu >= MAX_CPUS || !aperf_mperf_disponibles() {
        return;
    }
    let Some(hz) = crate::kernel::timer::tsc_hz() else { return };
    let dernier = DERNIER_TSC[cpu].load(Ordering::Relaxed);
    if dernier != 0 && tsc.wrapping_sub(dernier) < hz {
        return;
    }
    let (aperf, mperf) = (lit_msr(MSR_APERF), lit_msr(MSR_MPERF));
    let (a0, m0) = (
        DERNIER_APERF[cpu].swap(aperf, Ordering::Relaxed),
        DERNIER_MPERF[cpu].swap(mperf, Ordering::Relaxed),
    );
    DERNIER_TSC[cpu].store(tsc, Ordering::Relaxed);
    if dernier != 0 {
        let (da, dm) = (aperf.wrapping_sub(a0), mperf.wrapping_sub(m0));
        // Moins d'un million de cycles de reference : le coeur dormait, le
        // rapport ne dirait rien.
        if dm > 1_000_000 {
            RATIO_MILLE[cpu].store(da.saturating_mul(1000) / dm, Ordering::Relaxed);
        }
    }
}

/// Etat de l'interface CPPC (AMD) : ce que le micrologiciel a laisse.
fn cppc() -> String {
    let amd = {
        let v = unsafe { __cpuid(0) };
        v.ebx == 0x6874_7541 && v.edx == 0x6974_6e65 && v.ecx == 0x444d_4163
    };
    if !amd || unsafe { __cpuid(0x8000_0000) }.eax < 0x8000_0008 {
        return String::from("cppc=non_amd");
    }
    // CPUID.8000_0008:EBX[27] : interface CPPC par MSR.
    if unsafe { __cpuid(0x8000_0008) }.ebx & (1 << 27) == 0 {
        return String::from("cppc=absent");
    }
    let actif = lit_msr(MSR_AMD_CPPC_ENABLE);
    if actif & 1 == 0 {
        return format!("cppc=desactive enable={:#x}", actif);
    }
    let (cap1, req) = (lit_msr(MSR_AMD_CPPC_CAP1), lit_msr(MSR_AMD_CPPC_REQ));
    format!(
        "cppc=actif cap1={:#x} (haut={} nominal={} bas_lineaire={} bas={}) req={:#x} (max={} min={} voulu={} epp={})",
        cap1, (cap1 >> 24) & 0xff, (cap1 >> 16) & 0xff, (cap1 >> 8) & 0xff, cap1 & 0xff,
        req, req & 0xff, (req >> 8) & 0xff, (req >> 16) & 0xff, (req >> 24) & 0xff,
    )
}

/// Boost materiel et P-state courant (AMD, lecture seule) : HWCR.CpbDis
/// (MSR 0xC001_0015 bit 25) et PStateStat (0xC001_0063).
fn boost_et_pstate() -> String {
    let v = unsafe { __cpuid(0) };
    if !(v.ebx == 0x6874_7541 && v.edx == 0x6974_6e65 && v.ecx == 0x444d_4163) {
        return String::new();
    }
    let hwcr = lit_msr(0xC001_0015);
    let stat = lit_msr(0xC001_0063);
    format!(" boost={} pstate={}", if hwcr & (1 << 25) == 0 { "actif" } else { "coupe" }, stat & 7)
}

/// Frequence effective du coeur le plus rapide, et moyenne de ceux qui ont
/// travaille, en MHz.
pub fn mhz() -> Option<(u64, u64)> {
    if !aperf_mperf_disponibles() { return None; }
    let base = crate::kernel::timer::tsc_hz()? / 1_000_000;
    let (mut haut, mut somme, mut n) = (0, 0, 0);
    for r in RATIO_MILLE.iter().map(|r| r.load(Ordering::Relaxed)).filter(|r| *r != 0) {
        haut = haut.max(base * r / 1000);
        somme += base * r / 1000;
        n += 1;
    }
    (n != 0).then(|| (haut, somme / n))
}

/// La ligne de journal : frequence par coeur ayant travaille, et etat CPPC.
pub fn ligne() -> Option<String> {
    if !aperf_mperf_disponibles() {
        return None;
    }
    let hz = crate::kernel::timer::tsc_hz()?;
    let mut mhz = String::new();
    let (mut maxi, mut vus) = (0u64, 0usize);
    for cpu in 0..MAX_CPUS {
        let ratio = RATIO_MILLE[cpu].load(Ordering::Relaxed);
        let valeur = hz / 1_000_000 * ratio / 1000;
        if cpu != 0 {
            mhz.push(',');
        }
        if ratio == 0 {
            mhz.push('-');
        } else {
            mhz.push_str(&format!("{}", valeur));
            maxi = maxi.max(valeur);
            vus += 1;
        }
    }
    let (etage, port, s) = crate::arch::x86_64::cpu::releve_sommeil();
    Some(format!("CPU_FREQ ref_mhz={} coeurs_mesures={} max_mhz={} mhz=[{}] {}{} sommeil_etage={} port={:#x} sommeils={}/{}/{} sommeils_ms={}/{}/{}",
        hz / 1_000_000, vus, maxi, mhz, cppc(), boost_et_pstate(), etage, port.unwrap_or(0),
        s[0].0, s[1].0, s[2].0, s[0].1 / 1_000_000, s[1].1 / 1_000_000, s[2].1 / 1_000_000))
}
