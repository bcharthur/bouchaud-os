//! BOUCHAUD_API_NATIVE_V1 : dossiers et fichiers d'une application native.
//!
//! Un [`Dossier`] est une poignee sur un sous-arbre. On n'y ouvre que des NOMS,
//! un composant a la fois : aucun chemin a donner, donc aucun a detourner. Un
//! lien symbolique n'est jamais suivi. La racine vient de [`obtient`], et de la
//! seulement : dossier prive de l'application, documents ou cles USB si son
//! manifeste les annonce et si la personne l'accorde.
//!
//! Chaque operation relit l'accord ([`Porte`]) : le retirer ferme aussitot les
//! poignees deja ouvertes, meme passees a un autre processus.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use super::abi::types::{Error, HandleId, ObjectKind, Result, Rights};
use super::abi::usercopy;
use super::handle;
use super::object::Object;
use crate::fs::ramfs::{self, FileSystem, NodeKind};
use crate::fs::contenu::{self, Refus, Tenu};
use crate::fs::{atelier, backing};
use crate::kernel::security::access::AccessMask;
use crate::kernel::security::permissions::Permission;
use crate::kernel::security::{audit, autorisations, chemins, filesystem, natif, policy};

/// Octets par appel de lecture ou d'ecriture : la copie du noyau est bornee.
const TRANSFERT_MAX: usize = 1024 * 1024;
/// Un contenu remplace d'un coup tient en memoire ordinaire.
const REMPLACE_MAX: usize = ramfs::SEUIL_GROS;

// Ce que `obtient` sait donner.
const ACCES_PRIVE: u64 = 1;
const ACCES_DOCUMENTS: u64 = 2;
const ACCES_CLES: u64 = 3;
const ACCES_RESEAU: u64 = 4;
const ACCES_SERVICE: u64 = 5;
const ACCES_SON: u64 = 6;

// Modes de `ouvre`.
const LECTURE: u64 = 1;
const ECRITURE: u64 = 2;
const CREE: u64 = 4;
const NEUF: u64 = 8;
const VIDE: u64 = 16;
const SOUS_DOSSIER: u64 = 32;

/// L'accord dont depend une poignee, relu a chaque usage.
#[derive(Clone, Copy)]
pub struct Porte { application: u16, permission: Option<Permission> }

impl Porte {
    pub fn est(&self, application: u16, permission: Permission) -> bool {
        self.application == application && self.permission == Some(permission)
    }

    pub fn verifie(&self) -> Result<()> {
        match self.permission {
            // Le reseau ne se prete pas : chaque application a la reponse de la personne.
            Some(Permission::Reseau | Permission::Voisinage) if self.application != policy::current().application => Err(Error::AccessDenied),
            Some(p) if self.application != 0 && !autorisations::accordee(self.application, p) => Err(Error::AccessDenied),
            _ => Ok(()),
        }
    }
}

pub struct Dossier {
    chemin: String,
    /// La racine accordee, en tete de `chemin`.
    racine: usize,
    porte: Porte,
    /// Le seul nom que cette poignee connaisse (BOUCHAUD_CHOIX_V1).
    seul: Option<String>,
}

pub struct Fichier { noeud: Tenu, porte: Porte }

fn refus(operation: &'static str, detail: u64) -> Error {
    let s = policy::current();
    audit::deny(s.pid, s.credentials.euid, operation, detail);
    Error::AccessDenied
}

fn erreur(refus: Refus) -> Error {
    match refus {
        Refus::Place => Error::NoSpace,
        Refus::TropGrand => Error::TooLarge,
        Refus::Systeme => Error::AccessDenied,
        Refus::Adresse => Error::Fault,
        Refus::Disque => Error::DeviceError,
    }
}

fn lit_nom(ptr: u64, len: u64) -> Result<String> {
    if len > 255 { return Err(Error::InvalidArgument); }
    let nom = String::from_utf8(usercopy::read(ptr, len as usize)?).map_err(|_| Error::InvalidArgument)?;
    if natif::nom_valide(&nom) { Ok(nom) } else { Err(Error::InvalidArgument) }
}

