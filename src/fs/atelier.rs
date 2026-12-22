//! BOUCHAUD_ATELIER_DURABLE_V1 -- l'atelier de developpement survit au redemarrage.
//!
//! Sur un systeme INSTALLE (partition STATE montee), `/home/atelier` -- depots,
//! reglages de l'IDE, sessions des outils -- est relu du disque au demarrage et
//! y retourne apres chaque periode de calme, sur `fsync`, `sync` et a l'arret.
//! Les blocs des volumes RustRover / Rust y sont gardes : le PC miroir ne sert
//! plus qu'a fournir un bloc jamais vu. Format et preuves : `atelier_format.rs`.
//!
//! Les arbres `CACHEDIR.TAG` (le `target` de Cargo) sont gardes tant que
//! l'ensemble tient dans `budget_caches_atelier` (un huitieme de la RAM, 1 Gio
//! au plus), un arbre entier ou rien : un
//! redemarrage ne refait pas toute la compilation. Hors du disque : `.cache`,
//! les arbres etiquetes au-dela du plafond, et le verrou d'instance de l'IDE.
//! Aucune ecriture hors du volume STATE, aucune si la relecture n'a pas ete
//! complete.

use super::atelier_format::{self as format, Entree, Etendue, Superbloc, SECTEUR};
use super::ramfs::{fs, FileSystem, NodeKind};
use crate::drivers::bloc::{self, Volume};
use crate::kernel::sync::SleepMutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering::*};

pub const RACINE: &str = "/home/atelier";
/// Secteurs de la zone `/persist`, a la fin du meme volume : jamais touches.
const RESERVE_PERSIST: u64 = 262_144;
/// La table entiere est reecrite a chaque commit : plus de calme que `/persist`.
const CALME_MS: u64 = 3_000;
const PLAFOND_MS: u64 = 30_000;
/// Reste copie en memoire SOUS le verrou du RAMFS (quelques millisecondes) :
/// la transaction aboutit meme si des fichiers changent sans arret.
const COPIE_SOUS_VERROU: usize = 32 << 20;

const ABSENT: u8 = 0;
const PRET: u8 = 1;
const ECHEC: u8 = 2;
static ETAT: AtomicU8 = AtomicU8::new(ABSENT);
static RACINE_NOEUD: AtomicUsize = AtomicUsize::new(usize::MAX);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static ECRITE: AtomicU64 = AtomicU64::new(0);

/// Noeud de la racine une fois relue, `usize::MAX` avant.
#[inline]
pub fn racine_noeud() -> usize { RACINE_NOEUD.load(Relaxed) }

/// Une modification sous [`RACINE`] vient d'avoir lieu.
#[inline]
pub fn note_modification() { GENERATION.fetch_add(1, Release); }

pub fn pret() -> bool { ETAT.load(Acquire) == PRET }

// --- disque ------------------------------------------------------------------

fn lit(lba: u64, octets: usize) -> Option<Vec<u8>> {
    let n = octets.div_ceil(SECTEUR);
    let mut v = Vec::new();
    v.try_reserve_exact(n * SECTEUR).ok()?;
    v.resize(n * SECTEUR, 0);
    if n != 0 && bloc::lit(Volume::DONNEES, lba, n, &mut v).blocs() != n {
        return None;
    }
    v.truncate(octets);
    Some(v)
}

fn ecrit(lba: u64, octets: &[u8]) -> bool {
    let entiers = octets.len() / SECTEUR;
    let (tete, fin) = octets.split_at(entiers * SECTEUR);
    if entiers != 0 && bloc::ecrit(Volume::DONNEES, lba, entiers, tete).blocs() != entiers {
        return false;
    }
    if fin.is_empty() {
        return true;
    }
    let mut s = [0u8; SECTEUR];
    s[..fin.len()].copy_from_slice(fin);
    bloc::ecrit(Volume::DONNEES, lba + entiers as u64, 1, &s).blocs() == 1
}

