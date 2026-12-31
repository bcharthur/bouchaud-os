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

use super::atelier_format::{self as format, Avant, Entree, Etendue, Superbloc, SECTEUR};
use super::{chiffrement, navigateur};
use super::durabilite::{Echec, Verdict};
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
const PLAFOND_MS: u64 = crate::fs::ecriture_differee::PLAFOND_MS;
/// Reste copie en memoire SOUS le verrou du RAMFS (quelques millisecondes) :
/// la transaction aboutit meme si des fichiers changent sans arret.
const COPIE_SOUS_VERROU: usize = 32 << 20;

const ABSENT: u8 = 0;
const PRET: u8 = 1;
const ECHEC: u8 = 2;
const LECTURE: u8 = 3;
/// Chiffre, il attend le mot de passe.
const FERME: u8 = 4;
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

/// Les zones de ce volume : les blocs gardes, puis l'atelier.
pub fn zones(blocs: u64) -> Option<[(u64, u64); 2]> {
    format::tient(blocs, RESERVE_PERSIST).then_some([(0, format::ZONE_DEBUT), (format::ZONE_DEBUT, format::ZONE_SECTEURS)])
}

pub fn pret() -> bool { ETAT.load(Acquire) == PRET }

/// Un disque porte le dossier personnel, et il n'est pas (encore) relu.
pub fn attendu() -> bool { !pret() && (crate::platform::pc::installation::montage_en_cours() || disque_utilisable()) }

/// BOUCHAUD_CHIFFREMENT_V1 : le volume attend son mot de passe.
pub fn ferme() -> bool { ETAT.load(Acquire) == FERME }

/// Ce qu'il porte n'est pas encore lisible, mais peut le devenir.
pub fn en_route() -> bool {
    match ETAT.load(Acquire) { FERME | LECTURE => true, ABSENT => attendu(), _ => false }
}

/// Sait-on deja si ce volume attend un mot de passe ?
pub fn connu() -> bool { ETAT.load(Acquire) != ABSENT }

/// Le chiffrement peut-il se proposer ?
pub fn chiffrable() -> bool { pret() && !chiffrement::actif() && super::chiffre_format::processeur() }

/// Attend la fin d'une relecture en cours, `ms` au plus. Vrai : la zone est la.
pub fn attend(ms: u64) -> bool {
    let fin = crate::kernel::timer::monotonic_ms() + ms;
    while ETAT.load(Acquire) == LECTURE && crate::kernel::timer::monotonic_ms() < fin {
        crate::kernel::task::sleep_ticks(1);
    }
    pret()
}

// --- disque ------------------------------------------------------------------

fn lit(lba: u64, octets: usize) -> Option<Vec<u8>> {
    let n = octets.div_ceil(SECTEUR);
    let mut v = Vec::new();
    v.try_reserve_exact(n * SECTEUR).ok()?;
    v.resize(n * SECTEUR, 0);
    if n != 0 && chiffrement::lit(lba, n, &mut v) != n {
        return None;
    }
    v.truncate(octets);
    Some(v)
}

fn ecrit(lba: u64, octets: &[u8]) -> bool {
    let entiers = octets.len() / SECTEUR;
    let (tete, fin) = octets.split_at(entiers * SECTEUR);
    if !chiffrement::ecrit(lba, tete) {
        return false;
    }
    if fin.is_empty() {
        return true;
    }
    let mut s = [0u8; SECTEUR];
    s[..fin.len()].copy_from_slice(fin);
    chiffrement::ecrit(lba + entiers as u64, &s)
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
    /// L'etat commis, `None` tant que la zone n'a jamais servi.
    commis: Option<Avant>,
    /// Les etats d'avant et leurs etendues, du plus ancien au plus recent.
    avant: Vec<(Avant, Vec<(u64, u64)>)>,
    /// Etendues de l'etat commis, table comprise.
    occupees: Vec<(u64, u64)>,
    /// Version de noeud -> contenu deja sur le disque. Une version n'est
    /// jamais reutilisee (`ramfs::Node::version`).
    connus: BTreeMap<u64, Etendue>,
}

