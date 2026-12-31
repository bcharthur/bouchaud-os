//! Les organes d'un ordinateur portable (BOUCHAUD_PORTABLE_V1) : batterie,
//! chargeur, capot, bouton de marche, pave tactile.
//!
//! Le fabricant les decrit par des programmes ranges dans les tables ACPI ;
//! `system/aml-core` les execute, borne en pas et en profondeur, et ne touche la
//! machine que par `Noyau`, ici. Rien ne demarre, et aucun de ces programmes ne
//! tourne, si les tables n'annoncent aucun de ces organes.

use alloc::{format, string::String, vec::Vec};
use core::sync::atomic::{AtomicU8, Ordering::{AcqRel, Acquire}};

use bouchaud_aml_core::{batterie::{reunit, Alertes, Batterie, Mesure}, embarque, ressources::{self, Ressource}, Chemin, Espace, Machine, Materiel, Valeur};

use crate::arch::x86_64::{pci, ports};
use crate::drivers::pave_i2c::Prise;
use crate::kernel::{acpi_s5, memory, sync::SpinLock, task, timer};

static BATTERIE: SpinLock<Option<Batterie>> = SpinLock::new(None);
/// 0 : pas de capot ; 1 : ouvert ; 2 : ferme.
static CAPOT: AtomicU8 = AtomicU8::new(0);

pub fn batterie() -> Option<Batterie> { *BATTERIE.lock() }
pub fn capot_ferme() -> bool { CAPOT.load(Acquire) == 2 }

/// Ce que ces programmes ont le droit de toucher.
struct Noyau { avis: Vec<Chemin>, embarque: Embarque }

/// Ses ports : ceux de toutes les machines, sauf si la table en dit d'autres.
struct Embarque { donnee: u16, commande: u16 }

impl embarque::Bus for Embarque {
    fn etat(&mut self) -> u8 { unsafe { ports::inb(self.commande) } }
    fn lit(&mut self) -> u8 { unsafe { ports::inb(self.donnee) } }
    fn ecrit(&mut self, v: u8) { unsafe { ports::outb(self.donnee, v) } }
    fn commande(&mut self, v: u8) { unsafe { ports::outb(self.commande, v) } }
    /// Deux cents microsecondes sans rendre la main, puis cent millisecondes au plus.
    fn patiente(&mut self, n: u32) -> bool {
        if n < 40 { attends_us(5); } else { task::sleep_ticks(1); }
        n < 140
    }
}

fn attends_us(us: u64) {
    let fin = timer::monotonic_ns() + us * 1000;
    while timer::monotonic_ns() < fin { core::hint::spin_loop(); }
}

/// Ce qu'un autre pilote tient, comme le refusent Linux et Windows : DMA, PIC,
/// horloge, clavier, CMOS, configuration PCI.
fn port_reserve(p: u64, n: u8) -> bool {
    [(0, 0xF), (0x20, 0x21), (0x40, 0x43), (0x60, 0x60), (0x64, 0x64), (0x70, 0x71), (0xA0, 0xA1), (0xCF8, 0xCFF)]
        .iter().any(|&(a, b)| p <= b && p + n as u64 > a)
}

/// La memoire du micrologiciel ou d'un registre. Jamais celle qu'on distribue.
fn fenetre(adresse: u64, n: u8) -> Option<*mut u8> {
    if memory::est_distribuable(adresse, n as u64) { return None; }
    if memory::est_ram_connue(adresse, n as u64) { return Some(memory::phys_to_virt(adresse)); }
    memory::mappe_mmio(adresse, n as u64).ok()
}

impl Materiel for Noyau {
    fn lit(&mut self, espace: Espace, a: u64, n: u8) -> Option<u64> {
        match espace {
            Espace::Memoire => {
                let p = fenetre(a, n)?;
                // SAFETY : `fenetre` rend une adresse projetee pour ces `n` octets.
                Some(unsafe {
                    match n {
                        8 if a % 8 == 0 => (p as *const u64).read_volatile(),
                        4 if a % 4 == 0 => (p as *const u32).read_volatile() as u64,
                        2 if a % 2 == 0 => (p as *const u16).read_volatile() as u64,
                        _ => (0..n as usize).fold(0, |v, i| v | (p.add(i).read_volatile() as u64) << (8 * i)),
                    }
                })
            }
            Espace::Ports if a < 0x1_0000 && !port_reserve(a, n) => Some(unsafe {
                match n { 1 => ports::inb(a as u16) as u64, 2 => ports::inw(a as u16) as u64, 4 => ports::inl(a as u16) as u64, _ => return None }
            }),
            Espace::Pci => {
                let mot = pci::lit_adresse((a >> 20) as u8, (a >> 15 & 31) as u8, (a >> 12 & 7) as u8, decalage_pci(a, n)?);
                Some((mot >> (8 * (a & 3))) as u64 & masque(n))
            }
            Espace::Embarque => (0..n as u64).try_fold(0, |v, i| Some(v | (embarque::lit(&mut self.embarque, u8::try_from(a + i).ok()?)? as u64) << (8 * i))),
            _ => None,
        }
    }

