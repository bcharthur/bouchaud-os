//! Le disque SATA interne, par AHCI (BOUCHAUD_AHCI_V1).
//!
//! Une commande a la fois, un seul emplacement, un tampon de rebond : ce que
//! le systeme demande a un disque interne (l'installer, ses donnees, ses mises
//! a jour), pas la vitesse d'un NVMe. Le premier disque trouve est le bon ; il
//! prend la place du NVMe quand la machine n'en a pas (`drivers::interne`).
//!
//! Le controleur n'est pas remis a zero : le micrologiciel a deja etabli les
//! liens, et un disque a plateaux redemarrerait.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::arch::x86_64::{cpu, pci};
use crate::drivers::bloc::{self, Achevement, Descripteur, Genre, PiloteBloc, Requete};
use crate::kernel::{memory, sync::SleepMutex, task, timer};

const SECTEUR: usize = 512;
/// Une commande au plus : le tampon de rebond, contigu.
const REBOND: usize = 128 * 1024;
const LIMITE_MS: u64 = 5_000;
/// Un disque a plateaux vide son cache lentement.
const LIMITE_VIDANGE_MS: u64 = 30_000;

const GHC: usize = 0x04;
const PORTS: usize = 0x0C;
const GHC_AHCI: u32 = 1 << 31;

// Registres d'un port, relatifs a 0x100 + port * 0x80.
const CLB: usize = 0x00;
const FB: usize = 0x08;
const IS: usize = 0x10;
const IE: usize = 0x14;
const CMD: usize = 0x18;
const TFD: usize = 0x20;
const SIG: usize = 0x24;
const SSTS: usize = 0x28;
const SCTL: usize = 0x2C;
const SERR: usize = 0x30;
const CI: usize = 0x38;

const CMD_ST: u32 = 1;
const CMD_FRE: u32 = 1 << 4;
const CMD_FR: u32 = 1 << 14;
const CMD_CR: u32 = 1 << 15;
const IS_ERREUR: u32 = 0x7800_0000;
const TFD_OCCUPE: u32 = 0x88;
/// Lecteur optique, boitier, multiplicateur de ports : pas des disques. Un disque
/// n'affiche la sienne (0x101) qu'une fois le port lance.
const AUTRES_SIGNATURES: [u32; 3] = [0xEB14_0101, 0xC33C_0101, 0x9669_0101];

const IDENTIFIE: u8 = 0xEC;
const LIT: u8 = 0x25;
const ECRIT: u8 = 0x35;
const VIDE: u8 = 0xE7;
const VIDE_EXT: u8 = 0xEA;

struct Disque {
    /// Les registres du port.
    port: usize,
    /// Une page : liste de commandes (0), FIS recus (1024), table (2048).
    tables: (u64, usize),
    rebond: (u64, usize),
    secteurs: u64,
    vidange: Option<u8>,
}

static DISQUE: SleepMutex<Option<Disque>> = SleepMutex::new(None);
static PRESENT: AtomicBool = AtomicBool::new(false);
static ECHEANCES: AtomicU32 = AtomicU32::new(0);
static ERREURS: AtomicU32 = AtomicU32::new(0);

fn lit32(base: usize, d: usize) -> u32 { unsafe { read_volatile((base + d) as *const u32) } }
fn ecrit32(base: usize, d: usize, v: u32) { unsafe { write_volatile((base + d) as *mut u32, v) } }

/// Scrute d'abord, puis rend la main : un plateau met des millisecondes.
fn attend(limite_ms: u64, mut fini: impl FnMut() -> bool) -> bool {
    if timer::attente_bornee(1, &mut fini) { return true; }
    if !cpu::interrupts_enabled() || task::try_current().is_none() {
        return timer::attente_bornee(limite_ms, fini);
    }
    let fin = timer::monotonic_ms().saturating_add(limite_ms);
    while timer::monotonic_ms() < fin {
        task::sleep_ticks(1);
        if fini() { return true; }
    }
    fini()
}

impl Disque {
    fn arrete(&self) -> bool {
        ecrit32(self.port, CMD, lit32(self.port, CMD) & !CMD_ST);
        if !attend(500, || lit32(self.port, CMD) & CMD_CR == 0) { return false; }
        ecrit32(self.port, CMD, lit32(self.port, CMD) & !CMD_FRE);
        attend(500, || lit32(self.port, CMD) & CMD_FR == 0)
    }