/// STATE est monte, assez grand, en secteurs de 512 octets.
fn disque_utilisable() -> bool {
    let d = bloc::descripteur(Volume::DONNEES);
    crate::platform::pc::installation::systeme_monte()
        && d.taille_bloc == SECTEUR
        && format::tient(d.blocs, RESERVE_PERSIST)
}

// --- cache des blocs de volume -------------------------------------------------

static CACHE: SleepMutex<Option<Vec<Option<format::Bande>>>> = SleepMutex::new(None);

fn avec_cache<R>(f: impl FnOnce(&mut Vec<Option<format::Bande>>) -> R) -> Option<R> {
    if !disque_utilisable() {
        return None;
    }
    let mut garde = CACHE.lock();
    if garde.is_none() {
        let mut t = Vec::with_capacity(format::CACHE_BANDES);
        for i in 0..format::CACHE_BANDES {
            t.push(format::Bande::decode(&lit(format::bande_lba(i), SECTEUR)?));
        }
        crate::serial_println!("ATELIER_CACHE bandes={}/{}", t.iter().flatten().count(), t.len());
        *garde = Some(t);
    }
    garde.as_mut().map(f)
}

pub fn cache_contient(empreinte: &[u8]) -> bool {
    avec_cache(|t| t.iter().flatten().any(|b| b.empreinte == empreinte)).unwrap_or(false)
}

/// Octets tels que lus : l'appelant verifie l'empreinte signee.
pub fn cache_lit(empreinte: &[u8], octets: usize) -> Option<Vec<u8>> {
    avec_cache(|t| {
        let i = t.iter().position(|b| b.is_some_and(|b| b.empreinte == empreinte && b.octets as usize == octets))?;
        lit(format::bande_lba(i) + 8, octets)
    })?
}

/// Garde un bloc DEJA verifie. Un echec ne coute qu'un telechargement futur.
/// `sert` : les empreintes a ne chasser qu'en dernier.
pub fn cache_ecrit(empreinte: &[u8], octets: &[u8], sert: &dyn Fn(&[u8; 32]) -> bool) {
    if octets.len() > format::CACHE_OCTETS_MAX {
        return;
    }
    let ok = avec_cache(|t| {
        // Meme empreinte, contenu a remplacer : la meme bande. Une autre
        // laisserait deux versions sur le disque au prochain demarrage.
        let i = t.iter().position(|b| b.is_some_and(|b| b.empreinte == empreinte))
            .unwrap_or_else(|| format::bande_a_remplacer(t, sert));
        let lba = format::bande_lba(i);
        // L'en-tete precedent ne doit pas decrire le nouveau contenu.
        t[i] = None;
        let rang = t.iter().flatten().map(|b| b.rang).max().unwrap_or(0) + 1;
        let mut e = [0u8; 32];
        e.copy_from_slice(empreinte);
        let b = format::Bande { empreinte: e, octets: octets.len() as u32, rang };
        let ok = ecrit(lba, &[0u8; SECTEUR]) && ecrit(lba + 8, octets) && ecrit(lba, &b.encode());
        if ok {
            t[i] = Some(b);
        }
        ok
    });
    if ok == Some(false) {
        crate::serial_println!("ATELIER_CACHE ecriture_echouee");
    }
}

// --- transaction ---------------------------------------------------------------

struct Disque {
    emplacement: usize,
    generation: u64,
    /// Etendues de l'etat commis, table comprise.
    occupees: Vec<(u64, u64)>,
    /// Version de noeud -> contenu deja sur le disque. Une version n'est
    /// jamais reutilisee (`ramfs::Node::version`).
    connus: BTreeMap<u64, Etendue>,
}

static DISQUE: SleepMutex<Option<Disque>> = SleepMutex::new(None);

/// Un releve coherent de l'arborescence, sans les contenus.
struct Releve {
    entrees: Vec<Entree>,
    /// `(entree, noeud, version)` des fichiers non vides.
    fichiers: Vec<(usize, usize, u64)>,
    ignores: usize,
}

