// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Liaison noyau ; sequence derivee d'OpenBSD if_iwx.c (ISC) : voir THIRD_PARTY_LICENSES/.
//! Liaison noyau du pilote iwx (AX200, AX201) : PCI, MMIO, DMA, firmware depuis le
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

use super::{carte, ctxt};
use super::fw::Firmware;
use super::hw::{Bus, ErreurHw, Nic};
use super::moteur::{Evenement, Memoire, Moteur, Zone};
use super::proto::Phase;
use super::regs::*;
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
/// Facade pour la pile reseau (BOUCHAUD_IWX_NETIF_V1) : etat lu sans verrou, trames par `envoie_eth` / `rx_eth`.
pub static WIFI_CONNECTE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static WIFI_MAC: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// La carte tourne : elle peut chercher et rejoindre.
pub fn pret() -> bool { ETAT.try_lock().is_some_and(|e| e.etape == Etape::Pret) }

pub fn wifi_connecte() -> bool { WIFI_CONNECTE.load(core::sync::atomic::Ordering::Acquire) }

pub fn wifi_mac() -> [u8; 6] {
    let v = WIFI_MAC.load(core::sync::atomic::Ordering::Relaxed).to_le_bytes();
    [v[0], v[1], v[2], v[3], v[4], v[5]]
}

/// Emet une trame Ethernet par le Wi-Fi. Rend `false` si la connexion est tombee ou la file pleine.
pub fn wifi_envoie(trame: &[u8]) -> bool {
    let Some(mut g) = MOTEUR.try_lock() else { return false };
    let Some(m) = g.as_mut() else { return false };
    m.envoie_eth(trame).is_ok()
}

/// Recoit une trame Ethernet : un tour de scrutation du NIC (anneau RX, acquittements TX), puis la file.
pub fn wifi_recoit(sortie: &mut [u8]) -> Option<usize> {
    let mut g = MOTEUR.try_lock()?;
    let m = g.as_mut()?;
    suit_la_liaison(m);
    let e = m.rx_eth.pop_front()?;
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
    let Some(mut g) = MOTEUR.try_lock() else { return };
    let Some(m) = g.as_mut() else { return };
    suit_la_liaison(m);
    if !crate::drivers::e1000::wifi_porte_le_trafic() {
        m.rx_eth.clear();
    }
}

/// Coupe la liaison comme le ferait une desauthentification (qualification de
/// la reconnexion).
pub fn simule_perte() -> bool {
    MOTEUR.lock().as_mut().is_some_and(|m| m.simule_perte())
}

fn suit_la_liaison(m: &mut Moteur<Mmio>) {
    m.pompe();
    if m.connecte && m.erreur.is_some() {
        m.connecte = false;
    }
    // Perte de liaison : le lien tombe cote pile reseau. La reprise est faite
    // par `radio_pilotage::surveille_la_liaison`, qui relance la radio : le
    // firmware ne repond pas au retrait de la station (physique 2026-12-10).
    if !m.connecte && WIFI_CONNECTE.swap(false, core::sync::atomic::Ordering::AcqRel) {
        crate::serial_println!("BOUCHAUD_IWX liaison perdue (desauthentification ou erreur)");
    }
    if m.connecte && !WIFI_CONNECTE.load(core::sync::atomic::Ordering::Relaxed) {
        WIFI_CONNECTE.store(true, core::sync::atomic::Ordering::Release);
    }
}

pub static MOTEUR: SleepMutex<Option<Moteur<Mmio>>> = SleepMutex::new(None);

/// Fait tourner le moteur (scrutation) jusqu'a la fin de la sequence ou le delai.
pub fn pompe_jusqu_a(fin: impl Fn(&Moteur<Mmio>) -> bool, timo_us: u32) -> bool {
    let limite = crate::kernel::timer::monotonic_ns() + timo_us as u64 * 1000;
    loop {
        {
            let mut g = MOTEUR.lock();
            let Some(m) = g.as_mut() else { return false };
            if let Evenement::Erreur(_) = m.pompe() { return false; }
            if m.erreur.is_some() { return false; }
            if fin(m) { return true; }
            if crate::kernel::timer::monotonic_ns() >= limite { return false; }
        }
        // Dormir, et sans le verrou : un balayage dure huit secondes. Tourner
        // ici figeait le bureau quand il partageait ce coeur (physique
        // 2026-12-30, attente de 7,7 s).
        crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(1));
    }
}

fn alloue(taille: usize) -> Option<Dma> {
    let (phys, virt) = memory::alloc_dma(taille.max(256))?;
    Some(Dma { phys, virt, taille })
}

/// Un seul demarrage a la fois : le fil du boot et la commande `wifi demarre`
/// ne doivent pas programmer la carte en meme temps.
static DEMARRAGE_EN_COURS: SleepMutex<()> = SleepMutex::new(());