fn dossier_en(fs: &FileSystem, chemin: &str) -> Option<usize> {
    fs.resolve(chemin, 0).filter(|&n| fs.nodes[n].kind == NodeKind::Dir)
}

/// `chemin`, sous `racine`, sans suivre un seul lien symbolique dessous : un
/// dossier remplace par un lien apres coup ne mene nulle part.
pub fn sans_lien(fs: &FileSystem, racine: &str, chemin: &str) -> Option<usize> {
    chemin.strip_prefix(racine)?.split('/').filter(|m| !m.is_empty()).try_fold(dossier_en(fs, racine)?, |ou, m|
        fs.find_child(ou, m).filter(|&n| fs.nodes[n].kind == NodeKind::Dir))
}

/// Un nouveau nœud appartient a l'utilisateur, et a lui seul.
fn approprie(fs: &mut FileSystem, n: usize, mode: u16) {
    let (uid, gid) = policy::filesystem_owner();
    (fs.nodes[n].uid, fs.nodes[n].gid, fs.nodes[n].mode) = (uid, gid, mode);
}

/// `/home/atelier/.donnees/NOM`. Cree au premier usage.
fn dossier_prive(nom: &str) -> Result<String> {
    if !natif::nom_valide(nom) { return Err(Error::AccessDenied); }
    dossier_durable(&[chemins::DONNEES_PRIVEES, nom])
}

/// Ce que le Catalogue du systeme vient de telecharger chez lui.
pub fn fichier_du_catalogue(fichier: &str) -> Option<String> {
    if !natif::nom_valide(fichier) { return None; }
    // Le nom sous lequel le noyau la range, comme `ACCES_PRIVE`.
    dossier_prive("Catalogue.bo").ok().map(|d| alloc::format!("{d}/{fichier}"))
}

/// Ou garder ce que la mise a jour de ce fichier remplace.
pub fn dossier_d_avant(fichier: &str) -> Result<String> { dossier_durable(&[chemins::VERSIONS_D_AVANT, fichier]) }

/// Ou la personne installe ses applications. Cree au premier usage.
pub fn dossier_applications() -> Result<String> { dossier_durable(&["Applications"]) }

fn dossier_durable(morceaux: &[&str]) -> Result<String> {
    // Un disque d'abord : une racine en memoire oublierait tout a l'arret.
    let racines: Vec<(&str, usize)> = {
        let fs = ramfs::fs();
        ["/home/atelier", "/persist"].into_iter().filter_map(|b| dossier_en(&fs, b).map(|n| (b, n))).collect()
    };
    let durable = |n| atelier::sous_racine(n) || crate::fs::persistance::sous_racine(n);
    let base = racines.iter().find(|r| durable(r.1)).or(racines.first()).map(|r| r.0);
    let mut fs = ramfs::fs();
    let base = base.ok_or(Error::NotFound)?;
    let mut chemin = String::from(base);
    let mut ou = dossier_en(&fs, base).ok_or(Error::NotFound)?;
    for &morceau in morceaux {
        ou = match fs.find_child(ou, morceau) {
            Some(n) if fs.nodes[n].kind == NodeKind::Dir => n,
            Some(_) => return Err(Error::AccessDenied),
            None => {
                let n = fs.mkdir_at(ou, morceau).map_err(|_| Error::NoSpace)?;
                approprie(&mut fs, n, 0o700);
                n
            }
        };
        chemin.push('/');
        chemin.push_str(morceau);
    }
    Ok(chemin)
}

/// Ce que les applications natives ont range chez elles : (nom, dossier), sur
/// chaque volume. Un lien pose la ne mene nulle part.
pub fn dossiers_prives(fs: &FileSystem) -> Vec<(String, usize)> { dossiers_sous(fs, chemins::DONNEES_PRIVEES) }

/// De meme sous `commun`.
pub fn dossiers_sous(fs: &FileSystem, commun: &str) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = Vec::new();
    for base in ["/home/atelier", "/persist"] {
        let Some(tous) = sans_lien(fs, base, &format!("{base}/{commun}")) else { continue };
        for n in fs.enfants(tous) {
            if fs.nodes[n].kind == NodeKind::Dir && !v.iter().any(|d| d.1 == n) { v.push((String::from(fs.nodes[n].name_str()), n)); }
        }
    }
    v
}

