//! Les cles USB de la personne (BOUCHAUD_CLE_USB_V1).
//!
//! Une cle FAT32 branchee apparait dans `/media/<son nom>`, comme n'importe quel
//! dossier : Fichiers, Notes, le Terminal et les applications y lisent et y
//! ecrivent sans rien savoir de l'USB. Ce module tient les deux bouts d'accord :
//!   * au montage, l'arborescence de la cle devient des noeuds du RAMFS ; les
//!     contenus restent sur la cle et se lisent a la demande (`backing`) ;
//!   * apres une modification, `ecrit_les_modifications` compare le dossier a ce
//!     que la cle portait et n'ecrit que la difference, dans l'ordre sur de
//!     `fat32::fichiers`.
//!
//! # Ce qui protege les donnees
//!
//!   * Seul un support USB AMOVIBLE, sans systeme Bouchaud OS et qui n'est pas
//!     celui du demarrage, peut etre ecrit (`inscriptible`). Un AUTRE Bouchaud OS
//!     peut seulement etre efface, sur demande confirmee. La regle du noyau
//!     (`stockage_regle`) refuse le reste, disques internes en tete.
//!   * Une ecriture qui echoue le DIT (notification et gestionnaire USB), et reste
//!     a faire : rien n'est annonce enregistre avant que la cle l'ait confirme.
//!   * Une suppression n'est ecrite que pour un element que ce montage a lui-meme
//!     montre : un dossier illisible ou trop grand ne vide jamais une cle.
//!
//! Le travail se fait dans un fil a part, un seul a la fois, lance par le bureau
//! quand il y a quelque chose a faire (`tour`).

use super::cle_format::{self, Contenu};
use super::fat32::{fichiers::{self, Element, Fichiers}, Erreur};
use super::gpt::Support;
use super::ramfs::{self, NodeKind};
use super::backing;
use crate::drivers::xhci_active as xhci;
use crate::drivers::xhci_active::inventaire::{Appareil, Port};
use crate::gui::notifications::{self, Cible, Icone};
use crate::gui::question;
use crate::kernel::sync::{SleepMutex, SpinLock};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

pub const RACINE: &str = "/media";
/// Elements montres par cle. Au-dela, la cle est en lecture seule : ecrire
/// d'apres une vue partielle serait deviner.
const ELEMENTS_MAX: usize = 12_000;
const PROFONDEUR_MAX: usize = 24;
/// Une rafale d'ecritures est posee une fois finie, pas a chaque octet.
const CALME_MS: u64 = 700;
/// Au-dela, la fin d'une ecriture est annoncee.
const ANNONCE_OCTETS: u64 = 8 << 20;

// --- Le support ----------------------------------------------------------------

struct Cle { numero: u32, taille_bloc: usize, blocs: u64, ecriture: bool }

impl Cle {
    fn pour_lire(numero: u32) -> Option<Cle> {
        let (taille_bloc, blocs, ..) = xhci::cle_geometrie(numero)?;
        Some(Cle { numero, taille_bloc, blocs, ecriture: false })
    }
    /// Apres `inscriptible`, jamais avant (`tools/verifie-ecriture-interne.py`).
    fn pour_ecrire(numero: u32) -> Option<Cle> {
        Some(Cle { ecriture: true, ..Self::pour_lire(numero)? })
    }
}

impl Support for Cle {
    fn taille_bloc(&self) -> usize { self.taille_bloc }
    fn blocs(&self) -> u64 { self.blocs }
    fn lit(&mut self, lba: u64, sortie: &mut [u8]) -> bool { xhci::cle_lit(self.numero, self.taille_bloc, lba, sortie) }
    fn ecrit(&mut self, lba: u64, donnees: &[u8]) -> bool {
        self.ecriture && xhci::cle_ecrit(self.numero, self.taille_bloc, lba, donnees)
    }
    fn vidange(&mut self) -> bool { self.ecriture && xhci::cle_vidange(self.numero) }
}

const RETIREE: &str = "La cl\u{e9} a \u{e9}t\u{e9} retir\u{e9}e";

/// La cle porte un AUTRE Bouchaud OS que celui qui tourne : prouve, pas suppose.
/// Le systeme en marche vient du disque NVMe, et sa partition n'est pas ici.
fn autre_systeme(cle: &mut Cle) -> bool {
    crate::kernel::update::meta_du_disque_interne()
        .is_some_and(|meta| cle_format::porte_la_partition(cle, meta) == Some(false))
}

/// La cle peut-elle etre ecrite ? Relu avant CHAQUE operation. `effacer` : la
/// personne a demande de tout effacer ; seul cas ou un ancien systeme cede.
fn inscriptible(numero: u32, effacer: bool) -> Result<(), &'static str> {
    let (_, _, amovible, systeme) = xhci::cle_geometrie(numero).ok_or(RETIREE)?;
    if !amovible { return Err("Disque USB fixe : lecture seule"); }
    if systeme { return Err("Bouchaud OS a d\u{e9}marr\u{e9} sur cette cl\u{e9}"); }
    let mut cle = Cle::pour_lire(numero).ok_or(RETIREE)?;
    match cle_format::examine(&mut cle) {
        Contenu::SystemeBouchaud if effacer && autre_systeme(&mut cle) => Ok(()),
        Contenu::SystemeBouchaud => Err("Cette cl\u{e9} porte Bouchaud OS : elle est prot\u{e9}g\u{e9}e"),
        Contenu::Illisible => Err("La cl\u{e9} ne r\u{e9}pond pas"),
        _ => Ok(()),
    }
}

// --- Contenus lus a la demande ---------------------------------------------------

/// Un fichier de la cle, tel que la cle le portait a son enregistrement.
struct Fiche {
    numero: u32,
    volume: (u64, u64),
    element: Element,
    etendues: SpinLock<Option<Arc<Vec<(u64, u32)>>>>,
}

static FICHES: SpinLock<BTreeMap<u64, Arc<Fiche>>> = SpinLock::new(BTreeMap::new());
static PROCHAINE_FICHE: AtomicU64 = AtomicU64::new(1);

fn adosse(noeud: usize, numero: u32, volume: (u64, u64), element: &Element) -> u64 {
    let id = PROCHAINE_FICHE.fetch_add(1, Ordering::Relaxed);
    FICHES.lock().insert(id, Arc::new(Fiche { numero, volume, element: element.clone(), etendues: SpinLock::new(None) }));
    backing::register_cle(noeud, id, element.octets as usize);
    id
}

