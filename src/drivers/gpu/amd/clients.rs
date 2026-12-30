//! L'anneau graphique partage entre les applications (etape 8 de
//! `PILOTE_AMD_3D.md`). Chacune a son espace d'adresses (un VMID, de 1 a 7), sa
//! memoire, remise a zero avant de lui etre donnee, et ne soumet que des
//! commandes lues chez elle. L'interface Linux est dans `compat::linux::amdgpu`.
//!
//! Verrous : client, puis `MOTEUR`, puis `VRAM`. Aucune attente sous un verrou.
//!
//! Sources, MIT : Linux v6.12, amdgpu_cs.c, amdgpu_vm.c, gfx_v9_0.c.

use super::acces::Gpu;
use super::calcul::{borne, paquet};
use super::espace::{Espace, Tables, ORDINAIRE, PAGE};
use super::memoire::{decode_faute, Vram, HUB_GFX, LIBRE, MC};
use super::triangle::Anneau;
use crate::kernel::sync::SpinLock;
use crate::kernel::timer::monotonic_ns;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};

/// Un objet ne prend jamais moins : la table des morceaux libres est bornee.
const GRAIN: u64 = 64 << 10;
const VMIDS: core::ops::RangeInclusive<u32> = 1..=7;
/// Travaux confies et pas encore finis : l'anneau en contient seize.
const EN_VOL: u32 = 12;
/// Contextes, synchronisations ou vues d'un client : ces listes vivent dans la
/// memoire du noyau, qu'aucune application ne doit pouvoir epuiser.
const LISTE_MAX: usize = 1 << 16;
/// Sans aucun progres pendant ce temps, l'anneau est declare bloque.
const BLOCAGE_NS: u64 = 3_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refus { Absent, Plein, Inconnu, Invalide, Perdu, Occupe }

struct Moteur { g: Gpu, anneau: Anneau, vmids: u32, vu: u32, depuis: u64 }
static MOTEUR: SpinLock<Option<Moteur>> = SpinLock::new(None);
static VRAM: SpinLock<Vram> = SpinLock::new(Vram::neuve(LIBRE.0, LIBRE.1));
/// Une relance de l'anneau perd tout ce que les clients d'avant y avaient.
static GENERATION: AtomicU32 = AtomicU32::new(1);
static OUVERT: AtomicBool = AtomicBool::new(false);
static EN_REGLAGE: AtomicBool = AtomicBool::new(false);
static CLIENTS: AtomicU32 = AtomicU32::new(0);
static TRAVAUX: AtomicU64 = AtomicU64::new(0);
static FAUTES: AtomicU32 = AtomicU32::new(0);
static PARTIS: SpinLock<Vec<Vm>> = SpinLock::new(Vec::new());
/// Base physique de la memoire graphique : sur cette puce, de la memoire ordinaire.
static BASE: AtomicU64 = AtomicU64::new(0);

/// Le noeud de rendu existe-t-il pour les applications ?
pub fn ouvert() -> bool { OUVERT.load(Acquire) }
pub fn clients() -> u32 { CLIENTS.load(Acquire) }