/// `obtient(genre, objet, longueur)` : le seul moyen d'avoir une racine.
pub fn obtient(args: [u64; 6]) -> Result<u64> {
    let manifeste = policy::manifeste_courant().ok_or_else(|| refus("natif-sans-manifeste", args[0]))?;
    let s = policy::current();
    let demande = |permission, objet: &str, tout: &str| {
        if s.application == 0 || autorisations::demande_acces(s.application, permission, objet, tout) { Ok(()) } else { Err(Error::AccessDenied) }
    };
    let (objet, droits) = match args[0] {
        ACCES_PRIVE => {
            // Une application du systeme se range sous son nom ; une autre sous
            // celui que le noyau lui connait, jamais sous celui qu'elle declare.
            let nom = if s.application == 0 { manifeste.nom.clone() }
                else { autorisations::nom_installee(s.application).ok_or_else(|| refus("natif-non-installee", 0))? };
            let porte = Porte { application: s.application, permission: None };
            (Object::Dossier(Dossier::racine(dossier_prive(&nom)?, porte)), Rights::STOCKAGE_DEFAULT)
        }
        ACCES_DOCUMENTS | ACCES_CLES => {
            let (annonce, permission, racine) = if args[0] == ACCES_DOCUMENTS {
                (manifeste.documents, Permission::Fichiers, crate::fs::dossiers::sous_dossier("Documents"))
            } else {
                (manifeste.cles, Permission::Cles, String::from("/media"))
            };
            if !annonce { return Err(refus("natif-acces-non-annonce", args[0])); }
            demande(permission, &racine, &racine)?;
            if dossier_en(&ramfs::fs(), &racine).is_none() { return Err(Error::NotFound); }
            let porte = Porte { application: s.application, permission: Some(permission) };
            (Object::Dossier(Dossier::racine(racine, porte)), Rights::STOCKAGE_DEFAULT)
        }
        ACCES_RESEAU => {
            if args[2] > 300 { return Err(Error::InvalidArgument); }
            let vers = String::from_utf8(usercopy::read(args[1], args[2] as usize)?).map_err(|_| Error::InvalidArgument)?;
            let (hote, port) = natif::destination(&vers).ok_or(Error::InvalidArgument)?;
            if !manifeste.reseau.iter().any(|r| *r == vers) { return Err(refus("natif-acces-non-annonce", args[0])); }
            demande(Permission::Reseau, &vers, &natif::lieux(&manifeste.reseau))?;
            let porte = Porte { application: s.application, permission: Some(Permission::Reseau) };
            (Object::Reseau(super::flux::Reseau::vers(hote, port, porte)), Rights::RESEAU_DEFAULT)
        }
        ACCES_SERVICE => {
            let port = manifeste.ecoute.filter(|&p| p as u64 == args[1]).ok_or_else(|| refus("natif-acces-non-annonce", args[0]))?;
            let objet = format!("port {port}");
            demande(Permission::Voisinage, &objet, &objet)?;
            let porte = Porte { application: s.application, permission: Some(Permission::Voisinage) };
            (Object::Service(super::flux::Service::sur(port, porte)?), Rights::RESEAU_DEFAULT)
        }
        ACCES_SON => (Object::Son(super::son::Son::ouvre()?), Rights::RESEAU_DEFAULT.without(Rights::TRANSFER)),
        _ => return Err(Error::InvalidArgument),
    };
    Ok(handle::install(objet, droits)?.raw())
}