/// Lit le contenu designe par `id`. Rend le nombre d'octets lus : moins que
/// demande si la cle n'est plus la.
pub fn lit_contenu(id: u64, decalage: usize, sortie: &mut [u8]) -> usize {
    let Some(fiche) = FICHES.lock().get(&id).cloned() else { return 0 };
    let Some(mut cle) = Cle::pour_lire(fiche.numero) else { return 0 };
    let connues = fiche.etendues.lock().clone();
    let etendues = match connues {
        Some(e) => e,
        None => {
            let lues = Fichiers::ouvre(&mut cle, fiche.volume.0, fiche.volume.1).and_then(|mut f| f.etendues(&fiche.element));
            let Ok(lues) = lues else { return 0 };
            let lues = Arc::new(lues);
            *fiche.etendues.lock() = Some(lues.clone());
            lues
        }
    };
    let bloc = cle.taille_bloc;
    let voulu = sortie.len().min((fiche.element.octets as usize).saturating_sub(decalage));
    let (mut fait, mut avant) = (0usize, 0usize);
    for &(lba, n) in etendues.iter() {
        let taille = n as usize * bloc;
        while fait < voulu && decalage + fait >= avant && decalage + fait < avant + taille {
            let dans = decalage + fait - avant;
            let reste = (voulu - fait).min(taille - dans);
            let (premier, intra) = (lba + (dans / bloc) as u64, dans % bloc);
            if intra == 0 && reste >= bloc {
                let entier = reste - reste % bloc;
                if !cle.lit(premier, &mut sortie[fait..fait + entier]) { return fait; }
                fait += entier;
            } else {
                let mut b = alloc::vec![0u8; bloc];
                if !cle.lit(premier, &mut b) { return fait; }
                let k = reste.min(bloc - intra);
                sortie[fait..fait + k].copy_from_slice(&b[intra..intra + k]);
                fait += k;
            }
        }
        avant += taille;
        if fait == voulu { break; }
    }
    fait
}

// --- Ce que l'interface voit -----------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Etat { Prete, AFormater, LectureSeule, Systeme, AutreSysteme, Ejectee, Occupee, Erreur }

impl Etat {
    const fn cle(self) -> &'static str {
        match self {
            Etat::Prete => "prete",
            Etat::AFormater => "a-formater",
            Etat::LectureSeule => "lecture-seule",
            Etat::Systeme => "systeme",
            Etat::AutreSysteme => "autre-systeme",
            Etat::Ejectee => "ejectee",
            Etat::Occupee => "occupee",
            Etat::Erreur => "erreur",
        }
    }
}

#[derive(Clone)]
struct Vue { numero: u32, etat: Etat, nom: String, total: u64, libres: u64, message: String }

static VUES: SpinLock<Vec<Vue>> = SpinLock::new(Vec::new());
static INVENTAIRE: SpinLock<(Vec<Port>, Vec<Appareil>)> = SpinLock::new((Vec::new(), Vec::new()));
/// Octets ecrits et a ecrire par l'operation en cours.
static FAITS: AtomicU64 = AtomicU64::new(0);
static A_FAIRE: AtomicU64 = AtomicU64::new(0);

/// Avance a chaque changement visible d'une cle : les fenetres Fichiers se
/// repeignent alors.
static AFFICHAGE: AtomicU64 = AtomicU64::new(0);
pub fn generation_affichage() -> u64 { AFFICHAGE.load(Ordering::Acquire) }

fn publie(numero: u32, change: impl FnOnce(&mut Vue)) {
    AFFICHAGE.fetch_add(1, Ordering::Release);
    let mut vues = VUES.lock();
    if let Some(v) = vues.iter_mut().find(|v| v.numero == numero) { return change(v); }
    let mut v = Vue { numero, etat: Etat::Occupee, nom: String::new(), total: 0, libres: 0, message: String::new() };
    change(&mut v);
    vues.push(v);
}

/// `/proc/bouchaud/usb` : ports, appareils, cles.
pub fn releve() -> Vec<u8> {
    if let Some(i) = xhci::inventaire_usb() { *INVENTAIRE.lock() = i; }
    let (ports, appareils) = INVENTAIRE.lock().clone();
    let mut t = xhci::inventaire::releve(&ports, &appareils);
    for v in VUES.lock().iter() {
        let total = A_FAIRE.load(Ordering::Relaxed);
        let progres = if v.etat == Etat::Occupee && total != 0 { FAITS.load(Ordering::Relaxed) * 100 / total } else { 0 };
        let _ = writeln!(t, "cle={}\t{}\t{}\t{}\t{}\t{}\t{}", v.numero, v.etat.cle(), v.total, v.libres, progres.min(100), v.nom, v.message);
    }
    t.into_bytes()
}

// --- Demandes ----------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Demande {
    Formate(u32, String),
    Ejecte(u32),
    Remonte(u32),
}

static DEMANDES: SpinLock<Vec<Demande>> = SpinLock::new(Vec::new());

/// Une demande du gestionnaire USB : operation, numero de la cle, nom voulu. Le
/// bureau a deja verifie qui la fait (`gui::client`). Faux : mal formee, ou cle
/// inconnue.
pub fn demande(charge: &[u8]) -> bool {
    let [op, a, b, c, d, nom @ ..] = charge else { return false };
    let numero = u32::from_le_bytes([*a, *b, *c, *d]);
    if *op == 4 {
        // Le bureau ouvre le dossier lui-meme, a son prochain tour.
        let Some(d) = dossier(numero) else { return false };
        *A_OUVRIR.lock() = Some(d);
        return true;
    }
    let Some(ancien) = VUES.lock().iter().find(|v| v.numero == numero && v.etat != Etat::Occupee).map(|v| v.nom.clone()) else { return false };
    let demande = match (op, core::str::from_utf8(nom)) {
        // Le clic est passe par le bureau : la personne l'accepte sur le panneau du noyau.
        (1, Ok(nom)) if nom.len() <= 64 => return question::efface(question::Effacement::Cle(numero, ancien, nom.to_string())),
        (2, _) => Demande::Ejecte(numero),
        (3, _) => Demande::Remonte(numero),
        _ => return false,
    };
    DEMANDES.lock().push(demande);
    true
}

/// La personne a accepte. Un numero ne sert qu'une fois : une cle echangee depuis n'est
/// pas effacee a la place de l'autre.
pub fn formate(numero: u32, nom: String) -> bool {
    if !VUES.lock().iter().any(|v| v.numero == numero && v.etat != Etat::Occupee) { return false; }
    DEMANDES.lock().push(Demande::Formate(numero, nom));
    true
}

