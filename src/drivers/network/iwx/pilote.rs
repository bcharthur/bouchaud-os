// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Liaison noyau ; sequence derivee d'OpenBSD if_iwx.c (ISC) : voir THIRD_PARTY_LICENSES/.
//! Liaison noyau du pilote iwx (AX200) : PCI, MMIO, DMA, firmware depuis le
//! VFS, et sequence de demarrage JUSQU'A « ALIVE » (BOUCHAUD_IWX_PILOTE_V1).
//!
//! Chaque etape est journalisee (`BOUCHAUD_IWX etape=... statut=...`) et
//! gardee dans `ETAT`, lisible par la commande `wifi` : c'est le diagnostic que
//! le Physical Lab lit pour dire jusqu'ou le pilote est alle sur la machine.
//!
//! NIVEAU DE PREUVE : compile ; couches pures testees sur l'hote contre un NIC
//! simule et contre le vrai firmware. AUCUNE execution sur materiel reel.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

use super::ctxt;
use super::fw::Firmware;
use super::hw::{Bus, ErreurHw, Nic};
use super::regs::*;
use crate::arch::x86_64::pci::{self, Bar};
use crate::kernel::memory;
use crate::kernel::sync::SleepMutex;

pub const VENDEUR_INTEL: u16 = 0x8086;
pub const PERIPHERIQUE_AX200: u16 = 0x2723;
pub const CHEMIN_FIRMWARE: &str = "/lib/firmware/iwlwifi-cc-a0-77.ucode";

/// Acces MMIO au BAR0.
pub struct Mmio {
    base: *mut u8,
}

unsafe impl Send for Mmio {}

impl Bus for Mmio {
    fn lit32(&mut self, o: u32) -> u32 {
        unsafe { read_volatile(self.base.add(o as usize) as *const u32) }
    }
    fn ecrit32(&mut self, o: u32, v: u32) {
        unsafe { write_volatile(self.base.add(o as usize) as *mut u32, v) }
    }
    fn ecrit8(&mut self, o: u32, v: u8) {
        unsafe { write_volatile(self.base.add(o as usize), v) }
    }
    fn attend_us(&mut self, us: u32) {
        let fin = crate::kernel::timer::monotonic_ns() + us as u64 * 1000;
        while crate::kernel::timer::monotonic_ns() < fin {
            core::hint::spin_loop();
        }
    }
}

/// Etape atteinte, de la plus basse a la plus haute.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Etape {
    Aucune,
    Detecte,
    BarMappe,
    MaterielPret,
    FirmwareLu,
    DmaAlloue,
    FirmwareLance,
    Alive,
}

pub struct Etat {
    pub etape: Etape,
    pub echec: Option<String>,
    pub hw_rev: u32,
    pub version_fw: (u8, u8, u8),
    pub sections: usize,
    pub octets_dma: usize,
}

static ETAT: SleepMutex<Etat> = SleepMutex::new(Etat {
    etape: Etape::Aucune, echec: None, hw_rev: 0, version_fw: (0, 0, 0), sections: 0, octets_dma: 0,
});

fn etape(e: Etape, detail: &str) {
    ETAT.lock().etape = e;
    crate::serial_println!("BOUCHAUD_IWX etape={:?} statut=ok {}", e, detail);
}

fn echec(e: Etape, raison: String) {
    crate::serial_println!("BOUCHAUD_IWX etape={:?} statut=ECHEC raison={}", e, raison);
    ETAT.lock().echec = Some(raison);
}

/// L'AX200 est-il present ?
pub fn present() -> Option<pci::PciDevice> {
    let mut trouve = None;
    pci::parcours(&mut |d| {
        if d.vendor == VENDEUR_INTEL && d.device == PERIPHERIQUE_AX200 {
            trouve = Some(*d);
            return false;
        }
        true
    });
    trouve
}

fn lit_firmware(chemin: &str) -> Option<Vec<u8>> {
    // Le garde du RAMFS n'est JAMAIS tenu pendant un appel a `backing` (garde
    // `verifie-verrou-vfs.py`) : on releve le noeud, on rend le garde, puis on lit.
    let (idx, contenu) = {
        let fs = crate::fs::ramfs::fs();
        let idx = fs.resolve(chemin, 0)?;
        (idx, fs.nodes[idx].content.clone())
    };
    if crate::fs::backing::is_disk_backed(idx) || crate::fs::backing::is_memory_backed(idx) {
        let n = crate::fs::backing::logical_len(idx);
        let mut v = alloc::vec![0u8; n];
        let lus = crate::fs::backing::read_at(idx, 0, &mut v);
        v.truncate(lus);
        Some(v)
    } else {
        Some(contenu)
    }
}

