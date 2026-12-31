// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Liaison noyau ; sequence derivee d'OpenBSD if_iwx.c (ISC) : voir THIRD_PARTY_LICENSES/.
//! Liaison noyau du pilote iwx (AX200, AX201) : PCI, MMIO, DMA, firmware depuis le
//! VFS, et sequence de demarrage JUSQU'A « ALIVE » (BOUCHAUD_IWX_PILOTE_V1).
//!
//! Chaque etape est journalisee (`BOUCHAUD_IWX etape=... statut=...`) et
//! gardee dans `ETAT`, lisible par la commande `wifi` : c'est le diagnostic que
//! le Physical Lab lit pour dire jusqu'ou le pilote est alle sur la machine.
//!
//! Le noyau reveille la carte, lui donne sa memoire et son firmware ; `wifid` lui parle
//! ensuite (`service`).

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::anneaux::{Anneaux, Memoire, Zone, NB_RB, TAILLE_RB};
use super::fw::Firmware;
use super::hw::{Bus, Nic};
use super::protocole::{vers, Demarrage, Reseau, TIC_MS, TRAME_MAX};
use super::regs::*;
use super::service::{raison, Poste, PROGRAMME, TOMBE};
use super::{carte, ctxt};
use crate::kernel::service_confine::Service;
use crate::kernel::{task, timer};
use crate::arch::x86_64::pci::{self, Bar};
use crate::kernel::memory;
use crate::kernel::sync::SleepMutex;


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
        // Une milliseconde ou plus se dort : une tache du noyau n'est pas
        // preemptee, et le bureau patienterait derriere elle sur ce coeur.
        if us >= 1000 {
            return crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(us.div_ceil(1000) as u64));
        }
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