fn sous(fs: &ramfs::FileSystem, mut noeud: usize, racine: usize) -> bool {
    for _ in 0..64 {
        if noeud == racine { return true; }
        if noeud == 0 || noeud >= fs.nodes.len() { return false; }
        noeud = fs.nodes[noeud].parent;
    }
    false
}

static A_OUVRIR: SpinLock<Option<String>> = SpinLock::new(None);

/// Le dossier que le gestionnaire USB demande d'ouvrir.
pub fn prends_ouverture() -> Option<String> { A_OUVRIR.lock().take() }

/// Le dossier d'une cle montee.
fn dossier(numero: u32) -> Option<String> {
    VUES.lock().iter().find(|v| v.numero == numero && matches!(v.etat, Etat::Prete | Etat::LectureSeule | Etat::Erreur) && !v.nom.is_empty())
        .map(|v| format!("{RACINE}/{}", v.nom))
}

// --- Quand travailler ---------------------------------------------------------------

/// Noeud de `/media` une fois qu'une cle est montee.
static MEDIA: AtomicUsize = AtomicUsize::new(usize::MAX);
static MODIFICATIONS: AtomicU64 = AtomicU64::new(0);
static DERNIERE_MODIFICATION_MS: AtomicU64 = AtomicU64::new(0);
static ECRITES: AtomicU64 = AtomicU64::new(0);
static BRANCHEMENTS_VUS: AtomicU64 = AtomicU64::new(u64::MAX);
static AU_TRAVAIL: AtomicBool = AtomicBool::new(false);
/// Un fichier encore ouvert attend d'etre ferme pour etre ecrit.
static EN_ATTENTE: AtomicBool = AtomicBool::new(false);

/// Le noeud `idx` vient de changer. Appele par le RAMFS, son verrou tenu.
pub fn note_modification(fs: &ramfs::FileSystem, idx: usize) {
    let media = MEDIA.load(Ordering::Relaxed);
    if media == usize::MAX || !sous(fs, idx, media) { return; }
    DERNIERE_MODIFICATION_MS.store(crate::kernel::timer::monotonic_ms(), Ordering::Relaxed);
    MODIFICATIONS.fetch_add(1, Ordering::Release);
}

pub fn sous_racine(idx: usize) -> bool {
    let media = MEDIA.load(Ordering::Relaxed);
    media != usize::MAX && sous(&ramfs::fs(), idx, media)
}