static DISQUE: SleepMutex<Option<Disque>> = SleepMutex::new(None);

impl Disque {
    /// Tout ce qu'une transaction ne doit pas reecrire : l'etat commis, les etats
    /// d'avant, et les contenus que quelqu'un lit encore.
    fn tenues(&self) -> Vec<(u64, u64)> {
        let lus: Vec<(u64, u64)> = super::backing::contenus_tenus().iter().map(|e| (e.lba, format::secteurs(e.octets as usize))).collect();
        format::etendues_uniques(self.avant.iter().map(|a| a.1.as_slice()).chain([self.occupees.as_slice(), lus.as_slice()]))
    }

    /// Bascule sur `etat`. En echec, le superbloc a peut-etre atteint le disque :
    /// on ne sait plus quel etat est commis, donc plus ce qui est libre. Plus
    /// rien n'est ecrit.
    fn bascule(&mut self, etat: Avant, avant: Vec<(Avant, Vec<(u64, u64)>)>) -> Result<(), &'static str> {
        let mut cases = [Avant::default(); format::AVANT_MAX];
        for (case, a) in cases.iter_mut().zip(&avant) { *case = a.0; }
        let s = Superbloc {
            generation: self.generation + 1, table_lba: etat.table_lba, table_octets: etat.table_octets,
            entrees: etat.entrees, somme_table: etat.somme_table, date: etat.date, avant: cases,
            chiffree: chiffrement::actif(),
        };
        let place = 1 - self.emplacement;
        if !ecrit(format::ZONE_DEBUT + format::EMPLACEMENTS[place], &s.encode()) || !bloc::vidange_aboutie(Volume::DONNEES) {
            ETAT.store(ECHEC, Release);
            return Err("superbloc_incertain");
        }
        (self.emplacement, self.generation, self.commis, self.avant) = (place, s.generation, Some(etat), avant);
        super::avant::montre(self.avant.iter().map(|a| a.0));
        Ok(())
    }

    /// Plus de place : l'etat le plus ancien rend la sienne. Faux s'il n'y en a pas.
    fn oublie_le_plus_ancien(&mut self) -> Result<bool, &'static str> {
        let Some(commis) = self.commis.filter(|_| !self.avant.is_empty()) else { return Ok(false) };
        let parti = self.avant[0].0;
        self.bascule(commis, self.avant[1..].to_vec())?;
        crate::serial_println!("ATELIER_AVANT_OUBLIE date={} raison=place restent={}", parti.date, self.avant.len());
        Ok(true)
    }
}

/// La table d'un etat d'avant, si elle est encore entiere.
pub fn table_avant(a: &Avant) -> Option<Vec<Entree>> {
    let table = lit(format::ZONE_DEBUT + a.table_lba, a.table_octets as usize)?;
    if format::somme(&table) != a.somme_table { return None; }
    format::decode_table(&table, a.entrees as usize)
}

/// Un petit contenu d'un etat d'avant (la cible d'un lien).
pub fn contenu_avant(e: &Etendue) -> Option<Vec<u8>> {
    lit(format::ZONE_DEBUT + e.lba, e.octets as usize).filter(|c| format::somme(c) == e.somme)
}

fn etendues_de(a: &Avant, entrees: &[Entree]) -> Vec<(u64, u64)> {
    let mut v: Vec<(u64, u64)> = entrees.iter().filter(|e| e.contenu.octets != 0)
        .map(|e| (e.contenu.lba, format::secteurs(e.contenu.octets as usize))).collect();
    v.push((a.table_lba, format::secteurs(a.table_octets as usize)));
    format::etendues_uniques([v.as_slice()].into_iter())
}

/// Un releve coherent de l'arborescence, sans les contenus.
struct Releve {
    entrees: Vec<Entree>,
    /// `(entree, noeud, version)` des fichiers non vides.
    fichiers: Vec<(usize, usize, u64)>,
    ignores: usize,
}

/// Octets d'un fichier, ou que soit son contenu.
fn octets_de(systeme: &FileSystem, noeud: usize) -> usize {
    super::backing::disk_len(noeud).unwrap_or_else(|| systeme.nodes[noeud].taille_logique())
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
                total += octets_de(systeme, i) as u64;
            }
        }
    }
    total
}

