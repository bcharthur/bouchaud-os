//! BOUCHAUD_DCN_AUDIO_SONDE_V1 : releve, en LECTURE SEULE, de ce que le moteur
//! d'affichage AMD (DCN 2.1, Ryzen 5700U) a configure au demarrage : quelle
//! sortie numerique porte l'ecran, en HDMI ou en DisplayPort, et l'etat de son
//! circuit audio. Le son par le cable video en depend.
//!
//! Offsets et champs : en-tetes MIT d'AMD publies dans Linux
//! (`asic_reg/dcn/dcn_2_1_0_offset.h`, `renoir_ip_offset.h`).

use crate::arch::x86_64::pci::{self, Bar};

/// Bases de segment du bloc DMU, en mots de 32 bits.
const SEG1: usize = 0x00C0;
const SEG2: usize = 0x34C0;
/// Ecart entre deux encodeurs numeriques consecutifs.
const PAS_DIG: usize = 0x100;
const ENCODEURS: usize = 5;

pub fn releve() {
    let Some(gpu) = pci::find_display().filter(|d| d.vendor == 0x1002) else { return };
    // Puces graphiques de la famille Renoir / Lucienne / Cezanne seulement :
    // ces offsets n'ont aucun sens ailleurs.
    if !matches!(gpu.device, 0x1636 | 0x1638 | 0x164c | 0x15e7) {
        crate::serial_println!("BOUCHAUD_DCN_SONDE ignoree gpu={:04x}:{:04x}", gpu.vendor, gpu.device);
        return;
    }
    let bar = match pci::bar_decode(&gpu, 5) {
        Bar::Memoire32 { adresse, .. } => adresse as u64,
        Bar::Memoire64 { adresse, .. } => adresse,
        _ => {
            crate::serial_println!("BOUCHAUD_DCN_SONDE registres introuvables (BAR5)");
            return;
        }
    };
    let Ok(base) = crate::kernel::memory::mappe_mmio(bar, 0x40000) else {
        crate::serial_println!("BOUCHAUD_DCN_SONDE projection refusee");
        return;
    };
    // SAFETY : offsets bornes sous les 256 Kio projetes, lectures alignees.
    let lis = |segment: usize, offset: usize| unsafe {
        core::ptr::read_volatile(base.add((segment + offset) * 4) as *const u32)
    };
    crate::serial_println!("BOUCHAUD_DCN_SONDE gpu={:04x}:{:04x} dto_audio={:#010x}",
        gpu.vendor, gpu.device, lis(SEG1, 0x00ab));
    for i in 0..ENCODEURS {
        let d = i * PAS_DIG;
        let be = lis(SEG2, 0x20af + d);
        crate::serial_println!(
            "BOUCHAUD_DCN_DIG n={} actif={} mode={} fe={:#04x} hpd={} be={:#010x} en={:#010x} fe_cntl={:#010x} hdmi={:#010x} afmt={:#010x} paquets={:#010x} dp_sec={:#010x}",
            i, lis(SEG2, 0x20b0 + d) & 1, (be >> 16) & 7, (be >> 8) & 0x7f, (be >> 28) & 7,
            be, lis(SEG2, 0x20b0 + d), lis(SEG2, 0x2068 + d), lis(SEG2, 0x2071 + d),
            lis(SEG2, 0x20e6 + d), lis(SEG2, 0x20aa + d), lis(SEG2, 0x212b + d));
    }
}