/// Demarre l'anneau et ouvre le noeud. Labo seulement, tant que ce n'est pas la
/// voie ordinaire.
pub(super) fn ouvre(g: Gpu) -> Result<(), &'static str> {
    BASE.store(HUB_GFX.base(g), Release);
    demarre(g)?;
    OUVERT.store(true, Release);
    Ok(())
}
/// Ferme le noeud. Refuse s'il sert encore.
pub(super) fn ferme() -> bool {
    OUVERT.store(false, Release);
    moissonne();
    if clients() != 0 || !PARTIS.lock().is_empty() || EN_REGLAGE.load(Acquire) {
        OUVERT.store(MOTEUR.lock().is_some(), Release);
        return false;
    }
    *MOTEUR.lock() = None;
    GENERATION.fetch_add(1, AcqRel);
    true
}
fn demarre(g: Gpu) -> Result<(), &'static str> {
    super::gfx::rallume_anneau(g)?;
    let anneau = Anneau::ouvre(g)?;
    // Le bloc est reparti : plus rien des clients d'avant ne s'execute.
    let mut m = MOTEUR.lock();
    GENERATION.fetch_add(1, AcqRel);
    *m = Some(Moteur { g, anneau, vmids: 0, vu: 0, depuis: monotonic_ns() });
    Ok(())
}
/// L'anneau ne repond plus : tout le bloc repart, les clients d'avant sont perdus.
fn relance(generation: u32) {
    if EN_REGLAGE.swap(true, AcqRel) { return; }
    // L'ancien moteur reste en place jusqu'a la remise a zero : ses travaux ne
    // sont pas finis, et leur memoire ne doit pas etre rendue avant.
    let ancien = if GENERATION.load(Acquire) == generation { MOTEUR.lock().as_ref().map(|m| (m.g, m.vu)) } else { None };
    if let Some((g, vu)) = ancien {
        crate::serial_println!("BOUCHAUD_AMD_RENDU bloque travail={} faute={:x?}", vu.wrapping_add(1), HUB_GFX.faute(g).map(|(s, a)| (decode_faute(s), a)));
        // Avant la remise a zero, qui l'efface : ou chaque processeur s'est arrete.
        super::triangle::etat(g, "bloque");
        let issue = demarre(g);
        crate::serial_println!("BOUCHAUD_AMD_RENDU relance={:?}", issue);
        if issue.is_err() {
            OUVERT.store(false, Release);
            super::triangle::arrete(g);
            for v in VMIDS { let _ = HUB_GFX.ferme(g, v); }
            let mut m = MOTEUR.lock();
            GENERATION.fetch_add(1, AcqRel);
            *m = None;
        }
    }
    EN_REGLAGE.store(false, Release);
}

impl Moteur {
    fn passe(&mut self, numero: u32) -> bool {
        let vu = self.anneau.fini();
        if vu != self.vu || vu == self.anneau.numero() {
            (self.vu, self.depuis) = (vu, monotonic_ns());
        }
        vu.wrapping_sub(numero) as i32 >= 0
    }
    fn bloque(&self) -> bool { monotonic_ns() - self.depuis > BLOCAGE_NS }
}

