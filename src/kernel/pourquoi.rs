//! BOUCHAUD_POURQUOI_V1, cote noyau : qui a modifie chaque document, et ce que
//! chaque programme a echange sur Internet, jour par jour. Le recit et ses regles :
//! `bouchaud_agent_core::pourquoi`.
//!
//! Garde a cote des documents, donc chiffre avec eux : ces listes disent des noms
//! de fichiers. Lisible par le systeme seul, efface avec les donnees.

use alloc::{format, string::String, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::{AcqRel, Acquire, Relaxed, Release}};
use bouchaud_agent_core::pourquoi::{qui, Auteurs, Internet};
use crate::fs::ramfs::{self, FileSystem, NodeKind};
use crate::kernel::{sync::SpinLock, task};

const DOSSIER: &str = ".pourquoi";
const PERIODE_MS: u64 = 2_000;
const ECRITURE_MS: u64 = 20_000;
const A_RANGER_MAX: usize = 1_000;

static AUTEURS: SpinLock<Auteurs> = SpinLock::new(Auteurs::neufs());
static INTERNET: SpinLock<Internet> = SpinLock::new(Internet::neuf());
/// (fichier, programme, image) constates sous le verrou du systeme de fichiers :
/// leur chemin se lit plus tard, renommage fait.
static A_RANGER: SpinLock<Vec<(usize, u32, String)>> = SpinLock::new(Vec::new());
/// Le dernier constate : un programme qui ecrit mille fois ne coute qu'une lecture.
static DERNIER: AtomicU64 = AtomicU64::new(u64::MAX);
static CHARGE: AtomicBool = AtomicBool::new(false);
static ECRIT: AtomicBool = AtomicBool::new(false);
static CHANGE: AtomicBool = AtomicBool::new(false);

fn maintenant_s() -> i64 { crate::kernel::abi::realtime_ns_ancree().map_or(0, |ns| (ns / 1_000_000_000) as i64) }

fn jour_local(s: i64) -> i64 { (s + crate::arch::x86_64::fuseau::decalage_paris_s(s)).div_euclid(86_400) }

/// Le contenu de ce fichier vient de changer. Appele sous le verrou du systeme de
/// fichiers, a chaque ecriture.
pub fn constate(fs: &FileSystem, idx: usize) {
    if fs.nodes[idx].kind != NodeKind::File || fs.est_anonyme(idx) { return; }
    let Some(t) = task::try_current() else { return };
    let marque = (idx as u64) << 32 | t.process.pid as u64;
    if DERNIER.swap(marque, Relaxed) == marque { return; }
    let Some(image) = t.process.metadata.try_lock().map(|m| m.name.clone()) else { return };
    // Les fils du noyau deplacent les fichiers pour lui-meme, sauf ces deux-la.
    if t.noyau && image != "desktop" && image != "commande" { return; }
    let mut v = A_RANGER.lock();
    if v.len() < A_RANGER_MAX && !v.iter().any(|(i, p, _)| (*i, *p) == (idx, t.process.pid)) { v.push((idx, t.process.pid, image)); }
}

/// Un document de la personne : dans son dossier, rien de cache, pas une application.
fn document(chemin: &str) -> bool {
    chemin.starts_with("/home/") && !chemin.starts_with("/home/atelier/Applications/") && !chemin.contains("/.")
}

fn range() {
    let vus = core::mem::take(&mut *A_RANGER.lock());
    DERNIER.store(u64::MAX, Relaxed);
    let nommes: Vec<(String, String)> = {
        let fs = ramfs::fs();
        vus.into_iter().filter(|(i, _, _)| fs.nodes[*i].used && fs.nodes[*i].kind == NodeKind::File)
            .filter_map(|(i, _, image)| Some((ramfs::path_string(&fs, i), qui(&image)?))).filter(|(c, _)| document(c)).collect()
    };
    let maintenant = maintenant_s();
    if !nommes.is_empty() {
        let mut a = AUTEURS.lock();
        for (chemin, qui) in &nommes { a.note(chemin, qui, maintenant); }
        CHANGE.store(true, Release);
    }
    let jour = jour_local(maintenant);
    for (image, ou, recus, emis) in crate::net::connexions::nouveaux_octets() {
        let Some(qui) = qui(&image) else { continue };
        INTERNET.lock().ajoute(jour, &qui, &ou, recus, emis, maintenant);
        CHANGE.store(true, Release);
    }
}

/// Le dossier personnel garde sur le disque ses fichiers de plus de 64 Kio : leur
/// contenu se lit sans le verrou.
fn texte_garde(nom: &str) -> Option<String> {
    let f = {
        let fs = ramfs::fs();
        let racine = fs.resolve(crate::fs::atelier::RACINE, 0)?;
        fs.find_child(fs.find_child(racine, DOSSIER)?, nom)?
    };
    crate::fs::backing::contenu(f).map(|c| String::from_utf8_lossy(&c).into_owned())
}

/// Le dossier personnel arrive apres le bureau, ou apres le mot de passe.
fn charge() -> bool {
    if CHARGE.load(Acquire) { return true; }
    if !crate::fs::atelier::pret() { return false; }
    let (auteurs, internet) = (texte_garde("fichiers").unwrap_or_default(), texte_garde("internet").unwrap_or_default());
    if CHARGE.swap(true, AcqRel) { return true; }
    AUTEURS.lock().importe(&auteurs);
    INTERNET.lock().importe(&internet);
    crate::serial_println!("BOUCHAUD_POURQUOI_LU fichiers={} internet={}", auteurs.lines().count(), internet.lines().count());
    true
}