    fn ecrit(&mut self, espace: Espace, a: u64, n: u8, v: u64) -> bool {
        match espace {
            Espace::Memoire => {
                let Some(p) = fenetre(a, n) else { return false };
                // SAFETY : comme pour la lecture.
                unsafe {
                    match n {
                        8 if a % 8 == 0 => (p as *mut u64).write_volatile(v),
                        4 if a % 4 == 0 => (p as *mut u32).write_volatile(v as u32),
                        2 if a % 2 == 0 => (p as *mut u16).write_volatile(v as u16),
                        _ => (0..n as usize).for_each(|i| p.add(i).write_volatile((v >> (8 * i)) as u8)),
                    }
                }
            }
            Espace::Ports if a < 0x1_0000 && !port_reserve(a, n) => unsafe {
                match n { 1 => ports::outb(a as u16, v as u8), 2 => ports::outw(a as u16, v as u16), 4 => ports::outl(a as u16, v as u32), _ => return false }
            },
            Espace::Pci => {
                let Some(d) = decalage_pci(a, n) else { return false };
                let (bus, slot, func) = ((a >> 20) as u8, (a >> 15 & 31) as u8, (a >> 12 & 7) as u8);
                let decale = 8 * (a & 3) as u32;
                let m = (masque(n) as u32) << decale;
                let avant = if n == 4 { 0 } else { pci::lit_adresse(bus, slot, func, d) };
                pci::ecrit_adresse(bus, slot, func, d, avant & !m | (v as u32) << decale & m);
            }
            Espace::Embarque => return (0..n as u64).all(|i| u8::try_from(a + i).ok()
                .and_then(|a| embarque::ecrit(&mut self.embarque, a, (v >> (8 * i)) as u8)).is_some()),
            _ => return false,
        }
        true
    }

    fn dort(&mut self, us: u64) { if us < 1000 { attends_us(us); } else { task::sleep_ticks(us.div_ceil(1000)); } }
    fn horloge(&mut self) -> u64 { timer::monotonic_ns() / 100 }
    fn previent(&mut self, appareil: &Chemin, _: u64) { self.avis.push(appareil.clone()); }
}

fn masque(n: u8) -> u64 { u64::MAX >> (64 - 8 * n as u32) }
/// Dans les 256 premiers octets, et dans un seul mot.
fn decalage_pci(a: u64, n: u8) -> Option<u8> { ((a & 0xFFF) < 256 && (a & 3) + n as u64 <= 4).then_some((a & 0xFC) as u8) }

/// Les tables annoncent-elles un de ces organes ? Une recherche d'octets :
/// aucun programme n'est encore execute.
fn annonce(tables: &[&[u8]]) -> bool {
    const BATTERIE: [u8; 4] = [0x41, 0xD0, 0x0C, 0x0A];
    const CAPOT: [u8; 4] = [0x41, 0xD0, 0x0C, 0x0D];
    const PAVE: [u8; 4] = [0x41, 0xD0, 0x0C, 0x50];
    tables.iter().any(|t| t.windows(4).any(|f| [BATTERIE, CAPOT, PAVE].iter().any(|v| f == v)) 
        || t.windows(7).any(|f| [b"PNP0C0A", b"PNP0C0D", b"PNP0C50"].iter().any(|v| f == *v)))
}

/// Une fois, quand le bureau s'ouvre.
pub fn demarre() {
    let tables = acpi_s5::definitions();
    if !annonce(&tables) {
        crate::serial_println!("BOUCHAUD_PORTABLE etat=absent tables={}", tables.len());
        return;
    }
    if !task::spawn_noyau_volume(fil, "portable") { crate::serial_println!("BOUCHAUD_PORTABLE etat=sans-fil"); }
}

struct Portable { machine: Machine<Noyau>, batteries: Vec<Chemin>, chargeurs: Vec<Chemin>, capot: Option<Chemin>, embarque: Option<Chemin>, alertes: Alertes }