/// Un travail est-il fini ? Celui d'un anneau perdu l'est, sans resultat.
pub fn fini(travail: Travail) -> bool {
    let bloque = match &mut *MOTEUR.lock() {
        _ if travail.numero == 0 || travail.generation != GENERATION.load(Acquire) => return true,
        Some(m) => { if m.passe(travail.numero) { return true; } m.bloque() }
        None => return true,
    };
    if bloque { relance(travail.generation); }
    false
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Travail { generation: u32, pub numero: u32 }
impl Travail {
    /// Des deux, celui qui finira le dernier. Celui d'un anneau perdu est fini.
    pub fn dernier_de(self, autre: Travail) -> Travail {
        match (fini(self), fini(autre)) {
            (true, _) => autre,
            (_, true) => self,
            _ if self.numero.wrapping_sub(autre.numero) as i32 >= 0 => self,
            _ => autre,
        }
    }
}

/// Memoire ordinaire que les applications peuvent prendre par ici.
const ORDINAIRE_MAX: u64 = 512 << 20;
static ORDINAIRES: AtomicU64 = AtomicU64::new(0);

enum Lieu { Carte(u64), Ordinaire(Vec<u64>) }
/// Un morceau de memoire. Il ne se rend que lorsque plus personne ne le tient :
/// objet, projection du processeur ou tables.
pub struct Memoire { lieu: Lieu, pub octets: u64 }
impl Memoire {
    fn neuve(octets: u64, aligne: u64) -> Option<Arc<Memoire>> {
        let octets = octets.checked_next_multiple_of(GRAIN).filter(|o| *o != 0)?;
        let ou = VRAM.lock().prend(octets, aligne.max(GRAIN))?;
        let m = Arc::new(Memoire { lieu: Lieu::Carte(ou), octets });
        let vue = crate::kernel::memory::mappe_mmio(m.page(0), octets).ok()?;
        crate::kernel::vmm::passe_en_ecriture_combinee(vue as u64, octets).ok()?;
        // Rien de l'application precedente.
        unsafe { core::ptr::write_bytes(vue, 0, octets as usize) };
        core::sync::atomic::fence(SeqCst);
        Some(m)
    }
    /// Pages du processeur, avec ses caches : la relecture d'une image y est
    /// bien plus rapide. `None` : la carte fera l'affaire.
    fn ordinaire(octets: u64) -> Option<Arc<Memoire>> {
        let octets = octets.checked_next_multiple_of(PAGE)?;
        if ORDINAIRES.fetch_add(octets, AcqRel) + octets > ORDINAIRE_MAX {
            ORDINAIRES.fetch_sub(octets, AcqRel);
            return None;
        }
        let mut m = Memoire { lieu: Lieu::Ordinaire(Vec::new()), octets };
        if let Lieu::Ordinaire(pages) = &mut m.lieu {
            pages.try_reserve_exact((octets / PAGE) as usize).ok()?;
            for _ in 0..octets / PAGE { pages.push(crate::kernel::vmm::alloc_frame()?); }
        }
        Some(Arc::new(m))
    }
    /// Adresse physique de la page a ce decalage.
    fn page(&self, decalage: u64) -> u64 {
        match &self.lieu {
            Lieu::Carte(ou) => BASE.load(Acquire) + ou + decalage,
            Lieu::Ordinaire(pages) => pages[(decalage / PAGE) as usize],
        }
    }
    /// La meme, comme les tables du GPU l'attendent.
    fn cible(&self, decalage: u64) -> u64 { self.page(decalage) | if self.en_cache() { ORDINAIRE } else { 0 } }
    pub fn en_cache(&self) -> bool { matches!(self.lieu, Lieu::Ordinaire(_)) }
}
impl crate::kernel::vmm::TenueGpu for Memoire {
    fn page(&self, decalage: u64) -> u64 { Memoire::page(self, decalage) }
}
impl Drop for Memoire {
    fn drop(&mut self) {
        match &self.lieu {
            Lieu::Carte(ou) => if !VRAM.lock().rend(*ou, self.octets) {
                crate::serial_println!("BOUCHAUD_AMD_RENDU morceau_perdu={:#x}+{:#x}", ou, self.octets);
            },
            Lieu::Ordinaire(pages) => {
                for p in pages { crate::kernel::vmm::free_frame(*p); }
                ORDINAIRES.fetch_sub(self.octets, AcqRel);
            }
        }
    }
}
/// Octets libres, octets en tout.
pub fn place() -> (u64, u64) { (VRAM.lock().libre(), LIBRE.1 - LIBRE.0) }

struct Pages { blocs: Vec<Arc<Memoire>>, libre: u64 }
const BLOC: u64 = 1 << 20;
fn mot(a: u64) -> *mut u64 { (crate::kernel::memory::phys_offset() + a) as *mut u64 }
impl Tables for Pages {
    fn lit(&self, a: u64) -> u64 { unsafe { core::ptr::read_volatile(mot(a)) } }
    fn ecrit(&mut self, a: u64, v: u64) { unsafe { core::ptr::write_volatile(mot(a), v) } }
    fn prend(&mut self) -> Option<u64> {
        if self.blocs.is_empty() || self.libre == BLOC {
            self.blocs.push(Memoire::neuve(BLOC, 0)?);
            self.libre = 0;
        }
        self.libre += PAGE;
        Some(self.blocs.last()?.page(self.libre - PAGE))
    }
}

/// Ce que le GPU tient d'un client. Survit a sa fermeture jusqu'a la fin de son
/// dernier travail.
struct Vm {
    travail: Travail,
    vmid: u32,
    espace: Espace,
    pages: Pages,
    objets: BTreeMap<u32, Objet>,
    /// Vues de tous les objets.
    vues: usize,
}
#[derive(Clone)]
pub struct Objet {
    pub mem: Arc<Memoire>,
    pub demande: [u64; 4],
    /// Ce que l'application note sur l'image qu'il porte.
    pub notes: Vec<u8>,
    vues: Vec<(u64, u64)>,
    /// Dernier travail dont la fin s'y ecrit. L'anneau y va par l'adresse de la
    /// carte : aucune vue ne le dit.
    note: Travail,
}

/// Une ouverture du noeud de rendu.
pub struct Client { etat: SpinLock<Etat> }
#[derive(Default)]
struct Etat {
    vm: Option<Vm>,
    suivant: u32,
    contextes: Vec<u32>,
    synchros: BTreeMap<u32, Option<Travail>>,
}

fn moissonne() {
    if EN_REGLAGE.load(Acquire) { return; }
    let mut finis = Vec::new();
    {
        let mut partis = PARTIS.lock();
        while let Some(i) = partis.iter().position(|v| fini_sans_relance(v.travail)) { finis.push(partis.swap_remove(i)); }
    }
    for v in finis {
        if let Some(m) = MOTEUR.lock().as_mut().filter(|_| v.travail.generation == GENERATION.load(Acquire)) {
            if HUB_GFX.ferme(m.g, v.vmid).is_ok() { m.vmids &= !(1 << v.vmid); }
        }
    }
}
fn fini_sans_relance(t: Travail) -> bool {
    t.generation != GENERATION.load(Acquire) || MOTEUR.lock().as_mut().is_none_or(|m| m.passe(t.numero))
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(vm) = self.etat.lock().vm.take() {
            PARTIS.lock().push(vm);
            CLIENTS.fetch_sub(1, AcqRel);
            moissonne();
        }
    }
}