/// Octets de contenu d'un sous-arbre.
fn octets_arbre(systeme: &FileSystem, dossier: usize) -> u64 {
    let mut total = 0u64;
    let mut pile = vec![dossier];
    while let Some(d) = pile.pop() {
        for i in systeme.enfants(d) {
            let n = &systeme.nodes[i];
            if n.kind == NodeKind::Dir {
                pile.push(i);
            } else {
                total += n.taille_logique() as u64;
            }
        }
    }
    total
}

fn releve(systeme: &FileSystem, racine: usize) -> Releve {
    let mut r = Releve { entrees: Vec::new(), fichiers: Vec::new(), ignores: 0 };
    let mut pile = vec![(racine, String::new())];
    let mut caches_gardes = 0u64;
    let (_, _, trames) = crate::kernel::vmm::frame_stats();
    let budget = super::cache_jetable::budget_caches_atelier(trames as u64 * 4096);
    while let Some((dossier, prefixe)) = pile.pop() {
        for i in systeme.enfants(dossier) {
            let n = &systeme.nodes[i];
            let nom = n.name_str();
            let mut jetable = n.kind == NodeKind::Dir && prefixe.is_empty() && nom == ".cache";
            if n.kind == NodeKind::Dir && !jetable
                && systeme.find_child(i, super::cache_jetable::NOM_ETIQUETTE).is_some_and(|e| {
                    super::cache_jetable::est_etiquette(systeme.nodes[e].name_str(), &systeme.nodes[e].content)
                })
            {
                let taille = octets_arbre(systeme, i);
                if super::cache_jetable::garde_arbre_atelier(caches_gardes, taille, budget) {
                    caches_gardes += taille;
                } else {
                    jetable = true;
                }
            }
            // Le verrou d'instance de JetBrains nomme un PID du demarrage
            // courant. Relu plus tard, ce PID est celui d'un autre processus
            // vivant, et l'IDE refuse de s'ouvrir.
            let verrou = nom == ".lock" && prefixe.starts_with(".config/JetBrains/");
            if jetable || verrou || n.kind == NodeKind::Prise || nom.len() + prefixe.len() > 4000 || super::backing::is_disk_backed(i) {
                r.ignores += 1;
                continue;
            }
            let mut chemin = String::with_capacity(prefixe.len() + nom.len() + 1);
            chemin.push_str(&prefixe);
            if !prefixe.is_empty() {
                chemin.push('/');
            }
            chemin.push_str(nom);
            if format::copie_refusee(&chemin) {
                r.ignores += 1;
                continue;
            }
            let dossier = n.kind == NodeKind::Dir;
            let mode = if n.kind == NodeKind::Lien {
                n.mode | super::liens::MODE_LIEN
            } else {
                format::mode_identifiant(&chemin, dossier, n.mode)
            };
            if dossier {
                pile.push((i, chemin.clone()));
            } else if n.taille_logique() != 0 {
                r.fichiers.push((r.entrees.len(), i, n.version));
            }
            r.entrees.push(Entree {
                chemin, dossier, mode, uid: n.uid, gid: n.gid,
                mtime: n.mtime, mtime_ns: n.mtime_ns, contenu: Etendue::default(),
            });
        }
    }
    r
}

/// Ecrit l'etat courant. Nombre d'entrees, `SANS_ZONE` sans disque, -1 en echec.
pub fn synchronise() -> i64 {
    match ETAT.load(Acquire) {
        ABSENT => return super::persistance::SANS_ZONE,
        ECHEC => return super::persistance::REFUS_MONTAGE_INCOMPLET,
        _ => {}
    }
    let mut garde = DISQUE.lock();
    let Some(disque) = garde.as_mut() else { return -1 };
    let generation = GENERATION.load(Acquire);
    if ECRITE.load(Acquire) == generation {
        return 0;
    }
    let debut = crate::kernel::timer::monotonic_ms();
    match transaction(disque) {
        Ok((entrees, ecrits, octets)) => {
            ECRITE.fetch_max(generation, AcqRel);
            let ms = crate::kernel::timer::monotonic_ms().saturating_sub(debut);
            if disque.generation <= 8 || disque.generation % 32 == 0 || ms > 1000 {
                crate::serial_println!("ATELIER_COMMIT generation={} entrees={} ecrits={} octets={} ms={}",
                    disque.generation, entrees, ecrits, octets, ms);
            }
            entrees as i64
        }
        Err(raison) => {
            crate::serial_println!("ATELIER_ECHEC raison={}", raison);
            -1
        }
    }
}