/// Ecrit maintenant la cle qui porte ce noeud, fichiers ouverts compris. Faux :
/// la cle ne porte pas l'etat du noeud (retiree, pleine, protegee, en erreur).
/// Un dossier n'est enregistre que si tout ce qu'il contient l'est.
pub fn synchronise(idx: usize) -> bool {
    let mut montages = MONTAGES.lock();
    let porteuse = {
        let fs = ramfs::fs();
        montages.iter().position(|m| sous(&fs, idx, m.racine))
    };
    let Some(m) = porteuse.and_then(|i| montages.get_mut(i)).filter(|m| !m.lecture_seule) else { return false };
    let _ = enregistre(m, true);
    let trouves = parcourt(m);
    let dedans = if idx == m.racine { String::new() } else {
        let Some((c, _)) = trouves.iter().find(|(_, t)| t.noeud == idx) else { return false };
        c.clone()
    };
    trouves.iter().filter(|(c, _)| dedans.is_empty() || c.strip_prefix(dedans.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/')))
        .all(|(c, t)| m.connus.get(c).is_some_and(|k| inchange(k, t)))
}

/// Ce que porte la cle ou se trouve `chemin`, pour `statfs` : secteurs pris et
/// secteurs en tout. `None` : ce chemin n'est pas sur une cle.
pub fn occupation(chemin: &str) -> Option<(u64, u64)> {
    let nom = chemin.strip_prefix(RACINE)?.strip_prefix('/')?.split('/').next()?;
    let vues = VUES.lock();
    let v = vues.iter().find(|v| v.nom == nom)?;
    Some((v.total.saturating_sub(v.libres) / 512, v.total / 512))
}

/// A chaque tour du bureau : lance le travail s'il y en a. Rend dans combien de
/// millisecondes repasser, ou `None` si seul un branchement peut en creer.
pub fn tour() -> Option<u64> {
    let maintenant = crate::kernel::timer::monotonic_ms();
    let calme = maintenant.saturating_sub(DERNIERE_MODIFICATION_MS.load(Ordering::Relaxed)) >= CALME_MS;
    let a_ecrire = MODIFICATIONS.load(Ordering::Acquire) != ECRITES.load(Ordering::Acquire) || EN_ATTENTE.load(Ordering::Relaxed);
    let travail = BRANCHEMENTS_VUS.load(Ordering::Relaxed) != xhci::generation_usb()
        || !DEMANDES.lock().is_empty() || (a_ecrire && calme);
    if travail && !AU_TRAVAIL.swap(true, Ordering::AcqRel) && !crate::kernel::task::spawn_noyau(fil, "cles-usb") {
        AU_TRAVAIL.store(false, Ordering::Release);
    }
    (MEDIA.load(Ordering::Relaxed) != usize::MAX || travail).then_some(500)
}

fn fil() -> ! {
    {
        let mut montages = MONTAGES.lock();
        let vue = xhci::generation_usb();
        if BRANCHEMENTS_VUS.load(Ordering::Relaxed) != vue && suit_les_branchements(&mut montages, BRANCHEMENTS_VUS.load(Ordering::Relaxed) == u64::MAX) {
            BRANCHEMENTS_VUS.store(vue, Ordering::Relaxed);
        }
        let demandes = core::mem::take(&mut *DEMANDES.lock());
        for d in demandes { execute(&mut montages, d); }
        let modifs = MODIFICATIONS.load(Ordering::Acquire);
        if modifs != ECRITES.load(Ordering::Acquire) || EN_ATTENTE.load(Ordering::Relaxed) {
            let mut attend = false;
            for m in montages.iter_mut() { attend |= enregistre(m, false); }
            // Un fichier ouvert se reessaie au calme suivant, pas en boucle.
            EN_ATTENTE.store(attend, Ordering::Relaxed);
            if attend { DERNIERE_MODIFICATION_MS.store(crate::kernel::timer::monotonic_ms(), Ordering::Relaxed); }
            ECRITES.store(modifs, Ordering::Release);
        }
        for m in montages.iter() { relache(m); }
        crate::kernel::partage::balaie();
    }
    AU_TRAVAIL.store(false, Ordering::Release);
    crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
    crate::kernel::task::exit_current(0)
}

// --- Monter et demonter ---------------------------------------------------------------

/// Ce que la cle porte, d'apres ce montage.
#[derive(Clone)]
struct Connu { noeud: usize, dossier: bool, version: u64, fiche: u64 }

struct Montage {
    numero: u32,
    nom: String,
    racine: usize,
    volume: (u64, u64),
    lecture_seule: bool,
    /// Chemin relatif -> element.
    connus: BTreeMap<String, Connu>,
    /// Derniere erreur d'ecriture, deja annoncee.
    erreur: Option<String>,
}

static MONTAGES: SleepMutex<Vec<Montage>> = SleepMutex::new(Vec::new());

fn joint(dossier: &str, nom: &str) -> String {
    if dossier.is_empty() { nom.to_string() } else { format!("{dossier}/{nom}") }
}
fn separe(chemin: &str) -> (&str, &str) { chemin.rsplit_once('/').unwrap_or(("", chemin)) }

/// Deux chemins que FAT confond (casse, caracteres remplaces) ont la meme cle.
fn cle_fat(chemin: &str) -> String {
    chemin.split('/').map(|s| fichiers::nom_permis(s).unwrap_or_default().to_lowercase()).collect::<Vec<_>>().join("/")
}
fn chemin_fat(chemin: &str) -> String {
    chemin.split('/').map(|s| fichiers::nom_permis(s).unwrap_or_default()).collect::<Vec<_>>().join("/")
}

fn go(octets: u64) -> String {
    let (n, u) = if octets >= 1_000_000_000 { (octets / 100_000_000, "Go") } else { (octets / 100_000, "Mo") };
    format!("{},{} {}", n / 10, n % 10, u)
}

/// Compare les supports presents aux montages. Faux : pilote occupe, a refaire.
fn suit_les_branchements(montages: &mut Vec<Montage>, demarrage: bool) -> bool {
    let Some((ports, appareils)) = xhci::inventaire_usb() else { return false };
    *INVENTAIRE.lock() = (ports, appareils.clone());
    let _ = media(&mut ramfs::fs());
    let presents: Vec<&Appareil> = appareils.iter().filter(|a| a.support != 0).collect();
    let partis: Vec<Vue> = {
        let mut vues = VUES.lock();
        let partis = vues.iter().filter(|v| !presents.iter().any(|a| a.support == v.numero)).cloned().collect();
        vues.retain(|v| presents.iter().any(|a| a.support == v.numero));
        partis
    };
    for v in partis {
        let mut perdu = false;
        if let Some(i) = montages.iter().position(|m| m.numero == v.numero) {
            let m = montages.remove(i);
            perdu = reste_a_ecrire(&m);
            demonte(m);
        }
        crate::serial_println!("BOUCHAUD_CLE_RETIREE numero={} ejectee={} perdu={}", v.numero, (v.etat == Etat::Ejectee) as u8, perdu as u8);
        if perdu {
            notifications::pose(Icone::Alerte, "Cl\u{e9} retir\u{e9}e trop t\u{f4}t",
                "Les derni\u{e8}res modifications n'ont pas \u{e9}t\u{e9} enregistr\u{e9}es", Cible::Usb);
        } else {
            notifications::pose(Icone::Stockage, "Cl\u{e9} USB retir\u{e9}e", &v.nom, Cible::Aucune);
        }
    }
    for a in presents {
        if VUES.lock().iter().any(|v| v.numero == a.support) { continue; }
        publie(a.support, |v| v.total = a.octets);
        monte(montages, a.support, &a.nom);
        if demarrage { continue; }
        let v = VUES.lock().iter().find(|v| v.numero == a.support).cloned();
        let Some(v) = v else { continue };
        let (titre, detail, cible) = match v.etat {
            Etat::Prete | Etat::LectureSeule => ("Cl\u{e9} USB pr\u{ea}te", format!("{} \u{b7} {} libres sur {}", v.nom, go(v.libres), go(v.total)), Cible::Dossier(format!("{RACINE}/{}", v.nom))),
            Etat::AFormater => ("Cl\u{e9} USB \u{e0} formater", format!("{} \u{b7} {}", a.nom, v.message), Cible::Usb),
            Etat::AutreSysteme => ("Cl\u{e9} d\u{e9}marrable branch\u{e9}e", String::from("Elle porte un autre Bouchaud OS"), Cible::Usb),
            Etat::Systeme => ("Cl\u{e9} Bouchaud OS branch\u{e9}e", String::from("Elle est prot\u{e9}g\u{e9}e"), Cible::Usb),
            _ => ("Cl\u{e9} USB illisible", format!("{} \u{b7} {}", a.nom, v.message), Cible::Usb),
        };
        notifications::pose(Icone::Stockage, titre, &detail, cible);
    }
    true
}

fn monte(montages: &mut Vec<Montage>, numero: u32, modele: &str) {
    let resultat = essaie_de_monter(montages, numero, modele);
    let (etat, message) = match resultat {
        Ok(None) => (Etat::Prete, String::new()),
        Ok(Some(raison)) => (Etat::LectureSeule, String::from(raison)),
        Err((etat, message)) => (etat, message),
    };
    crate::serial_println!("BOUCHAUD_CLE_MONTAGE numero={} etat={} message={}", numero, etat.cle(), message);
    publie(numero, |v| {
        if v.nom.is_empty() { v.nom = modele.to_string(); }
        v.etat = etat;
        v.message = message;
    });
}

/// `Ok(Some(raison))` : montee en lecture seule.
fn essaie_de_monter(montages: &mut Vec<Montage>, numero: u32, modele: &str) -> Result<Option<&'static str>, (Etat, String)> {
    let erreur = |s: &str| (Etat::Erreur, String::from(s));
    let mut cle = Cle::pour_lire(numero).ok_or_else(|| erreur(RETIREE))?;
    let volume = match cle_format::examine(&mut cle) {
        Contenu::Fat32 { debut, blocs } => (debut, blocs),
        Contenu::SystemeBouchaud if autre_systeme(&mut cle) => return Err((Etat::AutreSysteme, String::from("Porte un autre Bouchaud OS"))),
        Contenu::SystemeBouchaud => return Err((Etat::Systeme, String::from("Porte Bouchaud OS"))),
        Contenu::Autre(f) => return Err((Etat::AFormater, format!("format {f} non pris en charge"))),
        Contenu::Vide => return Err((Etat::AFormater, String::from("aucun syst\u{e8}me de fichiers"))),
        Contenu::Illisible => return Err(erreur("La cl\u{e9} ne r\u{e9}pond pas")),
    };
    let mut raison = inscriptible(numero, false).err();
    let illisible = |_| erreur("Le contenu de la cl\u{e9} est ab\u{ee}m\u{e9}");
    let mut f = Fichiers::ouvre(&mut cle, volume.0, volume.1).map_err(illisible)?;
    let etiquette = f.etiquette().map_err(illisible)?;
    let (total, libres) = (f.total(), f.octets_libres().map_err(illisible)?);

    // Tout lire avant de creer quoi que ce soit.
    let mut elements: Vec<(String, Element)> = Vec::new();
    let mut a_lire = alloc::vec![(String::new(), f.racine(), 0usize)];
    let mut vus = BTreeSet::new();
    while let Some((chemin, premier, profondeur)) = a_lire.pop() {
        // Un dossier qui se contient lui-meme tournerait sans fin.
        if !vus.insert(premier) { continue; }
        let Ok(liste) = f.liste(premier) else {
            raison = raison.or(Some("Un dossier est ab\u{ee}m\u{e9} : lecture seule"));
            continue;
        };
        for e in liste {
            if elements.len() >= ELEMENTS_MAX || (e.dossier && profondeur >= PROFONDEUR_MAX) {
                raison = raison.or(Some("Trop d'\u{e9}l\u{e9}ments : affichage partiel, lecture seule"));
                break;
            }
            let c = joint(&chemin, &e.nom);
            if e.dossier { a_lire.push((c.clone(), e.premier, profondeur + 1)); }
            elements.push((c, e));
        }
    }
    elements.sort_by(|a, b| a.0.cmp(&b.0));

    let voulu = if etiquette.is_empty() { modele } else { &etiquette };
    let nom = {
        let pris: Vec<&str> = montages.iter().map(|m| m.nom.as_str()).collect();
        super::noms::nom_libre(voulu, &pris)
    };
    let nom = if ramfs::Node::nom_acceptable(&nom) { nom } else { format!("cle-{numero}") };
    let mut connus = BTreeMap::new();
    let mut fs = ramfs::fs();
    let refus = |_| erreur("Impossible de cr\u{e9}er le dossier de la cl\u{e9}");
    let media = media(&mut fs).map_err(refus)?;
    if let Some(reste) = fs.find_child(media, &nom) { let _ = fs.retire_arbre(reste); }
    let racine = fs.mkdir_at(media, &nom).map_err(refus)?;
    // A la personne connectee, et a elle seule.
    fs.nodes[racine].mode = 0o700;
    for (chemin, e) in &elements {
        let (dossier, feuille) = separe(chemin);
        let parent = if dossier.is_empty() { racine } else {
            match connus.get(dossier) { Some(Connu { noeud, dossier: true, .. }) => *noeud, _ => continue }
        };
        let cree = if e.dossier { fs.mkdir_at(parent, feuille) } else { fs.touch_at(parent, feuille) };
        let Ok(i) = cree else {
            raison = raison.or(Some("Un nom de la cl\u{e9} n'est pas repr\u{e9}sentable : lecture seule"));
            continue;
        };
        fs.nodes[i].mode = if e.dossier { 0o700 } else { 0o600 };
        let fiche = if e.dossier || e.octets == 0 { 0 } else { adosse(i, numero, volume, e) };
        connus.insert(chemin.clone(), Connu { noeud: i, dossier: e.dossier, version: fs.nodes[i].version, fiche });
    }
    if raison.is_some() {
        fs.nodes[racine].mode = 0o500;
        for c in connus.values() { fs.nodes[c.noeud].mode = if c.dossier { 0o500 } else { 0o400 }; }
    }
    drop(fs);
    crate::serial_println!("BOUCHAUD_CLE_MONTEE numero={} elements={} total={} libres={} lecture_seule={}",
        numero, connus.len(), total, libres, raison.is_some() as u8);
    publie(numero, |v| { v.nom = nom.clone(); v.total = total; v.libres = libres; });
    montages.push(Montage { numero, nom, racine, volume, lecture_seule: raison.is_some(), connus, erreur: None });
    MEDIA.store(media, Ordering::Relaxed);
    Ok(raison)
}

/// `/media`, cree au besoin : le raccourci « Cles USB » de Fichiers y mene meme
/// sans cle.
fn media(fs: &mut ramfs::FileSystem) -> Result<usize, &'static str> {
    if let Some(i) = fs.resolve(RACINE, 0) { return Ok(i); }
    let i = fs.mkdir_at(0, &RACINE[1..])?;
    fs.nodes[i].mode = 0o755;
    Ok(i)
}