impl Client {
    pub fn neuf() -> Client { Client { etat: SpinLock::new(Etat { suivant: 1, ..Etat::default() }) } }

    /// L'espace nait au premier appel : `stat` sur le noeud n'en prend pas.
    fn avec<R>(&self, f: impl FnOnce(&mut Etat) -> Result<R, Refus>) -> Result<R, Refus> {
        let mut e = self.etat.lock();
        if e.vm.is_none() {
            if !ouvert() || EN_REGLAGE.load(Acquire) { return Err(Refus::Absent); }
            moissonne();
            let mut pages = Pages { blocs: Vec::new(), libre: 0 };
            let espace = Espace::neuf(&mut pages).ok_or(Refus::Plein)?;
            let mut garde = MOTEUR.lock();
            let m = garde.as_mut().ok_or(Refus::Absent)?;
            let vmid = VMIDS.into_iter().find(|v| m.vmids >> v & 1 == 0).ok_or(Refus::Plein)?;
            HUB_GFX.installe(m.g, vmid, espace.racine()).map_err(|_| Refus::Absent)?;
            m.vmids |= 1 << vmid;
            let travail = Travail { generation: GENERATION.load(Acquire), numero: 0 };
            e.vm = Some(Vm { travail, vmid, espace, pages, objets: BTreeMap::new(), vues: 0 });
            CLIENTS.fetch_add(1, AcqRel);
        }
        f(&mut e)
    }
    fn neuf_numero(e: &mut Etat) -> u32 {
        e.suivant += 1;
        e.suivant - 1
    }
    /// Son dernier travail ; l'attendre avant de retirer quoi que ce soit.
    pub fn dernier(&self) -> Travail { self.etat.lock().vm.as_ref().map_or(Travail::default(), |v| v.travail) }
    pub fn travail(&self, numero: u64) -> Travail {
        let d = self.dernier();
        Travail { numero: if numero > d.numero as u64 { d.numero } else { numero as u32 }, ..d }
    }
    pub fn perdu(&self) -> bool { self.etat.lock().vm.as_ref().is_some_and(|v| v.travail.generation != GENERATION.load(Acquire)) }

