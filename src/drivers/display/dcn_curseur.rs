//! Plan curseur du DCN 2.1, surface ARGB lineaire en VRAM de l'APU.
//! AMD dcn_2_1_0_offset.h et dcn_2_1_0_sh_mask.h. Disposition et format
//! d'apres AMD display/dc/hubp/dcn20/dcn20_hubp.c et hubp.h (MIT).
//! Tout autre pipe, format, ecran ou fenetre memoire garde le rendu CPU.

const OCTETS: u64 = 64 * 64 * 4;
// Petit pool du pilote DCN dans le BAR0 connu, après le GOP et avant
// la réserve de la plateforme. Une seule surface utilisée à la fois.
const CASES: u64 = 16;
const DEBUT: u64 = 16 * 1024 * 1024;
const PLAN: usize = 0x678;
const CONVERSION: usize = 0xce0;
const FORMAT: u32 = (3 << 24) | (2 << 8); // 8 lignes, premultiplie, pas 64
const SEG: usize = 0x34c0;

#[cfg(test)]
fn adresse(base: u64, taille_mio: u32, limite_kio: u32, gop: u64) -> Option<u64> {
    adresse_case(base, taille_mio, limite_kio, gop, 0)
}

fn adresse_case(base: u64, taille_mio: u32, limite_kio: u32, gop: u64, case: u64) -> Option<u64> {
    if case >= CASES {
        return None;
    }
    let decalage = DEBUT + case * OCTETS;
    let fin = decalage + OCTETS;
    if taille_mio != 3072
        || base & 0xfffffff != 0
        || base == 0
        || gop > DEBUT
        || fin > u64::from(limite_kio) * 1024
        || fin > u64::from(taille_mio) * 1024 * 1024
    {
        return None;
    }
    base.checked_add(decalage).filter(|v| *v < (1u64 << 48))
}

fn disponible(pixels: &[u32], mut lire: impl FnMut(usize) -> u32) -> bool {
    let mut vierge = true;
    let mut identique = true;
    for (i, &pixel) in pixels.iter().enumerate() {
        let v = lire(i);
        vierge &= v == 0;
        identique &= v == pixel;
        if !vierge && !identique {
            return false;
        }
    }
    true
}

fn position(x: usize, y: usize) -> Option<u32> {
    if x >= 1920 || y >= 1080 {
        return None;
    }
    Some(((x as u32) << 16) | y as u32)
}

#[cfg(not(test))]
mod pilote {
    use super::*;
    use crate::arch::x86_64::pci;
    use crate::drivers::{dcn_audio::Registres, gfx};
    use crate::kernel::sync::SleepMutex;

    struct Plan {
        r: Registres,
        controle: u32,
        conversion: u32,
        actif: bool,
    }
    static ETAT: SleepMutex<Option<Plan>> = SleepMutex::new(None);