fn ouvre() -> Portable {
    let mut m = Machine::neuve(Noyau { avis: Vec::new(), embarque: Embarque { donnee: 0x62, commande: 0x66 } });
    for (i, t) in acpi_s5::definitions().iter().enumerate() {
        if let Err(e) = m.charge(t) { crate::serial_println!("BOUCHAUD_PORTABLE table={} octets={} erreur={:?} manque={}", i, t.len(), e, m.manque); }
    }
    let trouve = |m: &mut Machine<Noyau>, id: &str| m.appareils().into_iter().filter(|a| m.porte(a, id)).collect::<Vec<_>>();
    let embarque = trouve(&mut m, "PNP0C09").into_iter().next();
    if let Some(e) = &embarque {
        let ports: Vec<u16> = ressources(&mut m, e).iter().filter_map(|r| if let Ressource::Port(p) = r { Some(*p) } else { None }).collect();
        if let [donnee, commande, ..] = ports[..] { m.materiel.embarque = Embarque { donnee, commande }; }
    }
    acpi_s5::prend_la_main();
    m.demarre();
    let batteries = trouve(&mut m, "PNP0C0A");
    let chargeurs = trouve(&mut m, "ACPI0003");
    let capot = trouve(&mut m, "PNP0C0D").into_iter().find(|c| m.present(c));
    crate::serial_println!("BOUCHAUD_PORTABLE etat=pret batteries={} chargeurs={} capot={} embarque={}",
        batteries.len(), chargeurs.len(), capot.is_some() as u8, embarque.is_some() as u8);
    for p in trouve(&mut m, "PNP0C50") {
        if !m.present(&p) { continue; }
        let prise = pave(&mut m, &p);
        crate::serial_println!("BOUCHAUD_PAVE appareil={} prise={:x?}", p, prise);
        if let Some(prise) = prise { crate::drivers::pave_i2c::demarre(prise); break; }
    }
    Portable { machine: m, batteries, chargeurs, capot, embarque, alertes: Alertes::default() }
}

fn ressources(m: &mut Machine<Noyau>, appareil: &Chemin) -> Vec<Ressource> {
    m.evalue(&appareil.plus("_CRS"), &[]).ok().and_then(|v| v.brut()).map_or(Vec::new(), |r| ressources::lis(&r))
}

/// Le pave tactile, s'il parle « HID over I2C ».
fn pave(m: &mut Machine<Noyau>, pave: &Chemin) -> Option<Prise> {
    let (adresse, vitesse, maitre) = ressources(m, pave).into_iter()
        .find_map(|r| if let Ressource::I2c { adresse, vitesse, maitre } = r { Some((adresse, vitesse, Chemin::lis(&maitre))) } else { None })?;
    for a in [&maitre, pave] { if m.existe(&a.plus("_PS0")) { let _ = m.evalue(&a.plus("_PS0"), &[]); } }
    // Le guide « HID over I2C » ; la fonction 1 rend le registre de la fiche.
    let guide = [0xF7, 0xF6, 0xDF, 0x3C, 0x67, 0x42, 0x55, 0x45, 0xAD, 0x05, 0xB3, 0x0A, 0x3D, 0x89, 0x38, 0xDE];
    let question = [Valeur::tampon(&guide), Valeur::Entier(1), Valeur::Entier(1), Valeur::paquet(Vec::new())];
    let registre = m.evalue(&pave.plus("_DSM"), &question).ok()?.entier()? as u16;
    let cadence = m.evalue(&maitre.plus(if vitesse >= 400_000 { "FMCN" } else { "SSCN" }), &[]).ok().and_then(|v| v.liste())
        .and_then(|l| Some((l.first()?.entier()? as u32, l.get(1)?.entier()? as u32, l.get(2)?.entier()? as u32)));
    let dite = ressources(m, &maitre).into_iter().find_map(|r| if let Ressource::Memoire { base, .. } = r { Some(base as u64) } else { None });
    let (base, intel) = match dite { Some(b) => (b, false), None => maitre_pci(m.entier(&maitre.plus("_ADR"))?)? };
    Some(Prise { base, adresse, vitesse, registre, cadence, intel })
}

/// Un controleur I2C sur le bus PCI 0 (Intel) : reveille, et l'adresse de ses registres.
fn maitre_pci(adr: u64) -> Option<(u64, bool)> {
    let (slot, func) = ((adr >> 16 & 31) as u8, (adr & 7) as u8);
    let lit = |d| pci::lit_adresse(0, slot, func, d);
    let bas = lit(0x10);
    if lit(0) == u32::MAX || bas & 1 != 0 || bas & !15 == 0 { return None; }
    // Capacite 1 : l'alimentation. Zero, c'est « allume ».
    let mut ou = lit(0x34) as u8 & 0xFC;
    for _ in 0..16 {
        if ou < 0x40 { break; }
        let c = lit(ou);
        if c as u8 == 1 { pci::ecrit_adresse(0, slot, func, ou + 4, lit(ou + 4) & !3); task::sleep_ticks(timer::TICKS_PER_SECOND.div_ceil(100)); break; }
        ou = (c >> 8) as u8 & 0xFC;
    }
    pci::ecrit_adresse(0, slot, func, 4, lit(4) & 0xFFFF | 6);
    let haut = if bas & 6 == 4 { lit(0x14) as u64 } else { 0 };
    Some((haut << 32 | (bas & !15) as u64, lit(0) & 0xFFFF == 0x8086))
}