    pub fn cree(&self, octets: u64, aligne: u64, demande: [u64; 4]) -> Result<u32, Refus> {
        self.avec(|_| Ok(()))?;
        // Hors du verrou : remettre a zero de gros objets prend du temps.
        // Domaine « processeur » seul : pour relire. Le drapeau d'ecriture
        // combinee n'est qu'un souhait, et le suivre coute cher : sans memoire
        // partagee X11, RADV pose l'image finie dans un tel objet puis l'envoie
        // par `writev`, a 76 Mo/s -- un coeur entier pour un cube. Les petits
        // restent sur la carte, ou l'anneau ecrit les notes de fin.
        let relu = demande[2] == 2 && octets > GRAIN;
        let mem = relu.then(|| Memoire::ordinaire(octets)).flatten()
            .or_else(|| Memoire::neuve(octets, aligne)).ok_or(Refus::Plein)?;
        self.avec(|e| {
            let n = Self::neuf_numero(e);
            e.vm.as_mut().ok_or(Refus::Absent)?.objets.insert(n, Objet { mem, demande, notes: Vec::new(), vues: Vec::new(), note: Travail::default() });
            Ok(n)
        })
    }
    pub fn objet<R>(&self, n: u32, f: impl FnOnce(&mut Objet) -> R) -> Result<R, Refus> {
        self.avec(|e| e.vm.as_mut().and_then(|v| v.objets.get_mut(&n)).map(f).ok_or(Refus::Inconnu))
    }
    /// `Occupe` : le GPU s'en sert encore, attendre `dernier` puis redemander.
    pub fn ferme(&self, n: u32) -> Result<(), Refus> {
        self.avec(|e| {
            let v = e.vm.as_mut().ok_or(Refus::Absent)?;
            let o = v.objets.get(&n).ok_or(Refus::Inconnu)?;
            if !fini_sans_relance(o.note) { return Err(Refus::Occupe); }
            let vues = o.vues.clone();
            for (ou, octets) in &vues { v.retire(*ou, *octets)?; }
            v.vues -= vues.len();
            v.objets.remove(&n);
            Ok(())
        })
    }
    pub fn montre(&self, n: u32, ou: u64, depuis: u64, octets: u64, droits: u64) -> Result<(), Refus> {
        self.avec(|e| {
            let v = e.vm.as_mut().ok_or(Refus::Absent)?;
            let o = v.objets.get_mut(&n).ok_or(Refus::Inconnu)?;
            if depuis.checked_add(octets).is_none_or(|f| f > o.mem.octets) { return Err(Refus::Invalide); }
            if v.vues >= LISTE_MAX { return Err(Refus::Plein); }
            let mem = o.mem.clone();
            if let Err(c) = v.espace.projette(&mut v.pages, ou, octets, |d| mem.cible(depuis + d), droits) {
                v.oublie()?;
                return Err(if c == "plus-de-tables" { Refus::Plein } else { Refus::Invalide });
            }
            o.vues.push((ou, octets));
            v.vues += 1;
            v.oublie()
        })
    }
    /// Retire une vue entiere, telle qu'elle a ete montree.
    pub fn cache(&self, ou: u64, octets: u64) -> Result<(), Refus> {
        self.avec(|e| {
            let v = e.vm.as_mut().ok_or(Refus::Absent)?;
            if !v.objets.values().any(|o| o.vues.contains(&(ou, octets))) { return Err(Refus::Inconnu); }
            v.retire(ou, octets)?;
            for o in v.objets.values_mut() {
                let avant = o.vues.len();
                o.vues.retain(|x| *x != (ou, octets));
                v.vues -= avant - o.vues.len();
            }
            Ok(())
        })
    }