/// Une carte que ce pilote conduit est-elle presente ?
pub fn present() -> Option<pci::PciDevice> {
    let mut trouve = None;
    pci::parcours(&mut |d| {
        if carte::connue(d.vendor, d.device) {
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
    tx_tfd: Dma,
    tx_cmds: Dma,
    tx_donnees: Dma,
    tx_bc: Dma,
}

unsafe impl Send for ZonesDma {}

impl ZonesDma {
    fn zone(&self, z: Zone) -> &Dma {
        match z {
            Zone::Libres => &self.libres, Zone::Etat => &self.etat, Zone::Tampons => &self.tampons,
            Zone::Tfd => &self.tfd, Zone::Emplacements => &self.emplacements, Zone::Grand => &self.grand,
            Zone::TxTfd => &self.tx_tfd, Zone::TxCmds => &self.tx_cmds, Zone::TxDonnees => &self.tx_donnees, Zone::TxBc => &self.tx_bc,
        }
    }
}

impl Memoire for ZonesDma {
    fn vers_carte(&mut self, z: Zone, decalage: usize, donnees: &[u8]) {
        let d = self.zone(z);
        if decalage + donnees.len() <= d.taille {
            unsafe { core::ptr::copy_nonoverlapping(donnees.as_ptr(), d.virt.add(decalage), donnees.len()) };
        }
        core::sync::atomic::fence(Ordering::SeqCst);
    }
    fn depuis_carte(&mut self, z: Zone, decalage: usize, sortie: &mut [u8]) {
        core::sync::atomic::fence(Ordering::SeqCst);
        let d = self.zone(z);
        if decalage + sortie.len() <= d.taille {
            for (i, o) in sortie.iter_mut().enumerate() {
                *o = unsafe { core::ptr::read_volatile(d.virt.add(decalage + i)) };
            }
        }
    }
}

/// La carte et `wifid`, apres `demarre()`.
static POSTE: SleepMutex<Option<Poste>> = SleepMutex::new(None);
/// Facade pour la pile reseau (BOUCHAUD_IWX_NETIF_V1) : etat lu sans verrou, trames par `wifi_envoie` / `wifi_recoit`.
static WIFI_CONNECTE: AtomicBool = AtomicBool::new(false);
static WIFI_MAC: AtomicU64 = AtomicU64::new(0);

/// La carte tourne : elle peut chercher et rejoindre.
pub fn pret() -> bool { ETAT.try_lock().is_some_and(|e| e.etape == Etape::Pret) }

pub fn wifi_connecte() -> bool { WIFI_CONNECTE.load(Ordering::Acquire) }

pub fn wifi_mac() -> [u8; 6] {
    let v = WIFI_MAC.load(Ordering::Relaxed).to_le_bytes();
    [v[0], v[1], v[2], v[3], v[4], v[5]]
}

/// Emet une trame Ethernet par le Wi-Fi. Rend `false` si la connexion est tombee ou la file pleine.
pub fn wifi_envoie(trame: &[u8]) -> bool {
    let Some(mut g) = POSTE.try_lock() else { return false };
    let Some(p) = g.as_mut().filter(|p| p.reliee) else { return false };
    let parti = trame.len() <= TRAME_MAX && p.service.dit(vers::ETH, &[trame]);
    fait_un_tour(p);
    parti
}

/// Recoit une trame Ethernet : un tour de scrutation, puis la file.
pub fn wifi_recoit(sortie: &mut [u8]) -> Option<usize> {
    let mut g = POSTE.try_lock()?;
    let p = g.as_mut()?;
    fait_un_tour(p);
    let e = p.trames.pop_front()?;
    if e.len() > sortie.len() {
        return None;
    }
    sortie[..e.len()].copy_from_slice(&e);
    Some(e.len())
}

/// Appele chaque seconde par le veilleur de lien. Quand le cable porte le
/// trafic, personne ne lit la radio : sans cela une coupure ne serait ni vue ni
/// reparee, et un renouvellement de cle resterait sans reponse.
pub fn entretien() {
    // Le premier tour porte a `wifid` ce qui attendait, les suivants sa reponse.
    for _ in 0..3 {
        {
            let Some(mut g) = POSTE.try_lock() else { return };
            let Some(p) = g.as_mut() else { return };
            fait_un_tour(p);
            if !crate::drivers::e1000::wifi_porte_le_trafic() { p.trames.clear(); }
            if p.perdu { break; }
        }
        task::sleep_ticks(timer::ms_to_ticks(2).max(1));
    }
    // Pendant un demarrage ou un ordre, c'est lui qui le dit.
    let Some(_seul) = ORDRE.try_lock() else { return };
    if !POSTE.try_lock().is_some_and(|g| g.as_ref().is_some_and(|p| p.perdu)) { return; }
    abandonne();
    crate::drivers::radio_pilotage::wifi_releve(true);
}

/// `wifid` est tombe : la carte, qu'il conduisait, repart de zero.
fn abandonne() {
    crate::serial_println!("BOUCHAUD_WIFID tombe");
    arrete_la_carte();
    echec(Etape::Aucune, String::from(TOMBE));
    ETAT.lock().etape = Etape::Aucune;
}

/// Coupe la liaison comme le ferait une desauthentification (qualification de
/// la reconnexion).
pub fn simule_perte() -> bool { ordre(vers::PERDS, &[], 2_000).is_ok() }

fn fait_un_tour(p: &mut Poste) {
    p.tour();
    if let Some(a) = p.adresse {
        WIFI_MAC.store(u64::from_le_bytes([a[0], a[1], a[2], a[3], a[4], a[5], 0, 0]), Ordering::Relaxed);
    }
    // Perte de liaison : le lien tombe cote pile reseau. La reprise est faite
    // par `radio_pilotage::surveille_la_liaison`, qui relance la radio : le
    // firmware ne repond pas au retrait de la station (physique 2026-12-10).
    if WIFI_CONNECTE.swap(p.reliee, Ordering::AcqRel) && !p.reliee {
        crate::serial_println!("BOUCHAUD_IWX liaison perdue (desauthentification ou erreur)");
    }
}

/// Un ordre a la fois ; l'allumage en est un.
static ORDRE: SleepMutex<()> = SleepMutex::new(());

/// Donne un ordre a `wifid` et sert la carte jusqu'a sa reponse. Entre deux tours on
/// dort, sans le verrou : un balayage dure huit secondes (physique 2026-12-30, un
/// bureau fige 7,7 s).
fn ordre(genre: u8, morceaux: &[&[u8]], max_ms: u64) -> Result<Vec<u8>, String> {
    let _seul = ORDRE.lock();
    {
        let mut g = POSTE.lock();
        let p = g.as_mut().ok_or_else(|| String::from("pilote non demarre : `wifi demarre` d'abord"))?;
        p.resultat = None;
        p.reseaux.clear();
        if !p.service.dit(genre, morceaux) { return Err(String::from(TOMBE)); }
    }
    attend_la_reponse(max_ms)
}

fn attend_la_reponse(max_ms: u64) -> Result<Vec<u8>, String> {
    let debut = timer::monotonic_ms();
    let mut tic = debut;
    loop {
        {
            let mut g = POSTE.lock();
            let p = g.as_mut().ok_or_else(|| String::from("pilote perdu"))?;
            fait_un_tour(p);
            if let Some((reussi, m)) = p.resultat.take() { return if reussi { Ok(m) } else { Err(raison(&m)) }; }
            if p.perdu { return Err(String::from(TOMBE)); }
            let maintenant = timer::monotonic_ms();
            if maintenant - tic >= TIC_MS && p.service.dit(vers::TIC, &[]) { tic = maintenant; }
            if maintenant - debut > max_ms { p.perdu = true; }
        }
        task::sleep_ticks(timer::ms_to_ticks(1).max(1));
    }
}

fn alloue(taille: usize) -> Option<Dma> {
    let (phys, virt) = memory::alloc_dma(taille.max(256))?;
    Some(Dma { phys, virt, taille })
}

/// BOUCHAUD_NOYAU_RELEVE_V1 : les verrous du pilote que tient le fil appelant.
pub fn verrous_a_moi() -> u32 { ETAT.est_a_moi() as u32 + POSTE.est_a_moi() as u32 + ORDRE.est_a_moi() as u32 }
/// # Safety
/// Voir `SleepMutex::rend_abandonne`.
pub unsafe fn rend_verrous() {
    WIFI_CONNECTE.store(false, Ordering::Release);
    ETAT.rend_abandonne();
    POSTE.rend_abandonne();
    ORDRE.rend_abandonne();
}
/// `panic-test wifi` : ce fil tombe en tenant la carte.
pub fn essai_de_releve() {
    if !crate::kernel::releve::essai_du("wifi") { return; }
    let (_poste, _etat) = (POSTE.lock(), ETAT.lock());
    crate::kernel::releve::essai("wifi");
}
/// Fil de demarrage automatique : 0 non cree, 1 cree, 2 execute.
pub static DEMARRAGE_AUTO: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Demarre la carte jusqu'a `Pret`. Rend l'etape atteinte.
pub fn demarre() -> Etape {
    let Some(_seul) = ORDRE.try_lock() else {
        crate::serial_println!("BOUCHAUD_IWX deja occupe");
        return ETAT.lock().etape;
    };
    // L'ancien `wifid` ne doit plus toucher la carte pendant qu'on la reinitialise.
    WIFI_CONNECTE.store(false, Ordering::Release);
    *POSTE.lock() = None;
    demarre_exclusif()
}

/// Eteint la radio.
pub fn eteint() {
    let _seul = ORDRE.lock();
    arrete_la_carte();
    etape(Etape::Aucune, "radio eteinte");
}

/// La carte n'ecrit plus en memoire, puis repart de zero.
fn arrete_la_carte() {
    WIFI_CONNECTE.store(false, Ordering::Release);
    let mut poste = POSTE.lock();
    if let Some(dev) = present() {
        let commande = pci::config_lit32(&dev, 0x04);
        pci::config_ecrit32(&dev, 0x04, commande & 0xffff & !(1 << 2));
        let bar = match pci::bar_decode(&dev, 0) {
            Bar::Memoire32 { adresse, .. } => adresse as u64,
            Bar::Memoire64 { adresse, .. } => adresse,
            _ => 0,
        };
        if let Some(base) = (bar != 0).then(|| memory::mappe_mmio(bar, 0x2000).ok()).flatten() {
            Nic::new(Mmio { base }).reset_logiciel();
        }
    }
    *poste = None;
}

fn demarre_exclusif() -> Etape {
    ETAT.lock().echec = None;
    let Some(dev) = present() else {
        echec(Etape::Aucune, String::from("aucune carte Intel AX200 ou AX201 sur le bus PCI"));
        return Etape::Aucune;
    };
    etape(Etape::Detecte, &alloc::format!("pci={:02x}:{:02x}.{} produit={:04x}", dev.bus, dev.slot, dev.func, dev.device));
    pci::enable_bus_master(&dev);
    // Comme OpenBSD : RETRY_TIMEOUT (octet 0x41) a zero, pour que les reprises
    // PCI ne genent pas les etats C3 ; ligne INTx coupee, le moteur scrute.
    let retry = pci::config_lit32(&dev, 0x40);
    pci::config_ecrit32(&dev, 0x40, retry & !0xff00);
    let commande = pci::config_lit32(&dev, 0x04);
    pci::config_ecrit32(&dev, 0x04, (commande & 0xffff) | (1 << 10));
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
    let (rev, rf) = (nic.bus.lit32(CSR_HW_REV), nic.bus.lit32(CSR_HW_RF_ID));
    let Some(puce) = carte::identifie(dev.device, rev, rf) else {
        echec(Etape::BarMappe, alloc::format!("puce inconnue : hw_rev={:#x} rf_id={:#x}", rev, rf));
        return Etape::BarMappe;
    };
    crate::serial_println!("BOUCHAUD_IWX carte={} integree={} rf_id={:#x}", puce.nom, puce.integree.is_some() as u8, rf);
    nic.integree = puce.integree;
    let Some(octets) = lit_firmware(puce.firmware) else {
        echec(Etape::BarMappe, alloc::format!("firmware absent : {}", puce.firmware));
        return Etape::BarMappe;
    };
    let fw = match Firmware::analyse(octets) {
        Ok(f) => f,
        Err(e) => {
            echec(Etape::BarMappe, alloc::format!("firmware invalide : {:?}", e));
            return Etape::BarMappe;
        }
    };
    // `wifid` avant de reveiller la carte : sans lui, personne ne lui parlerait.
    let service = match Service::lance(PROGRAMME, "Wi-Fi") {
        Ok(s) => s,
        Err(e) => {
            echec(Etape::BarMappe, e);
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
    let (Some(tx_tfd), Some(tx_cmds), Some(tx_donnees), Some(tx_bc)) = (
        alloue(super::tx::NB_TFD * super::tx::TAILLE_TFD), alloue(super::tx::NB_TFD * super::tx::TAILLE_CMD),
        alloue(super::tx::NB_TFD * super::tx::TAILLE_DONNEES), alloue(super::tx::TAILLE_BC)) else {
        echec(Etape::MaterielPret, String::from("DMA emission"));
        return Etape::MaterielPret;
    };
    let dma_tx = super::tx::DmaTx { tfd_phys: tx_tfd.phys, cmds_phys: tx_cmds.phys, donnees_phys: tx_donnees.phys, bc_phys: tx_bc.phys };
    let (Some(rx_libres), Some(rx_utilises), Some(rx_etat), Some(tampons), Some(tfd), Some(empl), Some(grand), Some(ci)) = (
        alloue(8 * 512), alloue(4 * 512), alloue(16), alloue(NB_RB * TAILLE_RB),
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
    let ver = |g: u8, c: u8, defaut: u8| fw.versions_commandes.iter().find(|v| v.groupe == g && v.commande == c).map_or(defaut, |v| v.version_commande);
    let demarrage = Demarrage {
        dqa: fw.capa_active(12), // IWX_UCODE_TLV_CAPA_DQA_SUPPORT
        scan_cfg: ver(1, 0x0c, 5),
        scan_req: ver(1, 0x0d, 15),
        tx: fw.versions_commandes.iter().find(|v| v.groupe == 1 && v.commande == 0x1c).map_or(7, |v| v.version_notif.max(v.version_commande)),
        soc: carte::soc(puce.integree),
    };
    let mut anneaux = Anneaux::new(nic, dma_cmd, phys_tampons);
    anneaux.tables_erreurs = (fw.umac_erreurs, fw.lmac_erreurs);
    anneaux.reserve_tx(dma_tx);
    anneaux.memoire = Some(alloc::boxed::Box::new(ZonesDma { libres: rx_libres, etat: rx_etat, tampons, tfd, emplacements: empl, grand, tx_tfd, tx_cmds, tx_donnees, tx_bc }));
    core::mem::forget(rx_utilises);
    // Les blocs DMA (firmware, anneaux) restent alloues : le firmware tourne.
    core::mem::forget(blocs);
    let lancement = {
        let mut g = POSTE.lock();
        let p = g.insert(Poste::new(service, anneaux));
        p.service.dit(vers::DEMARRE, &[&demarrage.octets()]);
        p.carte.lance(ci.phys)
    };
    if let Err(e) = lancement {
        echec(Etape::DmaAlloue, alloc::format!("lancement : {:?}", e));
        return Etape::DmaAlloue;
    }
    etape(Etape::FirmwareLance, "context info remis a la carte");
    // ALIVE, puis INIT_EXTENDED_CFG / INIT_COMPLETE / configuration, par scrutation.
    let issue = attend_la_reponse(10_000);
    let (alive, rapport) = match POSTE.lock().as_mut() {
        Some(p) => (p.alive, if issue.is_err() { p.carte.rapport_erreur_fw() + &p.carte.diagnostic() } else { String::new() }),
        None => (false, String::new()),
    };
    if alive { etape(Etape::Alive, "le firmware a repondu (ALIVE)"); }
    match issue {
        Ok(_) => {
            let a = wifi_mac();
            etape(Etape::Pret, &alloc::format!("mac={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", a[0], a[1], a[2], a[3], a[4], a[5]));
            Etape::Pret
        }
        Err(raison) => {
            crate::serial_println!("BOUCHAUD_IWX_FW_ERREUR\n{}", rapport);
            let atteinte = if alive { Etape::Alive } else { Etape::FirmwareLance };
            echec(atteinte, raison);
            // Le garder ferait passer un demarrage manque pour une panne en marche.
            arrete_la_carte();
            atteinte
        }
    }
}

/// Balayage des reseaux (passif, ou sonde dirigee si `ssid` n'est pas vide).
pub fn scanne(ssid: &[u8]) -> Result<Vec<Reseau>, String> {
    ordre(vers::BALAIE, &[ssid], 30_000)?;
    Ok(POSTE.lock().as_mut().map(|p| core::mem::take(&mut p.reseaux)).unwrap_or_default())
}

/// La cle WPA2 d'un mot de passe, calculee par `wifid`.
pub fn derive(ssid: &[u8], mot_de_passe: &[u8]) -> Result<[u8; 32], String> {
    ordre(vers::DERIVE, &[&[ssid.len().min(32) as u8], &ssid[..ssid.len().min(32)], mot_de_passe], 10_000)?
        .try_into().map_err(|_| String::from(TOMBE))
}

/// Rejoint un reseau : WPA2 si `pmk`, ouvert sinon.
pub fn connecte_pmk(ssid: &[u8], pmk: Option<[u8; 32]>) -> Result<String, String> {
    let hasard = crate::net::security::tls::rng::random32();
    let cle = pmk.unwrap_or_default();
    ordre(vers::CONNECTE, &[&hasard, &[pmk.is_some() as u8], &cle, ssid], 45_000).map(|m| raison(&m))
}

/// Lit et analyse le firmware depuis le VFS, SANS toucher au materiel : verifiable
/// sous QEMU, ou aucune de ces cartes n'existe (celui de l'AX200, alors).
pub fn verifie_firmware() -> Result<String, String> {
    let ax200 = carte::identifie(carte::AX200, 0, 0).map_or("", |c| c.firmware);
    let octets = lit_firmware(ax200).ok_or_else(|| alloc::format!("firmware absent : {}", ax200))?;
    let taille = octets.len();
    let fw = Firmware::analyse(octets).map_err(|e| alloc::format!("firmware invalide : {:?}", e))?;
    let d = ctxt::sections_regulieres(&fw);
    Ok(alloc::format!(
        "firmware ok : {} octets, version {}.{}.{}, sections lmac={} umac={} paging={}, canaux_scan={}, commandes={}",
        taille, fw.version.0, fw.version.1, fw.version.2, d.lmac.len(), d.umac.len(), d.paging.len(),
        fw.canaux_scan, fw.versions_commandes.len()
    ))
}

/// Etat en un mot pour le centre de controle : jamais optimiste.
pub fn etat_court() -> &'static str {
    if wifi_connecte() {
        return "connect\u{e9}";
    }
    match ETAT.try_lock() {
        None => "en cours",
        Some(e) => match e.etape {
            Etape::Pret => "pr\u{ea}t, non connect\u{e9}",
            Etape::Aucune if e.echec.is_some() => "carte absente ou en \u{e9}chec",
            Etape::Aucune => "non d\u{e9}marr\u{e9} (wifi demarre)",
            _ if e.echec.is_some() => "\u{e9}chec au d\u{e9}marrage",
            _ => "d\u{e9}marrage",
        },
    }
}

/// Resume pour `wifi etat`.
pub fn resume() -> String {
    let mut s = {
        let e = ETAT.lock();
        alloc::format!(
            "systeme={} demarrage_auto={}\netape={:?} hw_rev={:#x} firmware={}.{}.{} sections={} dma={} Kio{}",
            option_env!("BOUCHAUD_BUILD_COMMIT").unwrap_or("inconnu"),
            match DEMARRAGE_AUTO.load(core::sync::atomic::Ordering::Relaxed) { 0 => "fil non cree", 1 => "fil cree, jamais execute", _ => "execute" },
            e.etape, e.hw_rev, e.version_fw.0, e.version_fw.1, e.version_fw.2, e.sections, e.octets_dma / 1024,
            match &e.echec { Some(r) => alloc::format!(" ECHEC={}", r), None => String::new() }
        )
    };
    // `try_lock` : `wifi etat` doit repondre meme pendant un demarrage ou un scan.
    if let Some(p) = POSTE.try_lock().as_mut().and_then(|g| g.as_mut()) {
        s.push_str(&alloc::format!("\nwifid : pid={}\n", p.service.pid));
        s.push_str(&p.carte.diagnostic());
    }
    s
}
