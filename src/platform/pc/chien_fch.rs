//! BOUCHAUD_CHIEN_FCH_V1 : chien de garde materiel du chipset AMD (FCH).
//!
//! Arme avant un essai de pilote qui peut figer la machine ; s'il n'est ni
//! nourri ni desarme, le chipset redemarre l'ordinateur sans l'aide du noyau.
//! Registres du FCH (PPR AMD famille 17h/19h) : PM a FED8_0300h, minuterie a
//! FEB0_0000h ou FED8_0B00h.

use crate::arch::x86_64::pci;
use core::sync::atomic::{AtomicU64, Ordering::*};

const PM: u64 = 0xfed8_0300;
const MINUTERIE: u64 = 0xfed8_0b00;
const DECODE_WDT: u8 = 1 << 7;
const DECODE_MMIO: u8 = 1 << 1;
const MARCHE: u32 = 1;
const DECLENCHE: u32 = 1 << 1;
/// 0 : reinitialisation ; 1 : extinction.
const ACTION: u32 = 1 << 2;
const INTERDIT: u32 = 1 << 3;
const NOURRIT: u32 = 1 << 7;

static BASE: AtomicU64 = AtomicU64::new(0);

unsafe fn lit32(a: u64) -> u32 {
    core::ptr::read_volatile(a as *const u32)
}
unsafe fn ecrit32(a: u64, v: u32) {
    core::ptr::write_volatile(a as *mut u32, v)
}

/// Arme pour `secondes`. Rend faux, sans rien laisser actif, si la minuterie
/// n'est pas celle attendue ou ne decompte pas.
pub fn arme(secondes: u32) -> bool {
    // Seulement sous un processeur graphique AMD integre connu : meme puce.
    if !pci::find_display().is_some_and(|g| g.vendor == 0x1002 && matches!(g.device, 0x1636 | 0x1638 | 0x164c | 0x15e7)) {
        return false;
    }
    let (Ok(pm), Ok(wdt)) = (
        crate::kernel::memory::mappe_mmio(PM, 8),
        crate::kernel::memory::mappe_mmio(MINUTERIE, 8),
    ) else { return false };
    let wdt = wdt as u64;
    // SAFETY : fenetres MMIO du FCH, projetees non cachables ci-dessus.
    unsafe {
        let r = |i: usize| core::ptr::read_volatile(pm.add(i));
        let w = |i: usize, v: u8| core::ptr::write_volatile(pm.add(i), v);
        if r(4) & DECODE_MMIO == 0 {
            return false;
        }
        w(0, r(0) | DECODE_WDT);
        // Pas d'une seconde, minuterie permise.
        w(3, r(3) & !0b1100 | 0b11);
        let c = lit32(wdt);
        if c == u32::MAX || c & INTERDIT != 0 {
            return false;
        }
        ecrit32(wdt, c & !(ACTION | MARCHE | NOURRIT) | DECLENCHE);
        ecrit32(wdt + 4, secondes.clamp(10, 600));
        let c = lit32(wdt) & !(DECLENCHE | NOURRIT);
        ecrit32(wdt, c | MARCHE);
        ecrit32(wdt, c | MARCHE | NOURRIT);
        BASE.store(wdt, Release);
        // La preuve : le compte descend.
        let depart = lit32(wdt + 4);
        let fin = crate::kernel::timer::monotonic_ns() + 2_500_000_000;
        while crate::kernel::timer::monotonic_ns() < fin {
            if lit32(wdt + 4) < depart {
                crate::serial_println!("BOUCHAUD_CHIEN_FCH arme=1 secondes={}", secondes);
                return true;
            }
            core::hint::spin_loop();
        }
    }
    desarme();
    false
}

pub fn desarme() {
    let wdt = BASE.swap(0, AcqRel);
    if wdt != 0 {
        // SAFETY : adresse publiee par `arme`.
        unsafe { ecrit32(wdt, lit32(wdt) & !(MARCHE | DECLENCHE | NOURRIT)) };
        crate::serial_println!("BOUCHAUD_CHIEN_FCH arme=0");
    }
}