struct Dma {
    phys: u64,
    virt: *mut u8,
    taille: usize,
}

fn alloue(taille: usize) -> Option<Dma> {
    let (phys, virt) = memory::alloc_dma(taille.max(256))?;
    Some(Dma { phys, virt, taille })
}

/// Demarre l'AX200 jusqu'a ALIVE. Rend l'etape atteinte.
pub fn demarre() -> Etape {
    ETAT.lock().echec = None;
    let Some(dev) = present() else {
        echec(Etape::Aucune, String::from("aucun AX200 (8086:2723) sur le bus PCI"));
        return Etape::Aucune;
    };
    etape(Etape::Detecte, &alloc::format!("pci={:02x}:{:02x}.{}", dev.bus, dev.slot, dev.func));
    pci::enable_bus_master(&dev);
    let bar = match pci::bar_decode(&dev, 0) {
        Bar::Memoire32 { adresse, .. } => adresse as u64,
        Bar::Memoire64 { adresse, .. } => adresse,
        _ => {
            echec(Etape::Detecte, String::from("BAR0 non memoire"));
            return Etape::Detecte;
        }
    };
    let base = match memory::mappe_mmio(bar, 0x2000) {
        Ok(p) => p,
        Err(e) => {
            echec(Etape::Detecte, alloc::format!("mappe_mmio: {}", e));
            return Etape::Detecte;
        }
    };
    etape(Etape::BarMappe, &alloc::format!("bar0={:#x}", bar));
    let mut nic = Nic::new(Mmio { base });

    // Firmware d'abord : on ne reveille pas la carte pour rien.
    let Some(octets) = lit_firmware(CHEMIN_FIRMWARE) else {
        echec(Etape::BarMappe, alloc::format!("firmware absent : {}", CHEMIN_FIRMWARE));
        return Etape::BarMappe;
    };
    let fw = match Firmware::analyse(octets) {
        Ok(f) => f,
        Err(e) => {
            echec(Etape::BarMappe, alloc::format!("firmware invalide : {:?}", e));
            return Etape::BarMappe;
        }
    };
    nic.phy_cfg = fw.phy_sku;
    {
        let mut e = ETAT.lock();
        e.version_fw = fw.version;
        e.sections = fw.sections[0].len();
    }
    etape(Etape::FirmwareLu, &alloc::format!("version={}.{}.{} sections={}", fw.version.0, fw.version.1, fw.version.2, fw.sections[0].len()));

    if let Err(e) = nic.demarre() {
        echec(Etape::FirmwareLu, alloc::format!("demarrage materiel : {:?}", e));
        return Etape::FirmwareLu;
    }
    ETAT.lock().hw_rev = nic.hw_rev;
    etape(Etape::MaterielPret, &alloc::format!("hw_rev={:#x}", nic.hw_rev));
    if let Err(e) = nic.nic_init() {
        echec(Etape::MaterielPret, alloc::format!("nic_init : {:?}", e));
        return Etape::MaterielPret;
    }

    // DMA : context info, anneau RX (libres 8 o x 512, utilises 4 o x 512, etat 16 o),
    // file de commandes (TFD 128 o x 256) et une copie DMA de chaque section.
    let dec = ctxt::sections_regulieres(&fw);
    let mut total = 0usize;
    let mut blocs: Vec<Dma> = Vec::new();
    let mut copie = |s: &super::fw::Section, total: &mut usize| -> Option<u64> {
        let b = alloue(s.longueur)?;
        unsafe { core::ptr::copy_nonoverlapping(fw.octets(s).as_ptr(), b.virt, s.longueur) };
        *total += b.taille;
        let p = b.phys;
        blocs.push(b);
        Some(p)
    };
    let mut lmac = Vec::new();
    let mut umac = Vec::new();
    let mut paging = Vec::new();
    for s in &dec.lmac { match copie(s, &mut total) { Some(p) => lmac.push(p), None => { echec(Etape::MaterielPret, String::from("DMA lmac")); return Etape::MaterielPret; } } }
    for s in &dec.umac { match copie(s, &mut total) { Some(p) => umac.push(p), None => { echec(Etape::MaterielPret, String::from("DMA umac")); return Etape::MaterielPret; } } }
    for s in &dec.paging { match copie(s, &mut total) { Some(p) => paging.push(p), None => { echec(Etape::MaterielPret, String::from("DMA paging")); return Etape::MaterielPret; } } }
    let (Some(rx_libres), Some(rx_utilises), Some(rx_etat), Some(cmd), Some(ci)) = (
        alloue(8 * 512), alloue(4 * 512), alloue(16), alloue(128 * 256), alloue(ctxt::TAILLE)) else {
        echec(Etape::MaterielPret, String::from("DMA anneaux"));
        return Etape::MaterielPret;
    };
    total += rx_libres.taille + rx_utilises.taille + rx_etat.taille + cmd.taille + ci.taille;
    let image = match ctxt::construit(&ctxt::Adresses {
        hw_rev: nic.hw_rev, rx_libres: rx_libres.phys, rx_utilises: rx_utilises.phys, rx_etat: rx_etat.phys,
        file_commandes: cmd.phys, lmac: &lmac, umac: &umac, paging: &paging,
    }) {
        Ok(i) => i,
        Err(e) => { echec(Etape::MaterielPret, String::from(e)); return Etape::MaterielPret; }
    };
    unsafe { core::ptr::copy_nonoverlapping(image.as_ptr(), ci.virt, image.len()) };
    ETAT.lock().octets_dma = total;
    etape(Etape::DmaAlloue, &alloc::format!("octets={} sections={}+{}+{}", total, lmac.len(), umac.len(), paging.len()));

    // Interruptions masquees, puis lancement et attente d'ALIVE par scrutation.
    nic.bus.ecrit32(CSR_INT, !0);
    nic.bus.ecrit32(CSR_INT_MASK, 0);
    nic.bus.ecrit32(CSR_UCODE_DRV_GP1_CLR, CSR_UCODE_SW_BIT_RFKILL);
    nic.bus.ecrit32(CSR_UCODE_DRV_GP1_CLR, CSR_UCODE_DRV_GP1_BIT_CMD_BLOCKED);
    nic.bus.ecrit32(CSR_INT, !0);
    if let Err(e) = nic.lance_firmware(ci.phys) {
        echec(Etape::DmaAlloue, alloc::format!("lancement : {:?}", e));
        return Etape::DmaAlloue;
    }
    etape(Etape::FirmwareLance, "context info remis a la carte");
    match nic.attend_alive(1_000_000) {
        Ok(()) => {
            etape(Etape::Alive, "le firmware a repondu");
            // Les blocs DMA (firmware, anneaux) restent alloues : le firmware tourne.
            core::mem::forget(blocs);
            Etape::Alive
        }
        Err(ErreurHw::ErreurFirmware { csr_int }) => {
            echec(Etape::FirmwareLance, alloc::format!("erreur firmware csr_int={:#x}", csr_int));
            Etape::FirmwareLance
        }
        Err(e) => {
            echec(Etape::FirmwareLance, alloc::format!("{:?}", e));
            Etape::FirmwareLance
        }
    }
}