/// BOUCHAUD_NOYAU_RELEVE_V1 : les verrous du pilote que tient le fil appelant.
pub fn verrous_a_moi() -> u32 { ETAT.est_a_moi() as u32 + MOTEUR.est_a_moi() as u32 + DEMARRAGE_EN_COURS.est_a_moi() as u32 }
/// # Safety
/// Voir `SleepMutex::rend_abandonne`.
pub unsafe fn rend_verrous() {
    WIFI_CONNECTE.store(false, core::sync::atomic::Ordering::Release);
    ETAT.rend_abandonne();
    MOTEUR.rend_abandonne();
    DEMARRAGE_EN_COURS.rend_abandonne();
}
/// `panic-test wifi` : ce fil tombe en tenant la carte.
pub fn essai_de_releve() {
    if !crate::kernel::releve::essai_du("wifi") { return; }
    let (_moteur, _etat) = (MOTEUR.lock(), ETAT.lock());
    crate::kernel::releve::essai("wifi");
}
/// Fil de demarrage automatique : 0 non cree, 1 cree, 2 execute.
pub static DEMARRAGE_AUTO: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Demarre la carte jusqu'a `Pret`. Rend l'etape atteinte.
pub fn demarre() -> Etape {
    use core::sync::atomic::Ordering;
    let Some(_seul) = DEMARRAGE_EN_COURS.try_lock() else {
        crate::serial_println!("BOUCHAUD_IWX demarrage deja en cours");
        return ETAT.lock().etape;
    };
    // L'ancien moteur ne doit plus toucher la carte pendant qu'on la reinitialise.
    WIFI_CONNECTE.store(false, Ordering::Release);
    *MOTEUR.lock() = None;
    demarre_exclusif()
}

/// Eteint la radio : la carte n'ecrit plus en memoire, puis repart de zero.
pub fn eteint() {
    use core::sync::atomic::Ordering;
    let Some(_seul) = DEMARRAGE_EN_COURS.try_lock() else { return };
    WIFI_CONNECTE.store(false, Ordering::Release);
    let mut moteur = MOTEUR.lock();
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
    *moteur = None;
    drop(moteur);
    etape(Etape::Aucune, "radio eteinte");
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
    moteur.tables_erreurs = (fw.umac_erreurs, fw.lmac_erreurs);
    moteur.dqa = fw.capa_active(12); // IWX_UCODE_TLV_CAPA_DQA_SUPPORT
    moteur.version_scan_cfg = ver(1, 0x0c, 5);
    moteur.version_scan_req = ver(1, 0x0d, 15);
    moteur.version_tx = fw.versions_commandes.iter().find(|v| v.groupe == 1 && v.commande == 0x1c).map_or(7, |v| v.version_notif.max(v.version_commande));
    moteur.reserve_tx(dma_tx);
    moteur.memoire = Some(alloc::boxed::Box::new(ZonesDma { libres: rx_libres, etat: rx_etat, tampons, tfd, emplacements: empl, grand, tx_tfd, tx_cmds, tx_donnees, tx_bc }));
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
        let (raison, rapport) = {
            let mut g = MOTEUR.lock();
            match g.as_mut() {
                Some(m) => (m.erreur.clone().unwrap_or_else(|| String::from("ALIVE non recu (delai)")), m.rapport_erreur_fw()),
                None => (String::from("ALIVE non recu (delai)"), String::new()),
            }
        };
        crate::serial_println!("BOUCHAUD_IWX_FW_ERREUR\n{}", rapport);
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
        crate::serial_println!("BOUCHAUD_IWX_FW_ERREUR\n{}", rapport_fw());
        echec(Etape::Alive, raison);
        return Etape::Alive;
    }
    let raison = MOTEUR.lock().as_ref().map(|m| m.erreur.clone().unwrap_or_else(|| alloc::format!("configuration non acceptee (delai), attente : {}", m.attente()))).unwrap_or_default();
    crate::serial_println!("BOUCHAUD_IWX_FW_ERREUR\n{}", rapport_fw());
    echec(Etape::Alive, raison);
    Etape::Alive
}

/// Tables d'erreurs du firmware, en une chaine (vide si le pilote n'est pas demarre).
fn rapport_fw() -> String {
    MOTEUR.lock().as_mut().map(|m| m.rapport_erreur_fw()).unwrap_or_default()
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
    for (trame, rssi, canal) in m.balises.iter() {
        if let Some(r) = crate::net::wifi::trame::decode_balise(trame, *rssi) {
            crate::net::wifi::trame::fusionne(&mut liste, r.avec_canal_radio(*canal));
        }
    }
    if let Some(f) = m.scan_fini {
        if f.statut != 0 {
            crate::serial_println!("BOUCHAUD_IWX scan statut={} reseaux={}", f.statut, liste.len());
        }
    }
    Ok(liste)
}