fn demonte(m: Montage) {
    let _ = ramfs::fs().retire_arbre(m.racine);
    // Sorti de la cle mais pas encore recopie : l'original y est reste, et ce
    // noeud n'a plus de contenu a montrer.
    for c in m.connus.values().filter(|c| c.fiche != 0 && backing::cle(c.noeud) == Some(c.fiche)) {
        let _ = ramfs::fs().retire_arbre(c.noeud);
    }
    AFFICHAGE.fetch_add(1, Ordering::Release);
    FICHES.lock().retain(|_, f| f.numero != m.numero);
}

// --- Ecrire ce qui a change --------------------------------------------------------------

struct Trouve { noeud: usize, dossier: bool, version: u64, fiche: u64, octets: usize }

fn parcourt(m: &Montage) -> BTreeMap<String, Trouve> {
    let fs = ramfs::fs();
    let mut sortie = BTreeMap::new();
    let mut a_lire = alloc::vec![(String::new(), m.racine)];
    while let Some((chemin, dossier)) = a_lire.pop() {
        for i in fs.enfants(dossier) {
            let n = &fs.nodes[i];
            let c = joint(&chemin, n.name_str());
            // Un lien ou une prise n'existe pas en FAT.
            let est_dossier = match n.kind { NodeKind::Dir => true, NodeKind::File => false, _ => continue };
            if est_dossier && c.matches('/').count() < PROFONDEUR_MAX { a_lire.push((c.clone(), i)); }
            let octets = backing::disk_len(i).unwrap_or(n.taille_logique());
            sortie.insert(c, Trouve { noeud: i, dossier: est_dossier, version: n.version, fiche: backing::cle(i).unwrap_or(0), octets });
        }
    }
    sortie
}

fn inchange(c: &Connu, t: &Trouve) -> bool {
    c.dossier == t.dossier && (c.dossier || (c.fiche != 0 && c.fiche == t.fiche) || (c.noeud == t.noeud && c.version == t.version))
}