/// Lit et analyse le firmware depuis le VFS, SANS toucher au materiel : verifiable
/// sous QEMU, ou aucun AX200 n'existe.
pub fn verifie_firmware() -> Result<String, String> {
    let octets = lit_firmware(CHEMIN_FIRMWARE)
        .ok_or_else(|| alloc::format!("firmware absent : {}", CHEMIN_FIRMWARE))?;
    let taille = octets.len();
    let fw = Firmware::analyse(octets).map_err(|e| alloc::format!("firmware invalide : {:?}", e))?;
    let d = ctxt::sections_regulieres(&fw);
    Ok(alloc::format!(
        "firmware ok : {} octets, version {}.{}.{}, sections lmac={} umac={} paging={}, canaux_scan={}, commandes={}",
        taille, fw.version.0, fw.version.1, fw.version.2, d.lmac.len(), d.umac.len(), d.paging.len(),
        fw.canaux_scan, fw.versions_commandes.len()
    ))
}

/// Resume pour `wifi etat`.
pub fn resume() -> String {
    let e = ETAT.lock();
    alloc::format!(
        "etape={:?} hw_rev={:#x} firmware={}.{}.{} sections={} dma={} Kio{}",
        e.etape, e.hw_rev, e.version_fw.0, e.version_fw.1, e.version_fw.2, e.sections, e.octets_dma / 1024,
        match &e.echec { Some(r) => alloc::format!(" ECHEC={}", r), None => String::new() }
    )
}