    fn lance(&self) -> bool {
        let (tables, _) = self.tables;
        for (d, a) in [(CLB, tables), (FB, tables + 1024)] {
            ecrit32(self.port, d, a as u32);
            ecrit32(self.port, d + 4, (a >> 32) as u32);
        }
        ecrit32(self.port, IE, 0);
        ecrit32(self.port, SERR, u32::MAX);
        ecrit32(self.port, IS, u32::MAX);
        ecrit32(self.port, CMD, lit32(self.port, CMD) | CMD_FRE);
        if !attend(1_000, || lit32(self.port, TFD) & TFD_OCCUPE == 0) { return false; }
        ecrit32(self.port, CMD, lit32(self.port, CMD) | CMD_ST);
        true
    }

    /// Le seul endroit d'ou une commande part vers le disque. `octets` : ce que
    /// le tampon de rebond porte ou recevra.
    fn emet(&self, commande: u8, lba: u64, octets: usize, ecriture: bool, limite_ms: u64) -> bool {
        if !crate::drivers::ecriture_interne::ata(commande, lba) {
            return false;
        }
        let secteurs = if matches!(commande, LIT | ECRIT) { octets / SECTEUR } else { 0 };
        let l = lba.to_le_bytes();
        let fis = [0x27, 0x80, commande, 0, l[0], l[1], l[2], if secteurs != 0 { 0x40 } else { 0 },
            l[3], l[4], l[5], 0, secteurs as u8, (secteurs >> 8) as u8, 0, 0, 0, 0, 0, 0];
        let (tables, virt) = self.tables;
        let table = tables + 2048;
        let entete = [5 | (ecriture as u32) << 6 | ((octets != 0) as u32) << 16, 0, table as u32, (table >> 32) as u32];
        let region = [self.rebond.0 as u32, (self.rebond.0 >> 32) as u32, 0, (octets as u32).wrapping_sub(1) & 0x3F_FFFF];
        unsafe {
            for (i, o) in fis.iter().enumerate() { write_volatile((virt + 2048 + i) as *mut u8, *o); }
            for (i, m) in region.iter().enumerate() { write_volatile((virt + 2048 + 0x80 + i * 4) as *mut u32, *m); }
            for (i, m) in entete.iter().enumerate() { write_volatile((virt + i * 4) as *mut u32, *m); }
        }
        ecrit32(self.port, IS, u32::MAX);
        memory::dma_wmb();
        ecrit32(self.port, CI, 1);
        let fini = attend(limite_ms, || lit32(self.port, CI) & 1 == 0 || lit32(self.port, IS) & IS_ERREUR != 0);
        memory::dma_rmb();
        let bon = fini && lit32(self.port, IS) & IS_ERREUR == 0 && lit32(self.port, TFD) & 1 == 0;
        if fini { ECHEANCES.store(0, Ordering::Release) } else { ECHEANCES.fetch_add(1, Ordering::AcqRel); }
        if !bon {
            // Un appelant qui reessaie sans fin ne doit pas noyer le journal.
            let n = ERREURS.fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 8 || n.is_power_of_two() {
                crate::serial_println!("BOUCHAUD_AHCI_ERREUR n={} commande={:#04x} lba={} fini={} is={:#x} tfd={:#x} serr={:#x}",
                    n, commande, lba, fini as u8, lit32(self.port, IS), lit32(self.port, TFD), lit32(self.port, SERR));
            }
            // Une erreur fige le port : on le relance pour la commande suivante.
            if !self.eveille() { ECHEANCES.store(HORS_SERVICE, Ordering::Release); }
        }
        bon
    }

    // Le tampon de rebond appartient au disque, que `DISQUE` garde pour un seul
    // appelant ; aucune commande n'est en cours pendant ces copies.
    fn vers_rebond(&self, source: &[u8]) {
        assert!(source.len() <= REBOND);
        unsafe { core::ptr::copy_nonoverlapping(source.as_ptr(), self.rebond.1 as *mut u8, source.len()) }
    }

    fn du_rebond(&self, cible: &mut [u8]) {
        assert!(cible.len() <= REBOND);
        unsafe { core::ptr::copy_nonoverlapping(self.rebond.1 as *const u8, cible.as_mut_ptr(), cible.len()) }
    }