fn reste_a_ecrire(m: &Montage) -> bool {
    if m.lecture_seule { return false; }
    let trouves = parcourt(m);
    trouves.len() != m.connus.len() || trouves.iter().any(|(c, t)| !m.connus.get(c).is_some_and(|k| inchange(k, t)))
}

fn raison(e: Erreur) -> &'static str {
    match e {
        Erreur::PlusDAmas => "La cl\u{e9} est pleine",
        Erreur::VolumeTropGrand => "Fichier de plus de 4 Go : FAT32 ne le permet pas",
        Erreur::NomInvalide => "Nom refus\u{e9} par le format de la cl\u{e9}",
        Erreur::EcritureRefusee => "La cl\u{e9} a refus\u{e9} l'\u{e9}criture",
        Erreur::LectureRefusee => "Lecture impossible",
        _ => "Le contenu de la cl\u{e9} est ab\u{ee}m\u{e9}",
    }
}

/// Ecrit la difference et tient l'interface au courant. Vrai : un fichier encore
/// ouvert reste a ecrire. `tout` : ecrit aussi les fichiers ouverts (ejection).
fn enregistre(m: &mut Montage, tout: bool) -> bool {
    if m.lecture_seule || !reste_a_ecrire(m) { return false; }
    publie(m.numero, |v| { v.etat = Etat::Occupee; v.message = String::from("\u{c9}criture en cours"); });
    let debut = crate::kernel::timer::monotonic_ms();
    let resultat = modifie(m, tout);
    let numero = m.numero;
    A_FAIRE.store(0, Ordering::Relaxed);
    match resultat {
        Ok(b) => {
            crate::serial_println!("BOUCHAUD_CLE_ECRITE numero={} fichiers={} dossiers={} renommes={} supprimes={} octets={} ms={} attend={}",
                numero, b.fichiers, b.dossiers, b.renommes, b.supprimes, b.octets, crate::kernel::timer::monotonic_ms() - debut, b.attend as u8);
            publie(numero, |v| { v.etat = Etat::Prete; v.libres = b.libres; v.message.clear(); });
            if b.octets >= ANNONCE_OCTETS || m.erreur.is_some() {
                notifications::pose(Icone::Stockage, "Enregistr\u{e9} sur la cl\u{e9}",
                    &format!("{} \u{b7} {} libres", m.nom, go(b.libres)), Cible::Dossier(format!("{RACINE}/{}", m.nom)));
            }
            m.erreur = None;
            b.attend
        }
        Err(e) => {
            crate::serial_println!("BOUCHAUD_CLE_ECRITURE_ECHEC numero={} raison={}", numero, e);
            // Une cle partie a deja son annonce, faite par `suit_les_branchements`.
            if xhci::cle_geometrie(numero).is_none() { return false; }
            publie(numero, |v| { v.etat = Etat::Erreur; v.message = e.clone(); });
            if m.erreur.as_ref() != Some(&e) {
                notifications::pose(Icone::Alerte, "\u{c9}criture sur la cl\u{e9} impossible", &e, Cible::Usb);
            }
            m.erreur = Some(e);
            false
        }
    }
}

#[derive(Default)]
struct Bilan { fichiers: usize, dossiers: usize, renommes: usize, supprimes: usize, octets: u64, libres: u64, attend: bool }

fn modifie(m: &mut Montage, tout: bool) -> Result<Bilan, String> {
    inscriptible(m.numero, false)?;
    let mut cle = Cle::pour_ecrire(m.numero).ok_or(RETIREE)?;
    let mut f = Fichiers::ouvre(&mut cle, m.volume.0, m.volume.1).map_err(raison)?;
    let t = crate::arch::x86_64::rtc::maintenant_lisse();
    f.horodatage = fichiers::horodatage(t.year, t.month, t.day, t.hour, t.minute, t.second);
    f.commence().map_err(raison)?;
    let mut b = Bilan::default();
    let fait = applique(m, &mut f, &mut b, tout);
    // Fermer proprement meme apres un echec : ce qui a ete pose doit tenir.
    let ferme = f.acheve().map_err(raison);
    b.libres = f.octets_libres().unwrap_or(0);
    fait?;
    ferme?;
    allege(m, &mut f);
    Ok(b)
}