fn copie(contenu: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut v = Vec::new();
    v.try_reserve_exact(contenu.len()).map_err(|_| "memoire")?;
    v.extend_from_slice(contenu);
    Ok(v)
}

/// Ecrit un contenu dans l'espace libre de la transaction.
fn depose(libre: &mut format::Allocateur, c: &[u8]) -> Result<Etendue, &'static str> {
    let lba = libre.alloue(format::secteurs(c.len())).ok_or("zone_pleine")?;
    if !ecrit(format::ZONE_DEBUT + lba, c) {
        return Err("ecriture");
    }
    Ok(Etendue { lba, octets: c.len() as u64, somme: format::somme(c) })
}

/// Lecture et ecriture d'un gros fichier : une tranche a la fois.
const TRANCHE: usize = 1 << 20;

/// Comme `depose`, pour un gros fichier (BOUCHAUD_GROS_FICHIERS_V1), page par
/// page et sans verrou. `None` : ce n'en est pas un, ou il a change pendant la
/// copie ; le tour suivant le reprendra.
fn depose_gros(libre: &mut format::Allocateur, noeud: usize, version: u64) -> Result<Option<Etendue>, &'static str> {
    let taille_si_intact = || {
        let systeme = fs();
        systeme.nodes.get(noeud).filter(|n| n.used && n.version == version && n.creux != 0).map(|n| n.creux)
    };
    if taille_si_intact().is_none() {
        return Ok(None);
    }
    // Tenir le noeud, puis verifier que c'est toujours lui.
    let _reference = crate::kernel::partage::reference(noeud);
    let Some(taille) = taille_si_intact() else { return Ok(None) };
    let lba = libre.alloue(format::secteurs(taille)).ok_or("zone_pleine")?;
    let mut tampon = copie(&[])?;
    tampon.try_reserve_exact(TRANCHE).map_err(|_| "memoire")?;
    let mut somme = format::Somme::default();
    for debut in (0..taille).step_by(TRANCHE) {
        tampon.resize(TRANCHE.min(taille - debut), 0);
        crate::kernel::partage::lit_creux(noeud, debut, &mut tampon);
        somme.ajoute(&tampon);
        if !ecrit(format::ZONE_DEBUT + lba + (debut / SECTEUR) as u64, &tampon) {
            return Err("ecriture");
        }
    }
    Ok(taille_si_intact().map(|_| Etendue { lba, octets: taille as u64, somme: somme.fin() }))
}

/// Relit un gros fichier en pages neuves, somme verifiee.
fn relit_gros(e: &Etendue) -> Result<crate::kernel::partage::PagesNeuves, &'static str> {
    let taille = e.octets as usize;
    let mut pages = crate::kernel::partage::PagesNeuves::alloue(taille).ok_or("memoire")?;
    let mut somme = format::Somme::default();
    for debut in (0..taille).step_by(TRANCHE) {
        let c = lit(format::ZONE_DEBUT + e.lba + (debut / SECTEUR) as u64, TRANCHE.min(taille - debut)).ok_or("contenu_illisible")?;
        somme.ajoute(&c);
        pages.remplit(debut, &c);
    }
    if somme.fin() != e.somme { Err("contenu_somme") } else { Ok(pages) }
}

