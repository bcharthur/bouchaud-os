//! Premiere etape materielle AMD (BOUCHAUD_AMDGPU_SONDE_SCANOUT_V1).
//!
//! Le Trigkey porte un Ryzen 7 5800H : iGPU « Cezanne » (Vega 8, GFX 9.3,
//! moteur d'affichage DCN 2.1). Aujourd'hui l'ecran est le framebuffer GOP du
//! micrologiciel, et chaque trame du bureau y est RECOPIEE par le processeur.
//!
//! Cette sonde, en LECTURE SEULE, trouve le pipe d'affichage qui balaie ce
//! framebuffer : elle lit, pour chacun des quatre HUBP du DCN 2.1, l'adresse
//! de surface primaire et la taille du viewport, et designe celui dont le
//! viewport a les dimensions du mode GOP. C'est le prerequis du page-flip
//! materiel : faire pointer ce HUBP sur un tampon a nous au lieu de recopier
//! chaque trame. Aucun registre n'est ecrit, le bus master n'est pas active.
//!
//! Decalages : Linux `drivers/gpu/drm/amd/include/renoir_ip_offset.h`
//! (DCN_BASE seg 2 = 0x34C0, GC_BASE seg 0 = 0x2000) et
//! `asic_reg/dcn/dcn_2_1_0_offset.h` / `_sh_mask.h`, `gc_9_1_offset.h`
//! (licence MIT, AMD). Adresse octet = (base du segment + registre) * 4, dans
//! l'ouverture de registres (BAR 5, `rmmio` d'amdgpu).

/// Segments des blocs IP (renoir_ip_offset.h), en mots de 32 bits.
pub const DCN_SEG2: u32 = 0x0000_34C0;
pub const GC_SEG0: u32 = 0x0000_2000;

/// Registres DCN 2.1 du HUBP 0 (dcn_2_1_0_offset.h, BASE_IDX 2).
pub const HUBP0_PRI_VIEWPORT_DIMENSION: u32 = 0x05ea;
pub const HUBP0_SURFACE_CONFIG: u32 = 0x05e5;
pub const HUBPREQ0_PRIMARY_SURFACE_ADDRESS: u32 = 0x060a;
pub const HUBPREQ0_PRIMARY_SURFACE_ADDRESS_HIGH: u32 = 0x060b;
/// Ecart entre deux instances HUBP/HUBPREQ (0x06c6 - 0x05ea).
pub const ECART_PIPE: u32 = 0xdc;
pub const PIPES_DCN21: u32 = 4;
/// GRBM_STATUS (gc_9_1_offset.h, BASE_IDX 0).
pub const GRBM_STATUS: u32 = 0x0004;

/// Etendue d'ouverture a projeter : couvre le dernier registre lu.
pub const OUVERTURE_OCTETS: u64 = 0x1_0000;

/// Decalage en octets d'un registre dans l'ouverture.
pub const fn octet(segment: u32, registre: u32) -> u32 {
    (segment + registre) * 4
}

/// Decalage d'un registre HUBP/HUBPREQ du pipe `pipe`.
pub const fn octet_pipe(registre_pipe0: u32, pipe: u32) -> u32 {
    octet(DCN_SEG2, registre_pipe0 + pipe * ECART_PIPE)
}

/// (largeur, hauteur) d'un DCSURF_PRI_VIEWPORT_DIMENSION.
pub const fn viewport(valeur: u32) -> (u32, u32) {
    (valeur & 0x3fff, (valeur >> 16) & 0x3fff)
}

/// Ce que la sonde a lu d'un pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipe {
    pub largeur: u32,
    pub hauteur: u32,
    pub adresse: u64,
    pub format: u32,
}

/// Le pipe qui balaie le mode GOP : viewport aux dimensions du mode, surface
/// non nulle. `None` si aucun, ou si plusieurs sont ambigus.
pub fn pipe_du_gop(pipes: &[Pipe], largeur: u32, hauteur: u32) -> Option<usize> {
    let mut trouve = None;
    for (i, p) in pipes.iter().enumerate() {
        if p.largeur == largeur && p.hauteur == hauteur && p.adresse != 0 {
            if trouve.is_some() {
                return None;
            }
            trouve = Some(i);
        }
    }
    trouve
}

#[cfg(not(test))]
mod materiel {
    use super::*;
    use crate::arch::x86_64::pci;

    fn lit(base: *const u8, decalage: u32) -> u32 {
        unsafe { core::ptr::read_volatile(base.add(decalage as usize) as *const u32) }
    }

    /// Sonde une fois, au demarrage, si l'affichage PCI est un AMD. Journal
    /// `AMDGPU_SONDE ...` ; ne change rien a l'etat du materiel.
    pub fn sonde() {
        let Some(dev) = pci::find_display() else { return };
        if dev.vendor != 0x1002 {
            return;
        }
        let bar = match pci::bar_decode(&dev, 5) {
            pci::Bar::Memoire32 { adresse, .. } if adresse != 0 => adresse as u64,
            pci::Bar::Memoire64 { adresse, .. } if adresse != 0 => adresse,
            _ => {
                crate::serial_println!("AMDGPU_SONDE device={:#06x} verdict=bar5-absent", dev.device);
                return;
            }
        };
        let Ok(base) = crate::kernel::memory::mappe_mmio(bar, OUVERTURE_OCTETS) else {
            crate::serial_println!("AMDGPU_SONDE device={:#06x} verdict=mmio-refuse", dev.device);
            return;
        };
        let base = base as *const u8;
        let grbm = lit(base, octet(GC_SEG0, GRBM_STATUS));
        let mut pipes = [Pipe { largeur: 0, hauteur: 0, adresse: 0, format: 0 }; PIPES_DCN21 as usize];
        for (i, p) in pipes.iter_mut().enumerate() {
            let i = i as u32;
            let (largeur, hauteur) = viewport(lit(base, octet_pipe(HUBP0_PRI_VIEWPORT_DIMENSION, i)));
            let bas = lit(base, octet_pipe(HUBPREQ0_PRIMARY_SURFACE_ADDRESS, i)) as u64;
            let haut = lit(base, octet_pipe(HUBPREQ0_PRIMARY_SURFACE_ADDRESS_HIGH, i)) as u64 & 0xffff;
            let format = lit(base, octet_pipe(HUBP0_SURFACE_CONFIG, i)) & 0x7f;
            *p = Pipe { largeur, hauteur, adresse: (haut << 32) | bas, format };
            crate::serial_println!(
                "AMDGPU_SONDE_PIPE pipe={} viewport={}x{} surface={:#x} format={}",
                i, largeur, hauteur, p.adresse, format
            );
        }
        let (gl, gh) = crate::drivers::gfx::dimensions_gop().unwrap_or((0, 0));
        let choisi = pipe_du_gop(&pipes, gl as u32, gh as u32);
        crate::serial_println!(
            "AMDGPU_SONDE device={:#06x} bdf={:02x}:{:02x}.{} rmmio={:#x} grbm_status={:#010x} gop={}x{} pipe_gop={} verdict={}",
            dev.device, dev.bus, dev.slot, dev.func, bar, grbm, gl, gh,
            choisi.map_or(-1, |p| p as i64),
            if choisi.is_some() { "scanout-identifie" } else { "scanout-non-identifie" }
        );
    }
}

#[cfg(not(test))]
pub use materiel::sonde;