    pub fn contexte(&self) -> Result<u32, Refus> {
        self.avec(|e| {
            if e.contextes.len() >= LISTE_MAX { return Err(Refus::Plein); }
            let n = Self::neuf_numero(e);
            e.contextes.push(n);
            Ok(n)
        })
    }
    pub fn a_contexte(&self, n: u32) -> bool { self.etat.lock().contextes.contains(&n) }
    pub fn oublie_contexte(&self, n: u32) -> bool {
        let mut e = self.etat.lock();
        let avant = e.contextes.len();
        e.contextes.retain(|c| *c != n);
        e.contextes.len() != avant
    }

    pub fn synchro(&self, signalee: bool) -> Result<u32, Refus> {
        self.avec(|e| {
            if e.synchros.len() >= LISTE_MAX { return Err(Refus::Plein); }
            let n = Self::neuf_numero(e);
            e.synchros.insert(n, signalee.then(Travail::default));
            Ok(n)
        })
    }
    /// `None` : rien ne l'a encore signalee.
    pub fn lit_synchro(&self, n: u32) -> Result<Option<Travail>, Refus> { self.etat.lock().synchros.get(&n).copied().ok_or(Refus::Inconnu) }
    pub fn pose_synchro(&self, n: u32, t: Option<Travail>) -> Result<(), Refus> {
        self.etat.lock().synchros.get_mut(&n).map(|s| *s = t).ok_or(Refus::Inconnu)
    }
    pub fn retire_synchro(&self, n: u32) -> Result<(), Refus> { self.etat.lock().synchros.remove(&n).map(|_| ()).ok_or(Refus::Inconnu) }

    /// Confie des tampons de commandes (adresse, octets), lus dans l'espace du
    /// client. `note` : ou ecrire aussi le numero du travail fini.
    pub fn soumet(&self, tampons: &[(u64, u32)], note: Option<(u32, u32)>) -> Result<Travail, Refus> {
        if tampons.is_empty() || tampons.len() > 32 || tampons.iter().any(|(a, o)| a % 4 != 0 || *a >> 48 != 0 || o % 4 != 0 || *o == 0 || o / 4 >= 1 << 20) {
            return Err(Refus::Invalide);
        }
        self.avec(|e| {
            let v = e.vm.as_mut().ok_or(Refus::Absent)?;
            if v.travail.generation != GENERATION.load(Acquire) || EN_REGLAGE.load(Acquire) { return Err(Refus::Perdu); }
            let objet_note = note.map(|(n, _)| n);
            let note = match note {
                Some((n, o)) => {
                    let m = &v.objets.get(&n).ok_or(Refus::Inconnu)?.mem;
                    if o % 8 != 0 || o as u64 + 8 > m.octets { return Err(Refus::Invalide); }
                    let Lieu::Carte(ou) = m.lieu else { return Err(Refus::Invalide) };
                    Some(MC + ou + o as u64)
                }
                None => None,
            };
            let mut garde = MOTEUR.lock();
            let m = garde.as_mut().ok_or(Refus::Absent)?;
            if !m.passe(m.anneau.numero().wrapping_sub(EN_VOL)) { return Err(Refus::Occupe); }
            // `gfx_v9_ring_emit_cntxcntl`, puis le debut de trame non protegee.
            let mut c = Vec::from([paquet(0x28, 1), 1 << 31 | 1 << 24 | 0x1_8003, 0, paquet(0x90, 0), 0]);
            for (a, o) in tampons {
                // Forme canonique : tronquee a 48 bits, une adresse haute tombe
                // dans le trou du traducteur et l'anneau s'arrete sans faute.
                let a = ((*a << 16) as i64 >> 16) as u64;
                c.extend_from_slice(&[paquet(0x3f, 2), a as u32, (a >> 32) as u32, o / 4 | v.vmid << 24]);
            }
            c.extend_from_slice(&[paquet(0x90, 0), 1 << 28, paquet(0x8b, 0), 0, paquet(0x8b, 0), 0]);
            if let Some(a) = note {
                let mut f = borne(a, m.anneau.numero().wrapping_add(1));
                f[2] = 2 << 29;
                c.extend_from_slice(&f);
            }
            let numero = m.anneau.confie(&c).map_err(|_| Refus::Invalide)?;
            if numero == m.vu.wrapping_add(1) { m.depuis = monotonic_ns(); }
            v.travail.numero = numero;
            if let Some(o) = objet_note.and_then(|n| v.objets.get_mut(&n)) { o.note = v.travail; }
            TRAVAUX.fetch_add(1, Relaxed);
            if let Some((s, a)) = HUB_GFX.faute(m.g) {
                if FAUTES.fetch_add(1, Relaxed) < 20 {
                    crate::serial_println!("BOUCHAUD_AMD_RENDU faute={:?} adresse={:#x}", decode_faute(s), a);
                }
                HUB_GFX.efface_faute(m.g);
            }
            Ok(v.travail)
        })
    }
}
impl Vm {
    fn retire(&mut self, ou: u64, octets: u64) -> Result<(), Refus> {
        if !fini_sans_relance(self.travail) { return Err(Refus::Occupe); }
        self.espace.retire(&mut self.pages, ou, octets);
        self.oublie()
    }
    fn oublie(&self) -> Result<(), Refus> {
        core::sync::atomic::fence(SeqCst);
        if EN_REGLAGE.load(Acquire) { return Err(Refus::Occupe); }
        match &*MOTEUR.lock() {
            Some(m) if self.travail.generation == GENERATION.load(Acquire) => HUB_GFX.oublie(m.g, self.vmid).map_err(|_| Refus::Absent),
            _ => Ok(()),
        }
    }
}