impl Portable {
    fn lit_batteries(&mut self) -> Option<Batterie> {
        let m = &mut self.machine;
        let mut mesures = Vec::new();
        for b in &self.batteries {
            // Bit 4 : la batterie est dans son logement.
            if m.existe(&b.plus("_STA")) && m.entier(&b.plus("_STA")).is_none_or(|s| s & 0x10 == 0) { continue; }
            // La fiche recente, sinon l'ancienne : l'une peut etre fausse et l'autre juste.
            let neuve = m.evalue(&b.plus("_BIX"), &[]);
            let etendue = neuve.is_ok();
            let fiche = if etendue { neuve } else { m.evalue(&b.plus("_BIF"), &[]) };
            let etat = m.evalue(&b.plus("_BST"), &[]);
            match (&fiche, &etat) {
                (Ok(f), Ok(e)) => mesures.extend(Mesure::lis(f, etendue, e)),
                _ => crate::serial_println!("BOUCHAUD_BATTERIE {} fiche={:?} etat={:?}", b, fiche.err(), etat.err()),
            }
        }
        let dits: Vec<bool> = self.chargeurs.iter().filter_map(|c| m.entier(&c.plus("_PSR"))).map(|n| n != 0).collect();
        reunit(&mesures, (!dits.is_empty()).then(|| dits.contains(&true)))
    }

    fn batterie(&mut self) {
        let b = self.lit_batteries();
        if core::mem::replace(&mut *BATTERIE.lock(), b) == b { return; }
        let Some(b) = b else { return crate::serial_println!("BOUCHAUD_BATTERIE absente"); };
        crate::serial_println!("BOUCHAUD_BATTERIE pourcent={} charge={} secteur={} minutes={}", b.pourcent, b.charge as u8, b.secteur as u8,
            b.minutes.map_or(-1, |m| m as i64));
        crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
        if let Some(seuil) = self.alertes.avance(&b) {
            use crate::gui::notifications::{pose, Cible, Icone};
            let titre = if seuil <= 5 { "Batterie presque vide" } else { "Batterie faible" };
            pose(Icone::Alerte, titre, &format!("{} % restants{}. Branchez le chargeur.", b.pourcent, duree(b.minutes)), Cible::Aucune);
        }
    }

    /// Fermer le capot endort ; l'ouvrir reveille (`gui::veille`). Un capot dit
    /// ferme des le demarrage ne compte pas : certaines tables se trompent.
    fn capot(&mut self) {
        let Some(ouvert) = self.capot.as_ref().and_then(|c| self.machine.entier(&c.plus("_LID"))) else { return };
        let neuf = if ouvert != 0 { 1 } else { 2 };
        let avant = CAPOT.swap(neuf, AcqRel);
        if avant == neuf { return; }
        crate::serial_println!("BOUCHAUD_CAPOT ferme={}", (neuf == 2) as u8);
        if avant == 1 { crate::gui::veille::demande(); }
        crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
    }

    /// Vrai si la batterie est a relire tout de suite.
    fn evenements(&mut self) -> bool {
        if let Some(e) = &self.embarque {
            for _ in 0..8 {
                let Some(n) = embarque::evenement(&mut self.machine.materiel.embarque) else { break };
                let _ = self.machine.evalue(&e.plus(&format!("_Q{n:02X}")), &[]);
            }
        }
        if acpi_s5::bouton_presse() {
            crate::serial_println!("BOUCHAUD_BOUTON_MARCHE");
            crate::gui::veille::demande();
            crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
        }
        !core::mem::take(&mut self.machine.materiel.avis).is_empty()
    }
}

fn duree(minutes: Option<u32>) -> String {
    match minutes { None => String::new(), Some(m) if m < 60 => format!(", {m} min"), Some(m) => format!(", {} h {:02}", m / 60, m % 60) }
}

fn fil() -> ! {
    crate::kernel::task::si_panique(fil);
    let mut p = ouvre();
    acpi_s5::ecoute_bouton();
    let mut relire = 0;
    loop {
        let maintenant = timer::monotonic_ms();
        if p.evenements() || maintenant >= relire { p.batterie(); relire = maintenant + 10_000; }
        p.capot();
        task::sleep_ticks(timer::TICKS_PER_SECOND / 2);
    }
}