fn transaction(disque: &mut Disque) -> Result<(usize, usize, usize), &'static str> {
    let racine = racine_noeud();
    let mut libre = format::Allocateur::depuis(disque.occupees.clone()).ok_or("etendues")?;
    // Les etendues ecrites ici ne deviennent « connues » qu'au commit.
    let mut neufs: BTreeMap<u64, Etendue> = BTreeMap::new();
    let mut octets = 0;
    let mut tour = 0;
    // Les gros contenus partent sans le verrou du RAMFS ; on recommence
    // jusqu'a ce que le reste tienne dans une copie prise avec le releve. Une
    // reference Git ne precede donc jamais l'objet qu'elle nomme.
    let mut entrees = loop {
        let systeme = fs();
        let mut r = releve(&systeme, racine);
        let manquants: Vec<_> = r.fichiers.iter().copied()
            .filter(|f| !disque.connus.contains_key(&f.2) && !neufs.contains_key(&f.2)).collect();
        let reste: usize = manquants.iter().map(|f| systeme.nodes[f.1].taille_logique()).sum();
        // Assez peu : releve et contenus viennent du MEME instant.
        let mut copies = Vec::new();
        let dernier = reste <= COPIE_SOUS_VERROU && manquants.iter().all(|f| systeme.nodes[f.1].creux == 0);
        if dernier {
            for &(_, noeud, version) in &manquants {
                copies.push((version, copie(&systeme.nodes[noeud].content)?));
            }
        }
        drop(systeme);
        if dernier {
            for (version, c) in copies {
                octets += c.len();
                let e = depose(&mut libre, &c)?;
                neufs.insert(version, e);
            }
            for &(e, _, version) in &r.fichiers {
                r.entrees[e].contenu = *neufs.get(&version).or_else(|| disque.connus.get(&version)).ok_or("version")?;
            }
            disque.connus.append(&mut neufs.clone());
            let vivantes: BTreeMap<u64, Etendue> = r.fichiers.iter().filter_map(|f| disque.connus.get_key_value(&f.2)).map(|(k, v)| (*k, *v)).collect();
            break (r, vivantes);
        }
        tour += 1;
        if tour > 40 {
            return Err("modifications_continues");
        }
        for (_, noeud, version) in manquants {
            if let Some(e) = depose_gros(&mut libre, noeud, version)? {
                octets += e.octets as usize;
                neufs.insert(version, e);
                continue;
            }
            let c = {
                let systeme = fs();
                match systeme.nodes.get(noeud) {
                    Some(n) if n.used && n.version == version && n.creux == 0 => copie(&n.content)?,
                    _ => continue,
                }
            };
            octets += c.len();
            let e = depose(&mut libre, &c)?;
            neufs.insert(version, e);
        }
    };
    let (releve, vivantes) = (&mut entrees.0, &entrees.1);
    let table = format::encode_table(&releve.entrees).ok_or("trop_d_entrees")?;
    let lba = libre.alloue(format::secteurs(table.len())).ok_or("zone_pleine")?;
    if !ecrit(format::ZONE_DEBUT + lba, &table) || !bloc::vidange_aboutie(Volume::DONNEES) {
        return Err("table");
    }
    let s = Superbloc {
        generation: disque.generation + 1,
        table_lba: lba,
        table_octets: table.len() as u32,
        entrees: releve.entrees.len() as u32,
        somme_table: format::somme(&table),
    };
    let place = 1 - disque.emplacement;
    if !ecrit(format::ZONE_DEBUT + format::EMPLACEMENTS[place], &s.encode()) || !bloc::vidange_aboutie(Volume::DONNEES) {
        // Le superbloc a peut-etre atteint le disque : on ne sait plus quel
        // etat est commis, donc plus ce qui est libre. Plus rien n'est ecrit.
        ETAT.store(ECHEC, Release);
        return Err("superbloc_incertain");
    }
    let mut occupees: Vec<(u64, u64)> = vivantes.values().map(|e| (e.lba, format::secteurs(e.octets as usize))).collect();
    occupees.push((lba, format::secteurs(table.len())));
    *disque = Disque { emplacement: place, generation: s.generation, occupees, connus: entrees.1.clone() };
    Ok((s.entrees as usize, neufs.len(), octets))
}