fn applique(m: &mut Montage, f: &mut Fichiers<Cle>, b: &mut Bilan, tout: bool) -> Result<(), String> {
    let trouves = parcourt(m);

    // 1. Renommer sur place : le meme element, dans le meme dossier.
    let deplaces: Vec<(String, String)> = m.connus.iter()
        .filter(|(ancien, _)| !trouves.contains_key(*ancien))
        .filter_map(|(ancien, c)| {
            let (neuf, _) = trouves.iter().find(|(n, t)| {
                t.dossier == c.dossier && t.noeud == c.noeud && (c.dossier || inchange(c, t))
                    && separe(n).0 == separe(ancien).0 && !m.connus.contains_key(*n)
            })?;
            Some((ancien.clone(), neuf.clone()))
        }).collect();
    for (ancien, neuf) in deplaces {
        let (dossier, nom) = separe(&ancien);
        renomme(m, f, &ancien, &neuf)?;
        b.renommes += 1;
    }

    // Sorti de la cle (corbeille, autre dossier) : son contenu quitte la cle
    // AVANT que l'original n'y soit efface.
    let restees: BTreeSet<u64> = trouves.values().map(|t| t.fiche).collect();
    for (chemin, c) in m.connus.iter() {
        if c.fiche == 0 || restees.contains(&c.fiche) || backing::cle(c.noeud) != Some(c.fiche) { continue; }
        let _tenu = crate::kernel::partage::reference(c.noeud);
        if !super::atelier::rend_modifiable(c.noeud) {
            return Err(format!("{} : trop gros pour \u{ea}tre d\u{e9}plac\u{e9}", separe(chemin).1));
        }
    }

    // 2. Supprimer. Un contenu dont un autre nom depend encore (deplace vers un
    //    autre dossier) attend d'avoir ete recopie.
    let encore_lues: BTreeSet<u64> = trouves.iter()
        .filter(|(c, t)| t.fiche != 0 && !m.connus.get(*c).is_some_and(|k| k.fiche == t.fiche))
        .map(|(_, t)| t.fiche).collect();
    let retenu = |m: &Montage, c: &str| {
        let prefixe = format!("{c}/");
        m.connus.iter().any(|(k, v)| (k == c || k.starts_with(&prefixe)) && encore_lues.contains(&v.fiche))
    };
    // BOUCHAUD_CLE_REMPLACE_V1 -- Deplace, puis remplace au meme endroit : ecrire
    // le nouveau rendrait les amas que la copie de l'ancien va lire. Il cede son
    // nom d'abord, puis disparait avec les autres une fois recopie.
    let cedent: Vec<String> = m.connus.iter()
        .filter(|(c, k)| trouves.get(*c).is_some_and(|t| t.dossier != k.dossier || (!k.dossier && !inchange(k, t))) && retenu(m, c))
        .map(|(c, _)| c.clone()).collect();
    for c in cedent {
        // Parti avec le dossier au-dessus.
        if !m.connus.contains_key(&c) { continue; }
        let mut n = 0;
        let libre = loop {
            let essai = joint(separe(&c).0, &format!("bouchaud-ancien-{n}.tmp"));
            if !m.connus.contains_key(&essai) && !trouves.contains_key(&essai) { break essai; }
            n += 1;
        };
        renomme(m, f, &c, &libre)?;
    }
    let mut tard = Vec::new();
    let disparus: Vec<String> = m.connus.iter().filter(|(c, k)| !trouves.get(*c).is_some_and(|t| t.dossier == k.dossier))
        .map(|(c, _)| c.clone()).collect();
    for c in disparus {
        // Le dossier au-dessus, supprime, a deja tout emporte.
        if !m.connus.contains_key(&c) { continue; }
        if retenu(m, &c) { tard.push(c) } else { supprime(m, f, b, &c)?; }
    }

    // 3. Les dossiers, parents d'abord (l'ordre des chemins le garantit).
    let mut noms: BTreeMap<String, String> = m.connus.keys().map(|c| (cle_fat(c), c.clone())).collect();
    let mut soucis: Option<String> = None;
    let a_faire: Vec<(&String, &Trouve)> = trouves.iter().filter(|(c, t)| !m.connus.get(*c).is_some_and(|k| inchange(k, t))).collect();
    A_FAIRE.store(a_faire.iter().map(|(_, t)| t.octets as u64).sum(), Ordering::Relaxed);
    FAITS.store(0, Ordering::Relaxed);
    for (chemin, t) in a_faire {
        let (dossier, nom) = separe(chemin);
        // Deux noms distincts ici, le meme sur la cle : le second ecraserait le
        // premier. On le dit, on n'ecrit pas.
        if noms.get(&cle_fat(chemin)).is_some_and(|autre| autre != chemin) {
            soucis = Some(format!("{nom} : ce nom existe d\u{e9}j\u{e0} sur la cl\u{e9}"));
            continue;
        }
        let Ok(parent) = f.repertoire(&chemin_fat(dossier)) else { continue };
        if t.dossier {
            f.pose_dossier(parent, nom).map_err(|e| format!("{} : {}", nom, raison(e)))?;
            m.connus.insert(chemin.clone(), Connu { noeud: t.noeud, dossier: true, version: t.version, fiche: 0 });
            b.dossiers += 1;
        } else {
            let ouverts = crate::kernel::partage::etat(t.noeud).is_some_and(|(o, p, _)| o + p != 0);
            if ouverts && !tout { b.attend = true; continue; }
            let _tenu = crate::kernel::partage::reference(t.noeud);
            let numero = m.numero;
            let mut deja = 0;
            let r = f.pose_fichier(parent, nom, t.octets as u64,
                &mut |ou, tampon| {
                    let mut n = 0;
                    while n < tampon.len() {
                        match backing::read_at(t.noeud, ou as usize + n, &mut tampon[n..]) { 0 => return false, k => n += k }
                    }
                    true
                },
                &mut |faits| {
                    FAITS.fetch_add(faits - deja, Ordering::Relaxed);
                    deja = faits;
                    xhci::cle_geometrie(numero).is_some()
                });
            match r {
                Ok(()) => {}
                // Le fichier a raccourci pendant la copie : au prochain passage.
                Err(Erreur::LectureRefusee) if ramfs::fs().nodes[t.noeud].version != t.version => { b.attend = true; continue; }
                Err(e @ (Erreur::VolumeTropGrand | Erreur::NomInvalide)) => { soucis = Some(format!("{} : {}", nom, raison(e))); continue; }
                Err(e) => return Err(format!("{} : {}", nom, raison(e))),
            }
            m.connus.insert(chemin.clone(), Connu { noeud: t.noeud, dossier: false, version: t.version, fiche: 0 });
            b.fichiers += 1;
            b.octets += t.octets as u64;
        }
        noms.insert(cle_fat(chemin), chemin.clone());
    }

    // 4. Ce qui attendait d'avoir ete recopie. Un souci plus haut le retient :
    //    on ne retire pas l'original d'une copie qui n'a pas eu lieu.
    if soucis.is_none() && !b.attend {
        for c in tard { if m.connus.contains_key(&c) { supprime(m, f, b, &c)?; } }
    }
    soucis.map_or(Ok(()), Err)
}

/// Renomme sur la cle, dans le meme dossier ; ce qu'on en sait suit.
fn renomme(m: &mut Montage, f: &mut Fichiers<Cle>, ancien: &str, neuf: &str) -> Result<(), String> {
    let (dossier, nom) = separe(ancien);
    let r = f.repertoire(&chemin_fat(dossier)).map_err(raison)?;
    f.renomme(r, &fichiers::nom_permis(nom).unwrap_or_default(), separe(neuf).1).map_err(|e| format!("{} : {}", neuf, raison(e)))?;
    let prefixe = format!("{ancien}/");
    let suivent: Vec<String> = m.connus.keys().filter(|k| *k == ancien || k.starts_with(&prefixe)).cloned().collect();
    for k in suivent {
        if let Some(c) = m.connus.remove(&k) { m.connus.insert(format!("{neuf}{}", &k[ancien.len()..]), c); }
    }
    Ok(())
}

fn supprime(m: &mut Montage, f: &mut Fichiers<Cle>, b: &mut Bilan, chemin: &str) -> Result<(), String> {
    let (dossier, nom) = separe(chemin);
    let r = f.repertoire(&chemin_fat(dossier)).map_err(raison)?;
    match f.supprime(r, &fichiers::nom_permis(nom).unwrap_or_default()) {
        Ok(n) => b.supprimes += n,
        Err(Erreur::CheminIntrouvable) => {}
        Err(e) => return Err(format!("{} : {}", nom, raison(e))),
    }
    let prefixe = format!("{chemin}/");
    m.connus.retain(|k, _| k != chemin && !k.starts_with(&prefixe));
    Ok(())
}