    pub fn prepare(limite_kio: u32, gop: u64) -> Option<()> {
        let gpu = pci::find_display()?;
        if (gpu.vendor, gpu.device, gpu.bus, gpu.slot, gpu.func) != (0x1002, 0x1638, 4, 0, 0) {
            return None;
        }
        let pci::Bar::Memoire64 {
            adresse: bar,
            prefetch: true,
        } = pci::bar_decode(&gpu, 0)
        else {
            return None;
        };
        if bar != 0xd0000000 {
            return None;
        }
        let r = Registres::ouvre()?;
        let lit = |o| r.lis(SEG, o);
        if gfx::dimensions_gop() != Some((1920, 1080))
            || crate::drivers::dcn_audio::otg_affichant(r) != Some(0)
            || lit(0x607) != 1920
            || lit(0x5e5) & 127 != 8
            || lit(PLAN) & 1 != 0
            || lit(CONVERSION) & 1 != 0
            || lit(PLAN + 1) != 0
            || lit(PLAN + 2) != 0
        {
            return None;
        }
        let mem = r.lis(0xd20, 0xc3);
        let mc = (u64::from(lit(0x60b) & 0xffff) << 32) | u64::from(lit(0x60a));
        if mc != 0xf400000000 || lit(0x1b2a) & 0x7fff != 2199 || lit(0x1b2f) & 0x7fff != 1124 {
            return None;
        }
        let pixels = crate::drivers::virtio_gpu_curseur::image();
        let mut choix = None;
        for i in 0..CASES {
            let Some(surface) = adresse_case(mc, mem, limite_kio, gop, i) else {
                break;
            };
            let cpu = adresse_case(bar, mem, limite_kio, gop, i)?;
            let p = crate::kernel::memory::mappe_mmio(cpu, OCTETS).ok()? as *mut u32;
            // Une case non vierge et étrangère est toujours conservée.
            let libre = || disponible(&pixels, |k| unsafe { core::ptr::read_volatile(p.add(k)) });
            if libre() && libre() {
                choix = Some((surface, p, i));
                break;
            }
        }
        let Some((surface, p, indice)) = choix else {
            crate::serial_println!("BOUCHAUD_DCN_CURSEUR memoire=occupee cases={}", CASES);
            return None;
        };
        crate::serial_println!("BOUCHAUD_DCN_CURSEUR case={} taille={}", indice, OCTETS);
        for (i, &pixel) in pixels.iter().enumerate() {
            unsafe {
                core::ptr::write_volatile(p.add(i), pixel);
            }
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        for (i, &pixel) in pixels.iter().enumerate() {
            if unsafe { core::ptr::read_volatile(p.add(i)) } != pixel {
                return None;
            }
        }
        let precedents = [
            (PLAN + 2, lit(PLAN + 2)),
            (PLAN + 1, lit(PLAN + 1)),
            (PLAN + 3, lit(PLAN + 3)),
            (PLAN + 5, lit(PLAN + 5)),
            (0x65e, lit(0x65e)),
        ];
        let controle = lit(PLAN);
        let conversion = lit(CONVERSION) & 255;
        r.ecris(SEG, PLAN + 2, (surface >> 32) as u32);
        r.ecris(SEG, PLAN + 1, surface as u32);
        r.ecris(SEG, PLAN + 3, 64 << 16 | 64);
        r.ecris(SEG, PLAN + 5, 0);
        r.ecris(SEG, 0x65e, 3 << 8);
        if lit(PLAN + 1) != surface as u32
            || lit(PLAN + 2) != (surface >> 32) as u32
            || lit(PLAN + 3) != 64 << 16 | 64
        {
            for (reg, val) in precedents {
                r.ecris(SEG, reg, val);
            }
            return None;
        }
        *ETAT.lock() = Some(Plan {
            r,
            controle,
            conversion,
            actif: false,
        });
        crate::serial_println!(
            "BOUCHAUD_DCN_CURSEUR pret=1 surface={:#x} octets={}",
            surface,
            OCTETS
        );
        Some(())
    }

    pub fn cache() {
        let mut garde = ETAT.lock();
        if let Some(p) = garde.as_mut().filter(|p| p.actif) {
            p.r.ecris(SEG, PLAN, p.controle);
            p.r.ecris(SEG, CONVERSION, p.conversion);
            p.actif = false;
        }
    }

    pub fn pose(x: usize, y: usize) -> bool {
        if crate::net::diag_distant::VUE.active() || gfx::userland_owns_display() {
            cache();
            return false;
        }
        let Some(pos) = position(x, y) else {
            cache();
            return false;
        };
        let mut garde = ETAT.lock();
        let Some(p) = garde.as_mut() else {
            return false;
        };
        let r = p.r;
        r.ecris(SEG, PLAN + 4, pos);
        // DCHUB refclk de Cezanne 48 MHz, horloge pixel du mode en cours.
        r.ecris(SEG, PLAN + 7, (x * 48000 / crate::drivers::dcn_mode::pixel_khz() as usize) as u32);
        if !p.actif {
            r.ecris(SEG, CONVERSION, 0x21);
            r.ecris(SEG, PLAN, FORMAT | 1);
            if r.lis(SEG, PLAN) & 0x1f030711 != FORMAT | 1 || r.lis(SEG, CONVERSION) & 0x71 != 0x21
            {
                r.ecris(SEG, PLAN, p.controle);
                r.ecris(SEG, CONVERSION, p.conversion);
                *garde = None;
                return false;
            }
            p.actif = true;
        }
        true
    }
}
#[cfg(not(test))]
pub use pilote::{cache, pose, prepare};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zone_reservee() {
        let base = 0xf400000000;
        assert_eq!(adresse(base, 3072, 3000000, 8294400), Some(base + DEBUT));
        assert_eq!(adresse(base, 3072, 16384, 8294400), None);
        assert_eq!(adresse(base, 3072, 3000000, DEBUT + 1), None);
        assert_eq!(adresse(base, 0, 3000000, 8294400), None);
        assert_eq!(adresse(u64::MAX, 3072, 3000000, 8294400), None);
    }
    #[test]
    fn pool_borne_et_non_destructif() {
        let b = 0xf400000000;
        assert_eq!(adresse_case(b, 3072, 16400, 8294400, 1), None);
        assert_eq!(
            adresse_case(b, 3072, 3000000, 8294400, 1),
            Some(b + DEBUT + OCTETS)
        );
        assert_eq!(adresse_case(b, 3072, 3000000, 8294400, CASES), None);
        let curseur = [0, 5, 12, 0];
        assert!(disponible(&curseur, |_| 0));
        assert!(disponible(&curseur, |i| curseur[i]));
        assert!(!disponible(&curseur, |i| [0, 5, 0, 0][i]));
        assert!(!disponible(&curseur, |_| u32::MAX));
    }
    #[test]
    fn bords() {
        assert_eq!(position(1919, 1079), Some(1919 << 16 | 1079));
        assert_eq!(position(1920, 0), None);
        assert_eq!(position(0, 1080), None);
    }
}