    /// Lance le port ; muet, il recoit d'abord une remise a zero du lien, qui
    /// dure le temps qu'un disque a plateaux redevienne pret.
    fn eveille(&self) -> bool {
        if self.arrete() && self.lance() { return true; }
        ecrit32(self.port, SCTL, 1);
        timer::attente_bornee(2, || false);
        ecrit32(self.port, SCTL, 0);
        attend(1_000, || lit32(self.port, SSTS) & 0xF == 3) && self.arrete()
            && attend(10_000, || lit32(self.port, TFD) & TFD_OCCUPE == 0) && self.lance()
    }

    fn identifie(&mut self) -> Result<(), &'static str> {
        if !self.emet(IDENTIFIE, 0, SECTEUR, false, LIMITE_MS) { return Err("identify"); }
        let mut r = [0u8; SECTEUR];
        self.du_rebond(&mut r);
        let mot = |i: usize| u16::from_le_bytes([r[i * 2], r[i * 2 + 1]]);
        // Mot 83 : bit 10, adresses de 48 bits ; bits 12 et 13, vidanges.
        if mot(83) & 1 << 10 == 0 { return Err("sans-lba48"); }
        // Mot 106 : bit 12, secteurs logiques de plus de 512 octets.
        if mot(106) & 0xD000 == 0x5000 { return Err("secteurs-non-512"); }
        let secteurs = (0..4).fold(0u64, |n, i| n | (mot(100 + i) as u64) << (16 * i));
        let vidange = if mot(83) & 1 << 13 != 0 { Some(VIDE_EXT) } else if mot(83) & 1 << 12 != 0 { Some(VIDE) } else { None };
        if secteurs == 0 { return Err("vide"); }
        (self.secteurs, self.vidange) = (secteurs, vidange);
        Ok(())
    }

    fn transfere(&self, requete: Requete, mut lu: &mut [u8], mut a_ecrire: &[u8]) -> bool {
        let ecriture = requete.genre == Genre::Ecriture;
        let octets = requete.blocs * SECTEUR;
        let fin = requete.lba.checked_add(requete.blocs as u64);
        if requete.blocs == 0 || !fin.is_some_and(|f| f <= self.secteurs) || if ecriture { a_ecrire.len() } else { lu.len() } < octets {
            return false;
        }
        let (mut lba, mut reste) = (requete.lba, octets);
        while reste != 0 {
            let n = reste.min(REBOND);
            if ecriture {
                let (tete, suite) = a_ecrire.split_at(n);
                self.vers_rebond(tete);
                a_ecrire = suite;
            }
            if !self.emet(if ecriture { ECRIT } else { LIT }, lba, n, ecriture, LIMITE_MS) { return false; }
            if !ecriture {
                let (tete, suite) = core::mem::take(&mut lu).split_at_mut(n);
                self.du_rebond(tete);
                lu = suite;
            }
            lba += (n / SECTEUR) as u64;
            reste -= n;
        }
        true
    }
}

/// Deux commandes de suite sans reponse : le disque n'est plus interroge.
const HORS_SERVICE: u32 = 2;

pub struct PiloteAhci;
static PILOTE: PiloteAhci = PiloteAhci;

impl PiloteAhci {
    fn avec(&self, action: impl FnOnce(&Disque) -> Achevement) -> Achevement {
        if hors_service() { return Achevement::Absent; }
        // Interruptions masquees (une panique qui ecrit son journal) : on ne
        // dort pas, et un disque deja pris est refuse.
        let garde = if cpu::interrupts_enabled() { Some(DISQUE.lock()) } else { DISQUE.try_lock() };
        match garde.as_ref().and_then(|g| g.as_ref()) {
            Some(d) => action(d),
            None => Achevement::Erreur,
        }
    }
}

impl PiloteBloc for PiloteAhci {
    fn descripteur(&self) -> Descripteur {
        let Some((blocs, vidange)) = DESCRIPTION.lock().filter(|_| !hors_service()) else { return Descripteur::absent() };
        Descripteur { taille_bloc: SECTEUR, blocs, profondeur_file: 1, vidange_reelle: vidange, nom: "sata0" }
    }