/// `choisit(genre, nom propose, longueur, sortie, capacite)` : la personne
/// choisit UN fichier, et ce geste est l'accord. Rend un dossier qui ne connait
/// que ce nom ; `sortie` recoit le nom, termine par un zero.
pub fn choisit(args: [u64; 6]) -> Result<u64> {
    use crate::gui::choix::{demande, Genre, Refus as Non};
    let manifeste = policy::manifeste_courant().ok_or_else(|| refus("natif-sans-manifeste", args[0]))?;
    let (genre, droits) = match args[0] {
        1 => (Genre::Lire, Rights::STOCKAGE_DEFAULT.without(Rights::WRITE)),
        2 => (Genre::Modifier, Rights::STOCKAGE_DEFAULT),
        3 => (Genre::Enregistrer, Rights::STOCKAGE_DEFAULT),
        _ => return Err(Error::InvalidArgument),
    };
    if args[4] < 256 { return Err(Error::BufferTooSmall); }
    let propose = if args[2] == 0 { String::new() } else { lit_nom(args[1], args[2])? };
    let s = policy::current();
    // Le nom que la personne lui connait, pas celui qu'elle se donne.
    let nom = if s.application == 0 { manifeste.nom.clone() } else { autorisations::nom_montre(s.application) };
    let choisi = demande(s.pid, nom, genre, &propose).map_err(|r| match r {
        Non::Occupe | Non::ArrierePlan => Error::WouldBlock,
        Non::Annule => Error::Cancelled,
        Non::SansBureau => Error::TimedOut,
    })?;
    if !natif::nom_valide(&choisi.nom) { return Err(Error::InvalidArgument); }
    let mut nom = choisi.nom.clone().into_bytes();
    nom.push(0);
    usercopy::write(args[3], &nom)?;
    if s.application != 0 {
        let permission = if choisi.lieu == "/media" { Permission::Cles } else { Permission::Fichiers };
        autorisations::note_choix(s.application, permission, &format!("{}/{}", choisi.dossier, choisi.nom));
    }
    let porte = Porte { application: s.application, permission: None };
    let dossier = Dossier { racine: choisi.lieu.len(), chemin: choisi.dossier, porte, seul: Some(choisi.nom) };
    Ok(handle::install(Object::Dossier(dossier), droits)?.raw())
}

fn poignee(id: u64, droits: Rights, genre: ObjectKind) -> Result<handle::Entry> {
    handle::current_table().lookup_kind(HandleId::from_raw(id), droits, genre)
}

fn avec_dossier<R>(id: u64, droits: Rights, f: impl FnOnce(&Dossier, Rights) -> Result<R>) -> Result<R> {
    let e = poignee(id, droits, ObjectKind::Dossier)?;
    let Object::Dossier(d) = e.object.as_ref() else { return Err(Error::WrongType) };
    d.porte.verifie()?;
    f(d, e.rights)
}

fn avec_fichier<R>(id: u64, droits: Rights, f: impl FnOnce(&Fichier) -> Result<R>) -> Result<R> {
    let e = poignee(id, droits, ObjectKind::Fichier)?;
    let Object::Fichier(fichier) = e.object.as_ref() else { return Err(Error::WrongType) };
    fichier.porte.verifie()?;
    f(fichier)
}

impl Dossier {
    fn racine(chemin: String, porte: Porte) -> Dossier { Dossier { racine: chemin.len(), chemin, porte, seul: None } }

    fn noeud(&self, fs: &FileSystem) -> Option<usize> { sans_lien(fs, &self.chemin[..self.racine], &self.chemin) }

    /// Ce que l'application a a elle seule n'a rien a lui cacher.
    fn montre(&self, nom: &str) -> bool {
        self.seul.as_deref().map_or(true, |s| s == nom)
            && (self.porte.permission.is_none() && self.seul.is_none() || !chemins::secret(&format!("{}/{}", self.chemin, nom)))
    }

    /// Le chemin d'un enfant, s'il est montrable : les identifiants restent
    /// refuses, meme dans des documents accordes.
    fn enfant(&self, nom: &str) -> Result<String> {
        if !self.montre(nom) { return Err(refus(if self.seul.is_some() { "natif-autre-fichier" } else { "natif-secret" }, 0)); }
        Ok(format!("{}/{}", self.chemin, nom))
    }
}