// --- demarrage -----------------------------------------------------------------

/// Relit la zone puis lance l'ecriture differee. Appele par le fil de montage,
/// apres `/persist` : le bureau n'attend jamais.
pub fn demarre() {
    static LANCE: AtomicBool = AtomicBool::new(false);
    if LANCE.swap(true, AcqRel) {
        return;
    }
    if !disque_utilisable() {
        crate::serial_println!("ATELIER_ABSENT blocs={}", bloc::descripteur(Volume::DONNEES).blocs);
        return;
    }
    let debut = crate::kernel::timer::monotonic_ms();
    match monte() {
        Ok((disque, fichiers, octets)) => {
            crate::serial_println!("ATELIER_MONTE generation={} entrees={} octets={} ms={}",
                disque.generation, fichiers, octets, crate::kernel::timer::monotonic_ms().saturating_sub(debut));
            *DISQUE.lock() = Some(disque);
            ECRITE.store(GENERATION.load(Acquire), Release);
            ETAT.store(PRET, Release);
            crate::kernel::task::spawn_noyau(fil, "atelier-durable");
        }
        Err(raison) => {
            ETAT.store(ECHEC, Release);
            crate::serial_println!("ATELIER_MONTAGE_ECHEC raison={} consequence=disque_preserve", raison);
        }
    }
    #[cfg(volume_rr)]
    super::volume_rr::charge_depuis_le_cache();
}