pub fn releve_json(t: &mut impl core::fmt::Write) {
    let (libre, total) = place();
    let _ = write!(t, ",\"rendu\":{{\"ouvert\":{},\"clients\":{},\"travaux\":{},\"fautes\":{},\"generation\":{},\"libre\":{},\"total\":{}}}",
        ouvert(), clients(), TRAVAUX.load(Relaxed), FAUTES.load(Relaxed), GENERATION.load(Relaxed), libre, total);
}

/// Constate les progres, et releve l'anneau s'il n'en fait plus.
pub fn avance() {
    let vu = MOTEUR.lock().as_mut().map(|m| { let n = m.anneau.numero(); m.passe(n); m.vu.wrapping_add(1) });
    if let Some(numero) = vu { fini(Travail { generation: GENERATION.load(Acquire), numero }); }
}
fn lis<R>(f: impl FnOnce(Gpu) -> R) -> Option<R> { MOTEUR.lock().as_ref().map(|m| f(m.g)) }
/// GB_ADDR_CONFIG.
pub fn pavage() -> Option<u32> { lis(|g| g.lit(0x2000 + 0x63e)) }
/// Une unite de calcul en service par bit.
pub fn unites() -> Option<u32> { lis(super::gfx::masque_unites) }
/// Compteur du GPU, 100 MHz.
pub fn horloge() -> Option<u64> {
    lis(|g| {
        g.ecrit(0xa000 + 0x4c26, 1);
        g.lit(0xa000 + 0x4c24) as u64 | (g.lit(0xa000 + 0x4c25) as u64) << 32
    })
}
/// Version chargee : PFP 5, ME 4, CE 6, RLC 7, MEC 8 (`AMDGPU_INFO_FW_*`).
pub fn microcode(genre: u32) -> Option<u32> {
    let nom = match genre { 4 => "me", 5 => "pfp", 6 => "ce", 7 => "rlc", 8 => "mec", _ => return None };
    super::gfx::version_chargee(nom)
}
/// Travaux confies par les applications depuis le demarrage, fautes relevees.
pub fn cumuls() -> (u64, u32) { (TRAVAUX.load(Relaxed), FAUTES.load(Relaxed)) }
/// Identifiant PCI et revision.
pub fn identite() -> (u32, u32) {
    crate::arch::x86_64::pci::find_display().map_or((0, 0), |g| (g.device as u32, crate::arch::x86_64::pci::config_lit32(&g, 8) & 0xff))
}