/// `ouvre(dossier, nom, longueur, mode)` -> poignee de fichier ou de dossier,
/// jamais plus puissante que celle du dossier.
pub fn ouvre(args: [u64; 6]) -> Result<u64> {
    let mode = args[3];
    let connus = LECTURE | ECRITURE | CREE | NEUF | VIDE | SOUS_DOSSIER;
    if mode & !connus != 0 || mode & (LECTURE | ECRITURE) == 0 || mode & (CREE | NEUF | VIDE) != 0 && mode & ECRITURE == 0
        || mode & NEUF != 0 && mode & CREE == 0 || mode & SOUS_DOSSIER != 0 && mode & VIDE != 0
    {
        return Err(Error::InvalidArgument);
    }
    let nom = lit_nom(args[1], args[2])?;
    let mut voulus = Rights::NONE;
    if mode & LECTURE != 0 { voulus |= Rights::READ; }
    if mode & ECRITURE != 0 { voulus |= Rights::WRITE; }
    avec_dossier(args[0], voulus, |d, droits| {
        let chemin = d.enfant(&nom)?;
        let garde = droits.without(Rights::READ | Rights::WRITE) | voulus;
        if mode & SOUS_DOSSIER != 0 {
            if d.seul.is_some() { return Err(Error::AccessDenied); }
            let mut fs = ramfs::fs();
            let parent = d.noeud(&fs).ok_or(Error::NotFound)?;
            match fs.find_child(parent, &nom) {
                Some(_) if mode & NEUF != 0 => return Err(Error::AlreadyExists),
                Some(n) if fs.nodes[n].kind == NodeKind::Dir => {}
                Some(_) => return Err(Error::WrongType),
                None if mode & CREE == 0 => return Err(Error::NotFound),
                None => {
                    let n = fs.mkdir_at(parent, &nom).map_err(|_| Error::NoSpace)?;
                    approprie(&mut fs, n, 0o755);
                }
            }
            drop(fs);
            return Ok(handle::install(Object::Dossier(Dossier { chemin, racine: d.racine, porte: d.porte, seul: None }), garde)?.raw());
        }
        let fichier = Fichier { noeud: tient(d, &nom, mode)?, porte: d.porte };
        let n = fichier.noeud.noeud();
        let s = policy::current();
        let voulu = if mode & ECRITURE == 0 { AccessMask::READ }
            else if mode & LECTURE == 0 { AccessMask::WRITE } else { AccessMask::READ.union(AccessMask::WRITE) };
        if !filesystem::node_access_allowed(s, n, voulu) { return Err(refus("natif-mode", mode)); }
        if mode & ECRITURE != 0 && !atelier::rend_modifiable(n) { return Err(Error::AccessDenied); }
        if mode & VIDE != 0 { contenu::retaille(n, 0).map_err(erreur)?; }
        Ok(handle::install(Object::Fichier(fichier), garde)?.raw())
    })
}

/// Trouve ou cree le fichier, le TIENT, puis verifie qu'il porte toujours ce nom
/// (BOUCHAUD_SUPPRIME_OUVERT_V1) : prendre la reference peut attendre, ce
/// qu'interdit le verrou de l'arborescence.
fn tient(d: &Dossier, nom: &str, mode: u64) -> Result<Tenu> {
    for tour in 0..16 {
        let n = {
            let mut fs = ramfs::fs();
            let parent = d.noeud(&fs).ok_or(Error::NotFound)?;
            match fs.find_child(parent, nom) {
                Some(_) if mode & NEUF != 0 && tour == 0 => return Err(Error::AlreadyExists),
                Some(n) => match fs.nodes[n].kind {
                    NodeKind::File => n,
                    NodeKind::Dir => return Err(Error::WrongType),
                    // Un lien menerait hors du dossier ; une prise ne s'ouvre pas.
                    NodeKind::Lien | NodeKind::Prise => return Err(Error::AccessDenied),
                },
                None if mode & CREE == 0 => return Err(Error::NotFound),
                None => {
                    let n = fs.touch_at(parent, nom).map_err(|_| Error::NoSpace)?;
                    approprie(&mut fs, n, 0o644);
                    n
                }
            }
        };
        let tenu = Tenu::prend(n);
        let fs = ramfs::fs();
        if d.noeud(&fs).and_then(|p| fs.find_child(p, nom)) == Some(n) { return Ok(tenu); }
        // `tenu` se rend apres `fs` : fermer un nœud peut reprendre l'arborescence.
        drop(fs);
    }
    Err(Error::WouldBlock)
}