fn monte() -> Result<(Disque, usize, usize), &'static str> {
    let racine = {
        let mut systeme = fs();
        let home = match systeme.resolve("/home", 0) {
            Some(i) => i,
            None => systeme.mkdir_at(0, "home")?,
        };
        match systeme.find_child(home, "atelier") {
            Some(i) if systeme.nodes[i].kind == NodeKind::Dir => i,
            Some(_) => return Err("racine"),
            None => {
                let i = systeme.mkdir_at(home, "atelier")?;
                systeme.nodes[i].mode = 0o700;
                systeme.nodes[i].uid = 0;
                systeme.nodes[i].gid = 0;
                i
            }
        }
    };
    let lit_place = |i: usize| lit(format::ZONE_DEBUT + format::EMPLACEMENTS[i], SECTEUR).ok_or("superbloc_illisible");
    let (a, b) = (lit_place(0)?, lit_place(1)?);
    let (emplacement, s) = match format::etat(&a, &b) {
        format::Etat::Valide(i, s) => (i, s),
        format::Etat::Abime => return Err("superblocs_abimes"),
        format::Etat::Neuf => {
            RACINE_NOEUD.store(racine, Release);
            return Ok((Disque { emplacement: 1, generation: 0, occupees: Vec::new(), connus: BTreeMap::new() }, 0, 0));
        }
    };
    let table = lit(format::ZONE_DEBUT + s.table_lba, s.table_octets as usize).ok_or("table_illisible")?;
    if format::somme(&table) != s.somme_table {
        return Err("table_somme");
    }
    let entrees = format::decode_table(&table, s.entrees as usize).ok_or("table_incoherente")?;
    let mut occupees = vec![(s.table_lba, format::secteurs(table.len()))];
    let mut connus = BTreeMap::new();
    let mut dossiers: BTreeMap<&str, usize> = BTreeMap::new();
    let mut octets = 0;
    for e in &entrees {
        let taille = e.contenu.octets as usize;
        let mut gros = None;
        let contenu = if taille > super::ramfs::SEUIL_GROS {
            gros = Some(relit_gros(&e.contenu)?);
            octets += taille;
            occupees.push((e.contenu.lba, format::secteurs(taille)));
            Vec::new()
        } else if taille == 0 { Vec::new() } else {
            let c = lit(format::ZONE_DEBUT + e.contenu.lba, taille).ok_or("contenu_illisible")?;
            if format::somme(&c) != e.contenu.somme {
                return Err("contenu_somme");
            }
            octets += taille;
            occupees.push((e.contenu.lba, format::secteurs(taille)));
            c
        };
        let (parent, nom) = match e.chemin.rsplit_once('/') {
            Some((p, nom)) => (*dossiers.get(p).ok_or("parent_absent")?, nom),
            None => (racine, e.chemin.as_str()),
        };
        let mut systeme = fs();
        let i = if e.dossier {
            match systeme.find_child(parent, nom) {
                Some(i) if systeme.nodes[i].kind == NodeKind::Dir => i,
                Some(_) => return Err("type"),
                None => systeme.mkdir_at(parent, nom)?,
            }
        } else {
            let i = systeme.touch_at(parent, nom)?;
            if systeme.nodes[i].kind != NodeKind::File {
                return Err("type");
            }
            if super::liens::est_lien(e.mode) {
                systeme.devient_lien(i, &contenu);
            } else {
                systeme.nodes[i].content = contenu;
                if let Some(pages) = gros.as_mut() {
                    if !crate::kernel::partage::adopte(&mut systeme, i, pages, taille) {
                        return Err("pages");
                    }
                }
                systeme.touche(i);
            }
            if taille != 0 {
                connus.insert(systeme.nodes[i].version, e.contenu);
            }
            i
        };
        let n = &mut systeme.nodes[i];
        (n.mode, n.uid, n.gid) = (e.mode & 0o7777, e.uid, e.gid);
        if e.dossier {
            dossiers.insert(&e.chemin, i);
        }
    }
    // Les dates en dernier : chaque creation a touche son dossier.
    {
        let mut systeme = fs();
        for e in &entrees {
            let i = if e.dossier { dossiers.get(e.chemin.as_str()).copied() } else {
                let (p, nom) = e.chemin.rsplit_once('/').map_or((Some(racine), e.chemin.as_str()),
                    |(p, nom)| (dossiers.get(p).copied(), nom));
                p.and_then(|p| systeme.find_child(p, nom))
            };
            if let Some(i) = i {
                let n = &mut systeme.nodes[i];
                (n.mtime, n.mtime_ns) = (e.mtime, e.mtime_ns);
            }
        }
    }
    format::Allocateur::depuis(occupees.clone()).ok_or("etendues_melees")?;
    RACINE_NOEUD.store(racine, Release);
    Ok((Disque { emplacement, generation: s.generation, occupees, connus }, entrees.len(), octets))
}

fn fil() -> ! {
    let ticks = crate::kernel::timer::TICKS_PER_SECOND.max(1);
    let (mut vue, mut vue_ms, mut depuis, mut reprise, mut delai) = (0, 0, None, 0, 5_000);
    loop {
        crate::kernel::task::sleep_ticks(ticks);
        // Un fichier remplace par `rename` ou retire par le bureau.
        crate::kernel::partage::balaie();
        let (g, t) = (GENERATION.load(Acquire), crate::kernel::timer::monotonic_ms());
        if g == ECRITE.load(Acquire) {
            depuis = None;
            continue;
        }
        if g != vue {
            (vue, vue_ms) = (g, t);
        }
        let retard = t.saturating_sub(*depuis.get_or_insert(t));
        if t < reprise || t.saturating_sub(vue_ms) < CALME_MS && retard < PLAFOND_MS {
            continue;
        }
        if synchronise() < 0 {
            if ETAT.load(Acquire) == ECHEC {
                crate::kernel::task::exit_current(1);
            }
            delai = (delai * 2).min(60_000);
            reprise = t + delai;
        } else {
            (depuis, reprise, delai) = (None, 0, 5_000);
        }
    }
}

/// `noeud` est-il sous [`RACINE`] ?
pub fn sous_racine(noeud: usize) -> bool {
    fs().racine_durable(noeud) == Some(super::ramfs::Durable::Atelier)
}