/// Rend la memoire des fichiers poses dont personne ne se sert : leur contenu se
/// relira sur la cle.
fn allege(m: &mut Montage, f: &mut Fichiers<Cle>) {
    let candidats: Vec<String> = m.connus.iter().filter(|(_, c)| !c.dossier && c.fiche == 0).map(|(k, _)| k.clone()).collect();
    for chemin in candidats {
        let Ok(Some(e)) = f.element(&chemin_fat(&chemin)) else { continue };
        let Some(c) = m.connus.get_mut(&chemin) else { continue };
        if e.octets == 0 { continue; }
        // Recopie depuis un autre endroit de la cle, qui vient d'etre efface : son
        // contenu se lit desormais ici.
        if backing::cle(c.noeud).is_some() {
            if backing::disk_len(c.noeud) == Some(e.octets as usize) && ramfs::fs().nodes[c.noeud].version == c.version {
                c.fiche = adosse(c.noeud, m.numero, m.volume, &e);
            }
            continue;
        }
        let rendu;
        {
            let mut fs = ramfs::fs();
            let n = &fs.nodes[c.noeud];
            if !n.used || n.kind != NodeKind::File || n.version != c.version || n.taille_logique() != e.octets as usize
                || backing::is_disk_backed(c.noeud)
                || crate::kernel::partage::etat(c.noeud).is_some_and(|(o, p, _)| o + p != 0)
            {
                continue;
            }
            rendu = core::mem::take(&mut fs.nodes[c.noeud].content);
            if fs.nodes[c.noeud].creux != 0 {
                fs.nodes[c.noeud].creux = 0;
                crate::kernel::partage::abandonne(c.noeud);
            }
            c.fiche = adosse(c.noeud, m.numero, m.volume, &e);
        }
        drop(rendu);
    }
}

/// Rend la memoire d'un contenu relu en entier (copie depuis la cle) et reste
/// tel que la cle le porte.
fn relache(m: &Montage) {
    for c in m.connus.values().filter(|c| c.fiche != 0) {
        if backing::is_disk_backed(c.noeud) { continue; }
        let Some(fiche) = FICHES.lock().get(&c.fiche).cloned() else { continue };
        let rendu;
        {
            let mut fs = ramfs::fs();
            let n = &fs.nodes[c.noeud];
            if !n.used || n.kind != NodeKind::File || n.version != c.version || n.taille_logique() != fiche.element.octets as usize
                || !sous(&fs, c.noeud, m.racine)
                || crate::kernel::partage::etat(c.noeud).is_some_and(|(o, p, _)| o + p != 0)
            {
                continue;
            }
            rendu = core::mem::take(&mut fs.nodes[c.noeud].content);
            if fs.nodes[c.noeud].creux != 0 {
                fs.nodes[c.noeud].creux = 0;
                crate::kernel::partage::abandonne(c.noeud);
            }
            backing::register_cle(c.noeud, c.fiche, fiche.element.octets as usize);
        }
        drop(rendu);
    }
}

// --- Les demandes du gestionnaire -----------------------------------------------------------

fn execute(montages: &mut Vec<Montage>, d: Demande) {
    crate::serial_println!("BOUCHAUD_CLE_DEMANDE {:?}", d);
    let modele = |numero: u32| INVENTAIRE.lock().1.iter().find(|a| a.support == numero).map_or(String::from("Cl\u{e9} USB"), |a| a.nom.clone());
    match d {
        Demande::Formate(numero, nom) => {
            publie(numero, |v| { v.etat = Etat::Occupee; v.message = String::from("Formatage en cours"); });
            let r = formate_la_cle(montages, numero, &nom);
            crate::serial_println!("BOUCHAUD_CLE_FORMATEE numero={} resultat={}", numero, r.err().unwrap_or("ok"));
            publie(numero, |v| v.nom.clear());
            monte(montages, numero, &modele(numero));
            match r {
                Ok(()) => {
                    let v = VUES.lock().iter().find(|v| v.numero == numero).cloned();
                    if let Some(v) = v {
                        notifications::pose(Icone::Stockage, "Cl\u{e9} format\u{e9}e",
                            &format!("{} \u{b7} {} libres", v.nom, go(v.libres)), Cible::Dossier(format!("{RACINE}/{}", v.nom)));
                    }
                }
                Err(e) => {
                    if xhci::cle_geometrie(numero).is_some() { publie(numero, |v| v.message = String::from(e)); }
                    notifications::pose(Icone::Alerte, "Formatage impossible", e, Cible::Usb);
                }
            }
        }
        Demande::Ejecte(numero) => {
            if let Some(i) = montages.iter().position(|m| m.numero == numero) {
                let _ = enregistre(&mut montages[i], true);
                if reste_a_ecrire(&montages[i]) {
                    notifications::pose(Icone::Alerte, "Ne retirez pas la cl\u{e9}",
                        montages[i].erreur.as_deref().unwrap_or("Des fichiers sont encore en cours d'\u{e9}criture"), Cible::Usb);
                    return;
                }
                demonte(montages.remove(i));
            }
            publie(numero, |v| { v.etat = Etat::Ejectee; v.message = String::from("Vous pouvez la retirer"); });
            crate::serial_println!("BOUCHAUD_CLE_EJECTEE numero={}", numero);
            let nom = VUES.lock().iter().find(|v| v.numero == numero).map_or(String::new(), |v| v.nom.clone());
            notifications::pose(Icone::Stockage, "Vous pouvez retirer la cl\u{e9}", &nom, Cible::Aucune);
        }
        Demande::Remonte(numero) => {
            if let Some(m) = montages.iter_mut().find(|m| m.numero == numero) {
                let _ = enregistre(m, true);
            } else {
                publie(numero, |v| { v.etat = Etat::Occupee; v.nom.clear(); });
                monte(montages, numero, &modele(numero));
            }
        }
    }
}

/// Efface la cle et y pose un volume FAT32 neuf. La personne l'a confirme dans
/// le gestionnaire, nom et taille de la cle sous les yeux.
fn formate_la_cle(montages: &mut Vec<Montage>, numero: u32, nom: &str) -> Result<(), &'static str> {
    inscriptible(numero, true)?;
    let mut cle = Cle::pour_ecrire(numero).ok_or(RETIREE)?;
    if let Some(i) = montages.iter().position(|m| m.numero == numero) { demonte(montages.remove(i)); }
    let alea = (crate::kernel::timer::monotonic_ns() as u32).rotate_left(11) ^ crate::kernel::abi::unix_time() as u32;
    cle_format::formate(&mut cle, nom, alea.max(1)).map(|_| ())
}
