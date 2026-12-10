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
use super::moteur::{Evenement, Memoire, Moteur, Zone};
use super::proto::Phase;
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
    Pret,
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

pub(crate) fn lit_firmware(chemin: &str) -> Option<Vec<u8>> {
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

/// Zones DMA du moteur : copie entre les tampons du moteur et la memoire du NIC.
struct ZonesDma {
    libres: Dma,
    etat: Dma,
    tampons: Dma,
    tfd: Dma,
    emplacements: Dma,
    grand: Dma,
}

unsafe impl Send for ZonesDma {}

impl ZonesDma {
    fn zone(&self, z: Zone) -> &Dma {
        match z {
            Zone::Libres => &self.libres, Zone::Etat => &self.etat, Zone::Tampons => &self.tampons,
            Zone::Tfd => &self.tfd, Zone::Emplacements => &self.emplacements, Zone::Grand => &self.grand,
        }
    }
}

impl Memoire for ZonesDma {
    fn vers_carte(&mut self, z: Zone, decalage: usize, donnees: &[u8]) {
        let d = self.zone(z);
        if decalage + donnees.len() <= d.taille {
            unsafe { core::ptr::copy_nonoverlapping(donnees.as_ptr(), d.virt.add(decalage), donnees.len()) };
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    }
    fn depuis_carte(&mut self, z: Zone, decalage: usize, sortie: &mut [u8]) {
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let d = self.zone(z);
        if decalage + sortie.len() <= d.taille {
            for (i, o) in sortie.iter_mut().enumerate() {
                *o = unsafe { core::ptr::read_volatile(d.virt.add(decalage + i)) };
            }
        }
    }
}

/// Moteur actif apres `demarre()` : il reste la pour les commandes, le scan, etc.
pub static MOTEUR: SleepMutex<Option<Moteur<Mmio>>> = SleepMutex::new(None);

/// Fait tourner le moteur (scrutation) jusqu'a la fin de la sequence ou le delai.
pub fn pompe_jusqu_a(fin: impl Fn(&Moteur<Mmio>) -> bool, timo_us: u32) -> bool {
    let mut ecoule = 0u32;
    loop {
        {
            let mut g = MOTEUR.lock();
            let Some(m) = g.as_mut() else { return false };
            if let Evenement::Erreur(_) = m.pompe() { return false; }
            if m.erreur.is_some() { return false; }
            if fin(m) { return true; }
            if ecoule >= timo_us { return false; }
            m.nic.bus.attend_us(1000);
        }
        ecoule += 1000;
    }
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
    let (Some(rx_libres), Some(rx_utilises), Some(rx_etat), Some(tampons), Some(tfd), Some(empl), Some(grand), Some(ci)) = (
        alloue(8 * 512), alloue(4 * 512), alloue(16), alloue(super::moteur::NB_RB * super::moteur::TAILLE_RB),
        alloue(256 * 256), alloue(512 * 256), alloue(4096), alloue(ctxt::TAILLE)) else {
        echec(Etape::MaterielPret, String::from("DMA anneaux"));
        return Etape::MaterielPret;
    };
    total += rx_libres.taille + rx_utilises.taille + rx_etat.taille + tampons.taille + tfd.taille + empl.taille + grand.taille + ci.taille;
    let dma_cmd = super::cmd::Dma { tfd_phys: tfd.phys, emplacements_phys: empl.phys, grand_phys: grand.phys };
    let (phys_tampons, phys_rx_libres, phys_rx_etat, phys_tfd) = (tampons.phys, rx_libres.phys, rx_etat.phys, tfd.phys);
    let image = match ctxt::construit(&ctxt::Adresses {
        hw_rev: nic.hw_rev, rx_libres: phys_rx_libres, rx_utilises: rx_utilises.phys, rx_etat: phys_rx_etat,
        file_commandes: phys_tfd, lmac: &lmac, umac: &umac, paging: &paging,
    }) {
        Ok(i) => i,
        Err(e) => { echec(Etape::MaterielPret, String::from(e)); return Etape::MaterielPret; }
    };
    unsafe { core::ptr::copy_nonoverlapping(image.as_ptr(), ci.virt, image.len()) };
    ETAT.lock().octets_dma = total;
    etape(Etape::DmaAlloue, &alloc::format!("octets={} sections={}+{}+{}", total, lmac.len(), umac.len(), paging.len()));

    // Interruptions masquees ; le moteur scrute CSR_INT.
    nic.bus.ecrit32(CSR_INT, !0);
    nic.bus.ecrit32(CSR_INT_MASK, 0);
    nic.bus.ecrit32(CSR_UCODE_DRV_GP1_CLR, CSR_UCODE_SW_BIT_RFKILL);
    nic.bus.ecrit32(CSR_UCODE_DRV_GP1_CLR, CSR_UCODE_DRV_GP1_BIT_CMD_BLOCKED);
    let phy_cfg = fw.phy_sku;
    let mut moteur = Moteur::new(nic, dma_cmd, phys_tampons, false, fw.calib[0], phy_cfg, true);
    let ver = |g: u8, c: u8, defaut: u8| fw.versions_commandes.iter().find(|v| v.groupe == g && v.commande == c).map_or(defaut, |v| v.version_commande);
    moteur.version_scan_cfg = ver(1, 0x0c, 5);
    moteur.version_scan_req = ver(1, 0x0d, 15);
    moteur.memoire = Some(alloc::boxed::Box::new(ZonesDma { libres: rx_libres, etat: rx_etat, tampons, tfd, emplacements: empl, grand }));
    core::mem::forget(rx_utilises);
    let lancement = moteur.lance(ci.phys);
    *MOTEUR.lock() = Some(moteur);
    if let Err(e) = lancement {
        echec(Etape::DmaAlloue, alloc::format!("lancement : {:?}", e));
        return Etape::DmaAlloue;
    }
    etape(Etape::FirmwareLance, "context info remis a la carte");
    // Les blocs DMA (firmware, anneaux) restent alloues : le firmware tourne.
    core::mem::forget(blocs);
    // ALIVE, puis INIT_EXTENDED_CFG / INIT_COMPLETE / configuration, par scrutation.
    if !pompe_jusqu_a(|m| m.seq.phase >= Phase::ConfigEnvoyee || m.seq.phase == Phase::InitEnvoyee, 2_000_000) {
        let raison = MOTEUR.lock().as_ref().and_then(|m| m.erreur.clone()).unwrap_or_else(|| String::from("ALIVE non recu (delai)"));
        echec(Etape::FirmwareLance, raison);
        return Etape::FirmwareLance;
    }
    etape(Etape::Alive, "le firmware a repondu (ALIVE)");
    if pompe_jusqu_a(|m| m.seq.phase == Phase::Pret && m.config_complete, 4_000_000) {
        if let Some(m) = MOTEUR.lock().as_mut() { m.demande_nvm(); }
        if pompe_jusqu_a(|m| m.mac.is_some(), 1_000_000) {
            let g = MOTEUR.lock();
            let m = g.as_ref().unwrap();
            let a = m.mac.unwrap();
            etape(Etape::Pret, &alloc::format!("mac={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", a[0], a[1], a[2], a[3], a[4], a[5]));
            return Etape::Pret;
        }
        let raison = MOTEUR.lock().as_ref().and_then(|m| m.erreur.clone()).unwrap_or_else(|| String::from("NVM_GET_INFO sans reponse (delai)"));
        echec(Etape::Alive, raison);
        return Etape::Alive;
    }
    let raison = MOTEUR.lock().as_ref().and_then(|m| m.erreur.clone()).unwrap_or_else(|| String::from("configuration non acceptee (delai)"));
    echec(Etape::Alive, raison);
    Etape::Alive
}

/// Balayage des reseaux (passif, ou sonde dirigee si `ssid` n'est pas vide). Les trames de gestion
/// recues sont decodees par `net::wifi::trame` ; un meme point d'acces n'apparait qu'une fois.
pub fn scanne(ssid: &[u8]) -> Result<Vec<crate::net::wifi::trame::Reseau>, String> {
    {
        let mut g = MOTEUR.lock();
        let m = g.as_mut().ok_or_else(|| String::from("pilote non demarre : `wifi demarre` d'abord"))?;
        m.lance_scan(ssid).map_err(String::from)?;
    }
    let fini = pompe_jusqu_a(|m| !m.scan_en_cours, 25_000_000);
    let mut g = MOTEUR.lock();
    let m = g.as_mut().ok_or_else(|| String::from("pilote perdu"))?;
    if !fini {
        return Err(alloc::format!("balayage sans fin de notification apres 25 s ({} trames deja recues)", m.balises.len()));
    }
    let mut liste = Vec::new();
    for (trame, rssi, _canal) in m.balises.iter() {
        if let Some(r) = crate::net::wifi::trame::decode_balise(trame, *rssi) {
            crate::net::wifi::trame::fusionne(&mut liste, r);
        }
    }
    if let Some(f) = m.scan_fini {
        if f.statut != 0 {
            crate::serial_println!("BOUCHAUD_IWX scan statut={} reseaux={}", f.statut, liste.len());
        }
    }
    Ok(liste)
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