/// `liste(dossier, premier, tampon, capacite)` -> octets ecrits, 0 a la fin.
/// Entree : genre u16 (1 fichier, 2 dossier), longueur du nom u16, zero u32,
/// taille u64, nom. Les liens et les identifiants n'y figurent pas.
pub fn liste(args: [u64; 6]) -> Result<u64> {
    let capacite = (args[3] as usize).min(TRANSFERT_MAX);
    avec_dossier(args[0], Rights::READ, |d, _| {
        let vus: Vec<(usize, bool, String)> = {
            let fs = ramfs::fs();
            let parent = d.noeud(&fs).ok_or(Error::NotFound)?;
            fs.enfants(parent)
                .filter(|&n| matches!(fs.nodes[n].kind, NodeKind::File | NodeKind::Dir))
                .filter(|&n| d.montre(fs.nodes[n].name_str()))
                .skip(args[1] as usize)
                .map(|n| (n, fs.nodes[n].kind == NodeKind::Dir, String::from(fs.nodes[n].name_str())))
                .collect()
        };
        let mut sortie = Vec::new();
        for (n, dossier, nom) in &vus {
            if sortie.len() + 16 + nom.len() > capacite { break; }
            let taille = if *dossier { 0 } else { backing::logical_len(*n) as u64 };
            sortie.extend_from_slice(&(1 + *dossier as u16).to_le_bytes());
            sortie.extend_from_slice(&(nom.len() as u16).to_le_bytes());
            sortie.extend_from_slice(&[0; 4]);
            sortie.extend_from_slice(&taille.to_le_bytes());
            sortie.extend_from_slice(nom.as_bytes());
        }
        if sortie.is_empty() && !vus.is_empty() { return Err(Error::BufferTooSmall); }
        usercopy::write(args[2], &sortie)?;
        Ok(sortie.len() as u64)
    })
}

/// `retire(dossier, nom, longueur)` : un fichier, un lien ou un dossier VIDE.
pub fn retire(args: [u64; 6]) -> Result<u64> {
    let nom = lit_nom(args[1], args[2])?;
    avec_dossier(args[0], Rights::WRITE, |d, _| {
        d.enfant(&nom)?;
        // Choisi pour etre lu ou ecrit, pas pour disparaitre.
        if d.seul.is_some() { return Err(refus("natif-retire-choisi", 0)); }
        let mut fs = ramfs::fs();
        let parent = d.noeud(&fs).ok_or(Error::NotFound)?;
        let n = fs.find_child(parent, &nom).ok_or(Error::NotFound)?;
        if backing::est_systeme(n) { return Err(Error::AccessDenied); }
        if fs.nodes[n].kind == NodeKind::Dir && !fs.is_empty_dir(n) { return Err(Error::NotEmpty); }
        fs.touche(parent);
        fs.libere_noeud(n);
        drop(fs);
        crate::kernel::partage::balaie();
        Ok(0)
    })
}