/// Connexion a un reseau (WPA2-PSK si `mot_de_passe`, ouvert sinon) apres un `wifi scan` : le point d'acces est
/// retrouve dans la liste des balises recues (meilleur signal pour ce SSID).
pub fn connecte(ssid: &[u8], mot_de_passe: Option<&[u8]>) -> Result<String, String> {
    connecte_pmk(ssid, mot_de_passe.map(|p| crate::net::wifi::wpa::pmk(p, ssid)))
}

/// Comme `connecte`, avec la cle deja derivee (provisionnement a distance :
/// le mot de passe ne quitte pas la machine qui le connait).
pub fn connecte_pmk(ssid: &[u8], pmk: Option<[u8; 32]>) -> Result<String, String> {
    use crate::net::wifi::trame::Securite;
    let reseaux = scanne(ssid)?;
    let Some(r) = reseaux.iter().filter(|r| r.ssid == ssid).max_by_key(|r| r.rssi) else {
        return Err(String::from("reseau introuvable au balayage"));
    };
    match (&r.securite, pmk) {
        (Securite::Ouvert, None) => {}
        // Un point d'acces ouvert qui prend le nom d'un reseau protege.
        (Securite::Ouvert, Some(_)) => return Err(String::from("ce r\u{e9}seau devait \u{ea}tre prot\u{e9}g\u{e9} et ne l'est pas")),
        (Securite::Wpa2, Some(_)) => {}
        (s, _) => return Err(alloc::format!("securite {:?} non geree ou mot de passe manquant", s)),
    }
    let (bssid, canal, bande_24, rssi) = (r.bssid, r.canal, r.canal <= 14, r.rssi);
    let rsn_ap = {
        let g = MOTEUR.lock();
        let m = g.as_ref().ok_or_else(|| String::from("pilote perdu"))?;
        m.balises.iter().find_map(|(t, _, _)| ie_rsn_de_balise(t, &bssid)).unwrap_or_default()
    };
    let mut snonce = [0u8; 32];
    snonce.copy_from_slice(&crate::net::security::tls::rng::random32());
    {
        let mut g = MOTEUR.lock();
        let m = g.as_mut().ok_or_else(|| String::from("pilote perdu"))?;
        let mac = m.mac.ok_or_else(|| String::from("adresse MAC inconnue"))?;
        let p = super::connexion::Params { mac, bssid, ssid: ssid.to_vec(), canal, bande_24, rx_valides: m.antennes_tx, intervalle_balise: 100, pmk, rsn_ap, snonce, reprise: false };
        m.connecte_ap(p).map_err(String::from)?;
    }
    let ok = pompe_jusqu_a(|m| m.connecte || m.erreur_conn.is_some(), 15_000_000);
    let g = MOTEUR.lock();
    let m = g.as_ref().ok_or_else(|| String::from("pilote perdu"))?;
    if m.connecte {
        if let Some(mac) = m.mac {
            let mut v = [0u8; 8];
            v[..6].copy_from_slice(&mac);
            WIFI_MAC.store(u64::from_le_bytes(v), core::sync::atomic::Ordering::Relaxed);
        }
        WIFI_CONNECTE.store(true, core::sync::atomic::Ordering::Release);
        let b = bssid;
        Ok(alloc::format!("connecte a {} ({:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, canal {}, {} dBm)", core::str::from_utf8(ssid).unwrap_or("?"), b[0], b[1], b[2], b[3], b[4], b[5], canal, rssi))
    } else if let Some(e) = m.erreur_conn {
        Err(String::from(e))
    } else if !ok {
        Err(String::from("connexion sans issue apres 15 s"))
    } else {
        Err(String::from("connexion echouee"))
    }
}

/// IE RSN (48) d'une balise de `bssid`, octets complets (identifiant et longueur compris).
fn ie_rsn_de_balise(t: &[u8], bssid: &[u8; 6]) -> Option<Vec<u8>> {
    if t.len() < 36 || t[16..22] != bssid[..] || (t[0] >> 4) != 8 {
        return None;
    }
    let mut i = 36;
    while i + 2 <= t.len() {
        let l = t[i + 1] as usize;
        if i + 2 + l > t.len() {
            return None;
        }
        if t[i] == 48 {
            return Some(t[i..i + 2 + l].to_vec());
        }
        i += 2 + l;
    }
    None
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
    if let Some(mut g) = MOTEUR.try_lock() {
        if let Some(m) = g.as_mut() {
            s.push('\n');
            s.push_str(&m.diagnostic());
        }
    }
    s
}