/// A chaque tour du bureau.
pub fn tour(maintenant_ms: u64) {
    static PROCHAIN_MS: AtomicU64 = AtomicU64::new(0);
    static ECRITURE: AtomicU64 = AtomicU64::new(0);
    if maintenant_ms < PROCHAIN_MS.load(Relaxed) { return; }
    PROCHAIN_MS.store(maintenant_ms + PERIODE_MS, Relaxed);
    range();
    if !charge() || !CHANGE.load(Acquire) || maintenant_ms < ECRITURE.load(Relaxed) || ECRIT.swap(true, AcqRel) { return; }
    ECRITURE.store(maintenant_ms + ECRITURE_MS, Relaxed);
    CHANGE.store(false, Release);
    if !task::spawn_noyau(fil, "pourquoi") { ECRIT.store(false, Release); CHANGE.store(true, Release); }
}

fn fil() -> ! {
    if let Err(e) = garde() { crate::serial_println!("BOUCHAUD_POURQUOI_NON_ECRIT raison={}", e); }
    ECRIT.store(false, Release);
    task::exit_current(0)
}

fn garde() -> Result<(), &'static str> {
    let textes = [("fichiers", AUTEURS.lock().exporte()), ("internet", INTERNET.lock().exporte())];
    let mut fs = ramfs::fs();
    let racine = fs.resolve(crate::fs::atelier::RACINE, 0).ok_or("dossier personnel absent")?;
    let dossier = match fs.find_child(racine, DOSSIER) {
        Some(d) => d,
        None => fs.mkdir_at(racine, DOSSIER)?,
    };
    (fs.nodes[dossier].uid, fs.nodes[dossier].gid, fs.nodes[dossier].mode) = (0, 0, 0o700);
    for (nom, texte) in &textes {
        // Un fichier neuf prend la place de l'ancien, sous une seule prise.
        let ancien = fs.find_child(dossier, nom);
        let f = fs.touch_at(dossier, ".neuf")?;
        (fs.nodes[f].uid, fs.nodes[f].gid, fs.nodes[f].mode) = (0, 0, 0o600);
        fs.write_node(f, texte);
        if let Some(a) = ancien { fs.libere_noeud(a); }
        fs.nodes[f].set_name(nom);
        fs.touche(f);
    }
    Ok(())
}

/// La personne supprime les donnees de cette application.
pub fn oublie(application: &str) {
    AUTEURS.lock().oublie(application);
    INTERNET.lock().oublie(application);
    CHANGE.store(true, Release);
}

/// `pourquoi [internet [hier] | FICHIER]`
pub fn raconte(argv: &[&str], cwd: usize) -> Result<String, String> {
    // Sans ce qui est garde sur le disque, « personne ne l'a modifie » serait faux.
    let debut = crate::kernel::timer::monotonic_ms();
    while crate::platform::pc::installation::montage_en_cours() && !crate::fs::atelier::pret() && crate::kernel::timer::monotonic_ms() - debut < 5_000 {
        task::sleep_ticks(1);
    }
    if !charge() && crate::fs::atelier::attendu() { return Err(String::from("votre dossier personnel n'est pas ouvert : réessayez dans un instant")); }
    range();
    let maintenant = maintenant_s();
    match argv {
        [] => {
            let recents = AUTEURS.lock().recents(maintenant);
            Ok(if recents.is_empty() { String::from("Aucun document n'a changé depuis que ce suivi existe.\n") } else { format!("Vos derniers documents modifiés :\n{recents}") })
        }
        ["internet", quand @ ..] => {
            let jour = jour_local(maintenant);
            let (jour, nom) = match quand { ["hier", ..] => (jour - 1, "Hier"), ["avant-hier", ..] => (jour - 2, "Avant-hier"), _ => (jour, "Aujourd'hui") };
            Ok(INTERNET.lock().raconte(jour, nom))
        }
        // Un nom avec des espaces arrive en plusieurs mots.
        mots => {
            let demande = mots.join(" ");
            let chemin = {
                let fs = ramfs::fs();
                let i = fs.resolve(&demande, cwd).ok_or_else(|| format!("{demande} : ce fichier n'existe pas"))?;
                ramfs::path_string(&fs, i)
            };
            Ok(format!("{chemin}\n  {}\n", phrase(&chemin)))
        }
    }
}

fn phrase(chemin: &str) -> String {
    let dit = AUTEURS.lock().raconte(chemin, maintenant_s());
    match dit {
        Some(d) => format!("{d} Pour revenir à une version d'avant : Fichiers, « Versions d'avant »."),
        None if !document(chemin) => String::from("Ce n'est pas un de vos documents : le système ne suit que votre dossier personnel."),
        None => String::from("Personne ne l'a modifié depuis que ce suivi existe."),
    }
}

/// Pour la page Historique des Reglages.
pub fn lignes(t: &mut String) {
    let maintenant = maintenant_s();
    t.push_str(&INTERNET.lock().lignes(jour_local(maintenant)));
    t.push_str(&AUTEURS.lock().lignes(maintenant));
}

/// `/proc/bouchaud/pourquoi`, pour Fichiers : `chemin TAB phrase`.
pub fn releve() -> Vec<u8> {
    range();
    let maintenant = maintenant_s();
    let a = AUTEURS.lock();
    let mut t = String::new();
    for l in a.exporte().lines() {
        let Some(chemin) = l.splitn(5, '\t').nth(4) else { continue };
        if let Some(d) = a.raconte(chemin, maintenant) { t.push_str(&format!("{chemin}\t{d}\n")); }
    }
    t.into_bytes()
}