fn releve(systeme: &FileSystem, racine: usize) -> Releve {
    let mut r = Releve { entrees: Vec::new(), fichiers: Vec::new(), ignores: 0 };
    let mut pile = vec![(racine, String::new())];
    // BOUCHAUD_PROFIL_CHIFFRE_V1. Ecrit meme vide : sa presence dit que `/persist` n'en repond plus.
    if navigateur::au_volume() {
        let dossier = |chemin: String, mode, mtime, mtime_ns| Entree { chemin, dossier: true, mode, uid: 0, gid: 0, mtime, mtime_ns, contenu: Etendue::default() };
        r.entrees.push(dossier(navigateur::DANS_LE_VOLUME.into(), 0o700, 0, 0));
        for (i, nom) in navigateur::dossiers(systeme) {
            let (n, chemin) = (&systeme.nodes[i], alloc::format!("{}/{nom}", navigateur::DANS_LE_VOLUME));
            r.entrees.push(Entree { uid: n.uid, gid: n.gid, ..dossier(chemin.clone(), n.mode, n.mtime, n.mtime_ns) });
            pile.push((i, chemin));
        }
    }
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
            let reserve = prefixe.is_empty() && nom == navigateur::DANS_LE_VOLUME;
            if jetable || verrou || reserve || n.kind == NodeKind::Prise || nom.len() + prefixe.len() > 4000 || super::backing::est_systeme(i) {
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
            } else if octets_de(systeme, i) != 0 {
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

/// Octets que seuls les etats d'avant occupent, et leur nombre.
pub fn occupation_avant() -> Option<(u64, usize)> {
    let garde = DISQUE.try_lock()?;
    let d = garde.as_ref()?;
    let total: u64 = format::etendues_uniques(d.avant.iter().map(|a| a.1.as_slice()).chain([d.occupees.as_slice()])).iter().map(|e| e.1).sum();
    let present: u64 = d.occupees.iter().map(|e| e.1).sum();
    Some((total.saturating_sub(present) * SECTEUR as u64, d.avant.len()))
}

/// Octets (occupes, total) du volume personnel. `None` sans volume, ou pendant
/// une ecriture : un releve n'attend pas le disque.
pub fn occupation() -> Option<(u64, u64)> {
    let garde = DISQUE.try_lock()?;
    let occupes: u64 = garde.as_ref()?.occupees.iter().map(|e| e.1).sum();
    Some((occupes * SECTEUR as u64, format::ZONE_SECTEURS * SECTEUR as u64))
}

/// Ecrit l'etat courant ; `Ok(0)` quand il l'etait deja.
pub fn synchronise() -> Verdict {
    match ETAT.load(Acquire) {
        ABSENT => return Err(Echec::SansZone),
        ECHEC | FERME => return Err(Echec::MontageIncomplet),
        _ => {}
    }
    let mut garde = DISQUE.lock();
    let Some(disque) = garde.as_mut() else { return Err(Echec::Ecriture) };
    let generation = GENERATION.load(Acquire);
    if ECRITE.load(Acquire) == generation {
        return Ok(0);
    }
    let debut = crate::kernel::timer::monotonic_ms();
    let resultat = loop {
        match transaction(disque) {
            Err("zone_pleine") => match disque.oublie_le_plus_ancien() {
                Ok(true) => continue,
                Ok(false) => break Err("zone_pleine"),
                Err(raison) => break Err(raison),
            },
            r => break r,
        }
    };
    match resultat {
        Ok((entrees, ecrits, octets)) => {
            ECRITE.fetch_max(generation, AcqRel);
            let ms = crate::kernel::timer::monotonic_ms().saturating_sub(debut);
            if disque.generation <= 8 || disque.generation % 32 == 0 || ms > 1000 {
                crate::serial_println!("ATELIER_COMMIT generation={} entrees={} ecrits={} octets={} ms={}",
                    disque.generation, entrees, ecrits, octets, ms);
            }
            Ok(entrees)
        }
        Err(raison) => {
            crate::serial_println!("ATELIER_ECHEC raison={}", raison);
            Err(if raison == "zone_pleine" { Echec::Plein } else { Echec::Ecriture })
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

// --- contenu a la demande --------------------------------------------------------

/// BOUCHAUD_DISQUE_A_LA_DEMANDE_V1. A partir de cette taille, un fichier commis
/// reste sur le disque : ses pages se lisent quand on y touche et se rendent
/// quand la memoire manque. En dessous, il vit en memoire comme avant.
const SEUIL_A_LA_DEMANDE: usize = 64 << 10;

/// Lit une plage d'un contenu commis. Rend les octets lus.
pub fn lit_contenu(e: &Etendue, debut: usize, sortie: &mut [u8]) -> usize {
    let voulu = sortie.len().min((e.octets as usize).saturating_sub(debut));
    let (premier, fin) = (debut / SECTEUR, (debut + voulu).div_ceil(SECTEUR));
    let lba = format::ZONE_DEBUT + e.lba + premier as u64;
    if voulu == 0 {
        return 0;
    }
    if debut % SECTEUR == 0 && voulu % SECTEUR == 0 {
        let n = fin - premier;
        return chiffrement::lit(lba, n, &mut sortie[..voulu]).min(n) * SECTEUR;
    }
    match lit(lba, (fin - premier) * SECTEUR) {
        Some(v) => {
            let decalage = debut - premier * SECTEUR;
            sortie[..voulu].copy_from_slice(&v[decalage..decalage + voulu]);
            voulu
        }
        None => 0,
    }
}

/// Reprend en memoire un contenu lu a la demande, pour qu'on puisse l'ecrire.
/// L'appelant tient `noeud`, sans aucun verrou. Faux : fichier du systeme,
/// disque illisible ou memoire insuffisante ; rien n'a change.
pub fn rend_modifiable(noeud: usize) -> bool {
    static REPRISE: SleepMutex<()> = SleepMutex::new(());
    if !super::backing::is_disk_backed(noeud) {
        return true;
    }
    if super::backing::est_systeme(noeud) {
        return false;
    }
    if super::backing::cle(noeud).is_some() {
        return reprend_de_la_cle(noeud);
    }
    for _ in 0..200 {
        let une_a_la_fois = REPRISE.lock();
        let Some(e) = super::backing::atelier(noeud) else { return true };
        let taille = e.octets as usize;
        let mut pages = None;
        let mut contenu = Vec::new();
        if taille > super::ramfs::SEUIL_GROS {
            match relit_gros(&e) { Ok(p) => pages = Some(p), Err(_) => return false }
        } else {
            match lit(format::ZONE_DEBUT + e.lba, taille) {
                Some(c) if format::somme(&c) == e.somme => contenu = c,
                _ => return false,
            }
        }
        {
            let mut systeme = fs();
            // Le nœud a pu etre rendu, puis repris par un autre contenu.
            if super::backing::atelier(noeud).is_none_or(|a| a.lba != e.lba) {
                continue;
            }
            // Faux : une page se charge en ce moment, on recommence.
            let pris = pages.as_mut().is_none_or(|p| crate::kernel::partage::adopte(&mut systeme, noeud, p, taille));
            if pris {
                systeme.nodes[noeud].content = contenu;
                super::backing::unregister(noeud);
                return true;
            }
        }
        drop(pages);
        drop(une_a_la_fois);
        crate::kernel::task::sleep_ticks(1);
    }
    false
}

/// Le meme, pour un fichier d'une cle USB (BOUCHAUD_CLE_USB_V1).
fn reprend_de_la_cle(noeud: usize) -> bool {
    use super::backing;
    for _ in 0..200 {
        let (Some(fiche), Some(taille)) = (backing::cle(noeud), backing::disk_len(noeud)) else { return true };
        let mut pages = None;
        let mut contenu = Vec::new();
        if taille > super::ramfs::SEUIL_GROS {
            let Some(mut p) = crate::kernel::partage::PagesNeuves::alloue(taille) else { return false };
            let mut tranche = vec![0u8; TRANCHE];
            for debut in (0..taille).step_by(TRANCHE) {
                let n = TRANCHE.min(taille - debut);
                if backing::read_at(noeud, debut, &mut tranche[..n]) != n { return false; }
                p.remplit(debut, &tranche[..n]);
            }
            pages = Some(p);
        } else {
            match backing::contenu(noeud) { Some(c) => contenu = c, None => return false }
        }
        {
            let mut systeme = fs();
            if backing::cle(noeud) != Some(fiche) { continue; }
            if pages.as_mut().is_none_or(|p| crate::kernel::partage::adopte(&mut systeme, noeud, p, taille)) {
                systeme.nodes[noeud].content = contenu;
                backing::unregister(noeud);
                return true;
            }
        }
        drop(pages);
        crate::kernel::task::sleep_ticks(1);
    }
    false
}

/// `rend_modifiable` pour chaque fichier d'un arbre, avant sa copie.
pub fn reprend_arbre(racine: usize) {
    let (mut pile, mut fichiers) = (vec![racine], Vec::new());
    {
        let systeme = fs();
        while let Some(i) = pile.pop() {
            if systeme.nodes.get(i).is_some_and(|n| n.used && n.kind == NodeKind::Dir) {
                pile.extend(systeme.enfants(i));
            } else if super::backing::atelier(i).is_some() || super::backing::cle(i).is_some() {
                fichiers.push(i);
            }
        }
    }
    for i in fichiers {
        let _tenu = crate::kernel::partage::reference(i);
        rend_modifiable(i);
    }
}

/// Le montage ne relit plus les contenus a la demande : leur somme se verifie
/// ici, sans hate. Un contenu abime est nomme, jamais rendu en silence.
fn verifie() -> ! {
    let (mut fichiers, mut octets, mut abimes) = (0u32, 0u64, 0u32);
    for (noeud, e) in super::backing::contenus_atelier() {
        let mut somme = format::Somme::default();
        let mut entier = true;
        for debut in (0..e.octets as usize).step_by(TRANCHE) {
            crate::kernel::task::sleep_ticks(1);
            match lit(format::ZONE_DEBUT + e.lba + (debut / SECTEUR) as u64, TRANCHE.min(e.octets as usize - debut)) {
                Some(c) => somme.ajoute(&c),
                None => { entier = false; break; }
            }
        }
        // Repris ou supprime pendant la relecture : sa place n'est plus a lui.
        if super::backing::atelier(noeud).is_none_or(|a| a.lba != e.lba) {
            continue;
        }
        fichiers += 1;
        octets += e.octets;
        if !entier || somme.fin() != e.somme {
            abimes += 1;
            crate::serial_println!("ATELIER_CONTENU_ABIME fichier={}", super::ramfs::path_string(&fs(), noeud));
        }
    }
    crate::serial_println!("ATELIER_VERIFIE fichiers={} octets={} abimes={}", fichiers, octets, abimes);
    crate::kernel::task::exit_current(0);
}

/// Rend la memoire des fichiers commis dont personne ne se sert : leur contenu
/// se relira a la demande. Rend `(fichiers, octets)`.
fn allege() -> (usize, usize) {
    let garde = DISQUE.lock();
    let Some(disque) = garde.as_ref() else { return (0, 0) };
    let candidats = {
        let systeme = fs();
        releve(&systeme, racine_noeud()).fichiers
    };
    let (mut fichiers, mut octets) = (0, 0);
    for lot in candidats.chunks(64) {
        let mut a_rendre = Vec::with_capacity(lot.len());
        {
            let mut systeme = fs();
            for &(_, noeud, version) in lot {
                let Some(e) = disque.connus.get(&version) else { continue };
                let n = &systeme.nodes[noeud];
                if !n.used || n.kind != NodeKind::File || n.version != version || (e.octets as usize) < SEUIL_A_LA_DEMANDE
                    || super::backing::is_disk_backed(noeud)
                    || crate::kernel::partage::etat(noeud).is_some_and(|(ouverts, mappages, _)| ouverts + mappages != 0)
                {
                    continue;
                }
                a_rendre.push(core::mem::take(&mut systeme.nodes[noeud].content));
                if systeme.nodes[noeud].creux != 0 {
                    systeme.nodes[noeud].creux = 0;
                    crate::kernel::partage::abandonne(noeud);
                }
                super::backing::register_atelier(noeud, *e);
                fichiers += 1;
                octets += e.octets as usize;
            }
        }
        // Le tas se rend hors du verrou.
        drop(a_rendre);
        crate::kernel::partage::balaie();
    }
    (fichiers, octets)
}

fn transaction(disque: &mut Disque) -> Result<(usize, usize, usize), &'static str> {
    let racine = racine_noeud();
    let mut libre = format::Allocateur::depuis(disque.tenues()).ok_or("etendues")?;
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
        // Un contenu lu a la demande est deja a sa place, quoi qu'on ait change
        // autour (nom, droits, dates).
        for f in &r.fichiers {
            if let Some(e) = super::backing::atelier(f.1) {
                disque.connus.insert(f.2, e);
            }
        }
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
            // `connus` ne change qu'au commit : ce qu'une transaction manquee a
            // ecrit n'est garde par rien, la suivante peut passer dessus.
            let vivantes: BTreeMap<u64, Etendue> = r.fichiers.iter()
                .filter_map(|f| neufs.get_key_value(&f.2).or_else(|| disque.connus.get_key_value(&f.2))).map(|(k, v)| (*k, *v)).collect();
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
    let maintenant = crate::kernel::abi::unix_time();
    let etat = Avant {
        date: maintenant,
        table_lba: lba,
        table_octets: table.len() as u32,
        entrees: releve.entrees.len() as u32,
        somme_table: format::somme(&table),
    };
    // L'etat remplace est encore entier : le garder ne coute que sa place.
    let mut avant = disque.avant.clone();
    if let Some(commis) = disque.commis.filter(|c| c.entrees != 0 && format::avant_du(avant.last().map(|a| a.0.date), maintenant)) {
        avant.push((commis, disque.occupees.clone()));
    }
    let dates: Vec<u64> = avant.iter().map(|a| a.0.date).collect();
    for i in format::avant_a_oublier(&dates, maintenant).into_iter().rev() { avant.remove(i); }
    disque.bascule(etat, avant)?;
    let mut occupees: Vec<(u64, u64)> = vivantes.values().map(|e| (e.lba, format::secteurs(e.octets as usize))).collect();
    occupees.push((lba, format::secteurs(table.len())));
    // Un fichier supprime mais encore ouvert garde sa place : `Disque::tenues`.
    occupees = format::etendues_uniques([occupees.as_slice()].into_iter());
    let nombre = releve.entrees.len();
    (disque.occupees, disque.connus) = (occupees, entrees.1.clone());
    Ok((nombre, neufs.len(), octets))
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
    match chiffrement::prepare() {
        Ok(false) => ETAT.store(LECTURE, Release),
        Ok(true) => {
            ETAT.store(FERME, Release);
            crate::serial_println!("ATELIER_FERME raison=mot_de_passe_attendu");
            // Ce fil-ci n'a plus que cela a faire : la suite depend du volume.
            while ETAT.load(Acquire) == FERME { crate::kernel::task::sleep_ticks(20); }
        }
        Err(raison) => {
            ETAT.store(ECHEC, Release);
            crate::serial_println!("ATELIER_MONTAGE_ECHEC raison={} consequence=disque_preserve", raison);
            return;
        }
    }
    let debut = crate::kernel::timer::monotonic_ms();
    match monte() {
        Ok((disque, fichiers, octets)) => {
            crate::serial_println!("ATELIER_MONTE generation={} entrees={} octets={} ms={}",
                disque.generation, fichiers, octets, crate::kernel::timer::monotonic_ms().saturating_sub(debut));
            *DISQUE.lock() = Some(disque);
            ECRITE.store(GENERATION.load(Acquire), Release);
            ETAT.store(PRET, Release);
            super::dossiers::relie_au_grand_volume();
            crate::kernel::task::spawn_noyau(fil, "atelier-durable");
            crate::kernel::task::spawn_noyau(verifie, "atelier-verifie");
            if chiffrement::progression().is_some() { crate::kernel::task::spawn_noyau(convertit, "atelier-chiffre"); }
            // Un volume chiffre par une version d'avant.
            else if chiffrement::actif() && super::secrets::protege(false).is_none() {
                crate::serial_println!("BOUCHAUD_SECRETS demenages=0 reprise=prochain-demarrage");
            }
        }
        Err(raison) => {
            ETAT.store(ECHEC, Release);
            crate::serial_println!("ATELIER_MONTAGE_ECHEC raison={} consequence=disque_preserve", raison);
        }
    }
    #[cfg(volume_rr)]
    super::volume_rr::charge_depuis_le_cache();
}

/// Presente le mot de passe, ou la cle de secours, d'un volume ferme.
pub fn ouvre(secret: &str) -> Result<bool, &'static str> {
    if !ferme() { return Err("volume_ouvert"); }
    let ouvert = chiffrement::ouvre(secret)?;
    if ouvert { let _ = ETAT.compare_exchange(FERME, LECTURE, AcqRel, Acquire); }
    Ok(ouvert)
}

/// Chiffre le volume, et ce qu'il contient deja, sous `secret`. Rend la cle de
/// secours aussitot ; la conversion se fait pendant qu'on travaille.
pub fn chiffre(secret: &str) -> Result<String, &'static str> {
    if !chiffrable() { return Err("volume_non_chiffrable"); }
    let secours = {
        let mut garde = DISQUE.lock();
        let disque = garde.as_mut().ok_or("volume_absent")?;
        let secours = chiffrement::commence(secret)?;
        // Les deux superblocs disent « chiffre » avant que rien ne le soit : un
        // noyau d'avant ne doit plus rien ecrire ici.
        if let Some(commis) = disque.commis {
            for _ in 0..2 { disque.bascule(commis, disque.avant.clone())?; }
        }
        secours
    };
    crate::serial_println!("BOUCHAUD_CHIFFREMENT commence");
    if !crate::kernel::task::spawn_noyau(convertit, "atelier-chiffre") {
        crate::serial_println!("BOUCHAUD_CHIFFREMENT suspendu raison=fil-refuse reprise=prochain-demarrage");
    }
    Ok(secours)
}

fn convertit() -> ! {
    let debut = crate::kernel::timer::monotonic_ms();
    let mut tampon = vec![0u8; chiffrement::TRANCHE as usize * SECTEUR];
    // D'abord : tant que `/persist` garde l'empreinte du mot de passe, chiffrer ne
    // vaut que ce qu'elle vaut. Les cles des radios en partent avec elle.
    match super::secrets::protege(true) {
        Some(n) => crate::serial_println!("BOUCHAUD_CHIFFREMENT empreintes_retirees={}", n),
        None => {
            crate::serial_println!("BOUCHAUD_CHIFFREMENT suspendu raison=empreinte reprise=prochain-demarrage");
            crate::kernel::task::exit_current(1);
        }
    }
    // Un commit seul peut rendre utile un secteur libre.
    let mut tenues: (u64, Vec<(u64, u64)>) = (u64::MAX, Vec::new());
    loop {
        let r = {
            let garde = DISQUE.lock();
            match garde.as_ref() {
                Some(d) if ETAT.load(Acquire) != ECHEC => {
                    if tenues.0 != d.generation { tenues = (d.generation, d.tenues()); }
                    chiffrement::avance(&tenues.1, &mut tampon)
                }
                _ => Err("volume_absent"),
            }
        };
        match r {
            Ok(false) => crate::kernel::task::sleep_ticks(2),
            Ok(true) => {
                crate::kernel::historique::note("Vos fichiers sont chiffrés", "La conversion demandée dans les Réglages est finie", "", "");
                crate::serial_println!("BOUCHAUD_CHIFFREMENT fini ms={}", crate::kernel::timer::monotonic_ms().saturating_sub(debut));
                crate::kernel::task::exit_current(0);
            }
            Err(raison) => {
                // On ne sait plus ou en est le disque : plus rien n'y est ecrit, et
                // le prochain demarrage reprend au journal.
                ETAT.store(ECHEC, Release);
                crate::serial_println!("BOUCHAUD_CHIFFREMENT echec raison={} consequence=lecture_seule", raison);
                crate::kernel::task::exit_current(1);
            }
        }
    }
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
        format::Etat::Valide(_, s) if s.chiffree && !chiffrement::actif() => return Err("entete_de_cle_absent"),
        format::Etat::Valide(i, s) => (i, s),
        format::Etat::Abime => return Err("superblocs_abimes"),
        format::Etat::Neuf => {
            RACINE_NOEUD.store(racine, Release);
            return Ok((Disque { emplacement: 1, generation: 0, commis: None, avant: Vec::new(), occupees: Vec::new(), connus: BTreeMap::new() }, 0, 0));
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
        if e.chemin == navigateur::DANS_LE_VOLUME {
            dossiers.insert(&e.chemin, navigateur::reprend(&mut fs()).ok_or("profil")?);
            continue;
        }
        let taille = e.contenu.octets as usize;
        let mut gros = None;
        let a_la_demande = taille >= SEUIL_A_LA_DEMANDE && !super::liens::est_lien(e.mode);
        let contenu = if a_la_demande {
            octets += taille;
            occupees.push((e.contenu.lba, format::secteurs(taille)));
            Vec::new()
        } else if taille > super::ramfs::SEUIL_GROS {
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
                if a_la_demande {
                    super::backing::register_atelier(i, e.contenu);
                }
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
        for e in entrees.iter().filter(|e| e.chemin != navigateur::DANS_LE_VOLUME) {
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
    let occupees = format::etendues_uniques([occupees.as_slice()].into_iter());
    format::Allocateur::depuis(occupees.clone()).ok_or("etendues_melees")?;
    // Un etat d'avant abime s'oublie, seul : il ne vaut jamais un refus de monter.
    let mut avant: Vec<(Avant, Vec<(u64, u64)>)> = Vec::new();
    for a in s.avant.iter().filter(|a| a.table_octets != 0) {
        let Some(e) = table_avant(a).map(|t| etendues_de(a, &t)) else {
            crate::serial_println!("ATELIER_AVANT_OUBLIE date={} raison=abime", a.date);
            continue;
        };
        let ensemble = format::etendues_uniques(avant.iter().map(|x| x.1.as_slice()).chain([occupees.as_slice(), e.as_slice()]));
        if format::Allocateur::depuis(ensemble).is_none() {
            crate::serial_println!("ATELIER_AVANT_OUBLIE date={} raison=melange", a.date);
            continue;
        }
        avant.push((*a, e));
    }
    super::avant::montre(avant.iter().map(|a| a.0));
    RACINE_NOEUD.store(racine, Release);
    Ok((Disque { emplacement, generation: s.generation, commis: Some(s.comme_avant()), avant, occupees, connus }, entrees.len(), octets))
}

fn fil() -> ! {
    let ticks = crate::kernel::timer::TICKS_PER_SECOND.max(1);
    let (mut vue, mut vue_ms, mut depuis, mut reprise, mut delai) = (0, 0, None, 0, 5_000);
    let mut allegee = 0;
    loop {
        crate::kernel::task::sleep_ticks(ticks);
        // Un fichier remplace par `rename` ou retire par le bureau.
        crate::kernel::partage::balaie();
        let (g, t) = (GENERATION.load(Acquire), crate::kernel::timer::monotonic_ms());
        // Tout est commis, par ce fil ou par un `sync` : la memoire se rend.
        if g == ECRITE.load(Acquire) {
            depuis = None;
            if allegee != g {
                allegee = g;
                let (fichiers, octets) = allege();
                if octets >= 16 << 20 {
                    crate::serial_println!("ATELIER_ALLEGE fichiers={} octets={}", fichiers, octets);
                }
            }
            continue;
        }
        if g != vue {
            (vue, vue_ms) = (g, t);
        }
        let retard = t.saturating_sub(*depuis.get_or_insert(t));
        if t < reprise || t.saturating_sub(vue_ms) < CALME_MS && retard < PLAFOND_MS {
            continue;
        }
        if synchronise().is_err() {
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