    fn soumet(&self, requete: Requete, tampon: &mut [u8]) -> Achevement {
        if requete.genre != Genre::Lecture { return Achevement::Erreur; }
        self.avec(|d| if d.transfere(requete, tampon, &[]) { Achevement::Fait(requete.blocs) } else { Achevement::Erreur })
    }

    fn soumet_ecriture(&self, requete: Requete, donnees: &[u8]) -> Achevement {
        match requete.genre {
            Genre::Lecture => Achevement::Erreur,
            Genre::Vidange => self.avec(|d| match d.vidange {
                Some(commande) if d.emet(commande, 0, 0, false, LIMITE_VIDANGE_MS) => Achevement::Fait(0),
                _ => Achevement::Erreur,
            }),
            Genre::Ecriture => self.avec(|d| if d.transfere(requete, &mut [], donnees) { Achevement::Fait(requete.blocs) } else { Achevement::Erreur }),
        }
    }
}

/// Lue sans attendre le disque : (secteurs, vidange reelle).
static DESCRIPTION: crate::kernel::sync::SpinLockIrq<Option<(u64, bool)>> = crate::kernel::sync::SpinLockIrq::new(None);

fn initialise(dev: &pci::PciDevice) -> Result<Disque, &'static str> {
    let physique = pci::bar_decode(dev, 5).adresse();
    if physique == 0 { return Err("bar5-absent"); }
    pci::enable_bus_master(dev);
    let base = memory::mappe_mmio(physique, 0x1100)? as usize;
    ecrit32(base, GHC, lit32(base, GHC) | GHC_AHCI);
    let ports = lit32(base, PORTS);
    let (t_phys, t_virt) = memory::alloc_dma32(4096).ok_or("dma-tables")?;
    let (r_phys, r_virt) = memory::alloc_dma32(REBOND).ok_or("dma-rebond")?;
    let mut disque = Disque { port: 0, tables: (t_phys, t_virt as usize), rebond: (r_phys, r_virt as usize), secteurs: 0, vidange: None };
    let mut raison = "aucun-disque";
    for port in (0..32).filter(|p| ports & 1 << p != 0).map(|p| base + 0x100 + p * 0x80) {
        // 3 : un lien etabli.
        if lit32(port, SSTS) & 0xF != 3 || AUTRES_SIGNATURES.contains(&lit32(port, SIG)) { continue; }
        disque.port = port;
        ECHEANCES.store(0, Ordering::Release);
        match if disque.eveille() { disque.identifie() } else { Err("port-muet") } {
            Ok(()) => return Ok(disque),
            Err(r) => raison = r,
        }
        // Rien ne doit plus ecrire dans des tables qui vont servir ailleurs.
        if !disque.arrete() { return Err("port-bloque"); }
    }
    ECHEANCES.store(0, Ordering::Release);
    memory::free_dma32(t_phys, 4096);
    memory::free_dma32(r_phys, REBOND);
    Err(raison)
}

/// Cherche un disque SATA et l'enregistre comme disque interne.
pub fn bring_up() -> bool {
    if PRESENT.load(Ordering::Acquire) { return true; }
    let mut controleurs = alloc::vec::Vec::new();
    pci::parcours(&mut |d| {
        if (d.class, d.subclass, d.prog_if) == (0x01, 0x06, 0x01) { controleurs.push(*d); }
        true
    });
    for dev in &controleurs {
        match initialise(dev) {
            Ok(d) => {
                let (secteurs, vidange) = (d.secteurs, d.vidange.is_some());
                *DISQUE.lock() = Some(d);
                *DESCRIPTION.lock() = Some((secteurs, vidange));
                bloc::enregistre(crate::drivers::interne::VOLUME, &PILOTE);
                PRESENT.store(true, Ordering::Release);
                crate::serial_println!("BOUCHAUD_AHCI_PRET bdf={:02x}:{:02x}.{} mio={} vidange={}",
                    dev.bus, dev.slot, dev.func, secteurs / 2048, vidange as u8);
                return true;
            }
            Err(raison) => crate::serial_println!("BOUCHAUD_AHCI_IGNORE bdf={:02x}:{:02x}.{} raison={}",
                dev.bus, dev.slot, dev.func, raison),
        }
    }
    false
}

pub fn present() -> bool { PRESENT.load(Ordering::Acquire) && !hors_service() }
pub fn hors_service() -> bool { ECHEANCES.load(Ordering::Acquire) >= HORS_SERVICE }