/// `remplace(dossier, nom, longueur, contenu, taille)` : le fichier porte l'ancien
/// contenu ou le nouveau, jamais un melange ni une partie ; au retour, le nouveau
/// est sur le disque. Un appel, la ou POSIX en demande six dans le bon ordre.
pub fn remplace(args: [u64; 6]) -> Result<u64> {
    static SUITE: AtomicU64 = AtomicU64::new(0);
    let nom = lit_nom(args[1], args[2])?;
    if args[4] > REMPLACE_MAX as u64 { return Err(Error::TooLarge); }
    avec_dossier(args[0], Rights::WRITE, |d, _| {
        d.enfant(&nom)?;
        let contenu = usercopy::read(args[3], args[4] as usize)?;
        let s = policy::current();
        let ancien = {
            let fs = ramfs::fs();
            let parent = d.noeud(&fs).ok_or(Error::NotFound)?;
            fs.find_child(parent, &nom)
        };
        if let Some(n) = ancien {
            if !filesystem::node_access_allowed(s, n, AccessMask::WRITE) { return Err(refus("natif-mode", ECRITURE)); }
        }
        let n = {
            let mut fs = ramfs::fs();
            let parent = d.noeud(&fs).ok_or(Error::NotFound)?;
            let cible = fs.find_child(parent, &nom);
            // Un autre l'a cree ou remplace depuis le controle : a refaire.
            if cible != ancien { return Err(Error::WouldBlock); }
            let mode = match cible {
                Some(c) if fs.nodes[c].kind == NodeKind::Dir => return Err(Error::WrongType),
                Some(c) if fs.nodes[c].kind != NodeKind::File || backing::est_systeme(c) => return Err(Error::AccessDenied),
                Some(c) => fs.nodes[c].mode,
                None => 0o644,
            };
            // Jamais un nom deja pris : `touch_at` rendrait le fichier de quelqu'un.
            let provisoire = loop {
                let p = format!(".bo-{}-{}", s.pid, SUITE.fetch_add(1, Ordering::Relaxed));
                if fs.find_child(parent, &p).is_none() { break p; }
            };
            let n = fs.touch_at(parent, &provisoire).map_err(|_| Error::NoSpace)?;
            approprie(&mut fs, n, mode);
            fs.nodes[n].content = contenu;
            // Tout se fait sous cette prise : personne ne voit le nom provisoire.
            if let Some(c) = cible { fs.libere_noeud(c); }
            if !fs.nodes[n].set_name(&nom) { fs.libere_noeud(n); return Err(Error::InvalidArgument); }
            fs.touche(n);
            fs.touche(parent);
            if crate::fs::inotify::actif() {
                crate::fs::inotify::renomme(&fs, n, parent, provisoire.as_bytes());
            }
            n
        };
        crate::kernel::partage::balaie();
        contenu::synchronise(n).map_err(erreur)?;
        Ok(args[4])
    })
}

/// `lit(fichier, position, tampon, taille)` -> octets lus, 0 a la fin.
pub fn lit(args: [u64; 6]) -> Result<u64> {
    avec_fichier(args[0], Rights::READ, |f| {
        let n = f.noeud.noeud();
        let debut = usize::try_from(args[1]).map_err(|_| Error::InvalidArgument)?;
        let voulus = (args[3] as usize).min(TRANSFERT_MAX).min(backing::logical_len(n).saturating_sub(debut));
        contenu::lit(n, debut, voulus, |i, o| usercopy::write(args[2].wrapping_add(i as u64), o).is_ok()).map(|lus| lus as u64).map_err(erreur)
    })
}

/// `ecrit(fichier, position, tampon, taille)` -> octets ecrits (1 Mio au plus).
pub fn ecrit(args: [u64; 6]) -> Result<u64> {
    avec_fichier(args[0], Rights::WRITE, |f| {
        let debut = i64::try_from(args[1]).map_err(|_| Error::InvalidArgument)?;
        let prend = |i: usize, n| usercopy::read(args[2].wrapping_add(i as u64), n).ok();
        contenu::ecrit(f.noeud.noeud(), debut as usize, (args[3] as usize).min(TRANSFERT_MAX), &prend).map(|n| n as u64).map_err(erreur)
    })
}

pub fn taille(args: [u64; 6]) -> Result<u64> {
    avec_fichier(args[0], Rights::INSPECT, |f| Ok(backing::logical_len(f.noeud.noeud()) as u64))
}

pub fn retaille(args: [u64; 6]) -> Result<u64> {
    let voulue = usize::try_from(args[1]).map_err(|_| Error::InvalidArgument)?;
    avec_fichier(args[0], Rights::WRITE, |f| contenu::retaille(f.noeud.noeud(), voulue).map(|()| 0).map_err(erreur))
}

/// Au retour, le contenu du fichier est sur le disque.
pub fn durable(args: [u64; 6]) -> Result<u64> {
    avec_fichier(args[0], Rights::WRITE, |f| contenu::synchronise(f.noeud.noeud()).map(|()| 0).map_err(erreur))
}
