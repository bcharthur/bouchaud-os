//! Base d'utilisateurs dynamique et session courante.
//!
//! Table a taille fixe (aucune allocation) : on peut ajouter, supprimer, lister
//! et modifier des comptes a l'execution (`useradd`, `userdel`, `passwd`...).
//! Par defaut deux comptes existent : `root` (uid 0) et `guest` (uid 1000).

pub mod identifiants;
pub mod motdepasse;
pub mod verrou;

use alloc::{string::String, vec::Vec};
use core::sync::atomic::{AtomicU16, Ordering};

use crate::kernel::sync::SpinLock;
use motdepasse::{Empreinte, ITERATIONS_DEFAUT, LONGUEUR_SEL};

pub const MAX_USERS: usize = 16;
const NAME_LEN: usize = 32;
const HOME_LEN: usize = 48;

#[derive(Copy, Clone)]
struct UserRec {
    used: bool,
    name: [u8; NAME_LEN],
    name_len: usize,
    /// L'empreinte du mot de passe, JAMAIS le mot de passe.
    empreinte: Empreinte,
    /// Code PIN et schema : deux autres facteurs, deux autres empreintes
    /// (sels propres, domaines separes), jamais le secret.
    pin: Empreinte,
    schema: Empreinte,
    home: [u8; HOME_LEN],
    home_len: usize,
    uid: u16,
    gid: u16,
}

impl UserRec {
    const fn empty() -> Self {
        Self {
            used: false,
            name: [0; NAME_LEN], name_len: 0,
            empreinte: Empreinte::verrouille(),
            pin: Empreinte::verrouille(),
            schema: Empreinte::verrouille(),
            home: [0; HOME_LEN], home_len: 0,
            uid: 0, gid: 0,
        }
    }

    fn name_str(&self) -> &str {
        unsafe { core::str::from_utf8_unchecked(&self.name[..self.name_len]) }
    }

    fn home_str(&self) -> &str {
        unsafe { core::str::from_utf8_unchecked(&self.home[..self.home_len]) }
    }

    fn mot_de_passe_correct(&self, pass: &str) -> bool {
        self.empreinte.verifie(pass)
    }

    fn facteur(&mut self, f: Facteur) -> &mut Empreinte {
        match f {
            Facteur::MotDePasse => &mut self.empreinte,
            Facteur::Pin => &mut self.pin,
            Facteur::Schema => &mut self.schema,
        }
    }

    /// Masque des facteurs que ce compte sait verifier (bits de `Facteur::bit`).
    fn facteurs(&self) -> u8 {
        [(Facteur::MotDePasse, &self.empreinte), (Facteur::Pin, &self.pin), (Facteur::Schema, &self.schema)]
            .iter().filter(|(_, e)| !e.est_verrouille()).fold(0, |m, (f, _)| m | f.bit())
    }
}

/// BOUCHAUD_COMPTES_VERROU_V1 : le Terminal, l'ecran de verrouillage et les
/// appels systeme lisent la table depuis des coeurs differents. Une empreinte se
/// derive (PBKDF2, des millisecondes) toujours HORS du verrou.
static USERS: SpinLock<[UserRec; MAX_USERS]> = SpinLock::new([UserRec::empty(); MAX_USERS]);

/// L'uid de l'utilisateur connecte.
static SESSION: AtomicU16 = AtomicU16::new(0);

fn copy_into(dst: &mut [u8], src: &str) -> usize {
    let bytes = src.as_bytes();
    let n = if bytes.len() > dst.len() { dst.len() } else { bytes.len() };
    dst[..n].copy_from_slice(&bytes[..n]);
    n
}

/// Une copie du compte : ce que l'appelant lit ne change pas sous lui.
fn compte(voulu: impl Fn(&UserRec) -> bool) -> Option<UserRec> {
    USERS.lock().iter().find(|u| u.used && voulu(u)).copied()
}

fn compte_nomme(name: &str) -> Option<UserRec> { compte(|u| u.name_str() == name) }

/// Tous les comptes, dans l'ordre de la table.
fn comptes() -> Vec<UserRec> { USERS.lock().iter().filter(|u| u.used).copied().collect() }

/// Change un compte sous le verrou.
fn modifie(name: &str, f: impl FnOnce(&mut UserRec) -> Result<(), &'static str>) -> Result<(), &'static str> {
    match USERS.lock().iter_mut().find(|u| u.used && u.name_str() == name) {
        Some(u) => f(u),
        None => Err("utilisateur inconnu"),
    }
}

/// Cree un compte SANS mot de passe utilisable.
///
/// C'est l'etat des comptes du systeme au demarrage : ils existent, ils ont un
/// uid et un repertoire, et rien ne les ouvre tant que `passwd` n'a pas pose
/// de mot de passe.
fn create_verrouille(name: &str, uid: u16, home: &str) -> Result<u16, &'static str> {
    installe(name, Empreinte::verrouille(), Some(uid), home)
}

/// Sans `uid`, le premier libre (>= 1001) : choisi sous le verrou, deux creations
/// simultanees n'ont pas le meme.
fn installe(
    name: &str,
    empreinte: Empreinte,
    uid: Option<u16>,
    home: &str,
) -> Result<u16, &'static str> {
    if name.is_empty() { return Err("nom vide"); }
    if name.len() > NAME_LEN { return Err("nom trop long"); }
    let mut table = USERS.lock();
    if table.iter().any(|u| u.used && u.name_str() == name) { return Err("utilisateur deja existant"); }
    let uid = match uid {
        Some(uid) => uid,
        None => table.iter().filter(|u| u.used).map(|u| u.uid).fold(1000, u16::max)
            .checked_add(1).ok_or("plus d'uid libre")?,
    };
    let u = table.iter_mut().find(|u| !u.used).ok_or("table utilisateurs pleine")?;
    *u = UserRec::empty();
    u.used = true;
    u.uid = uid;
    u.gid = uid;
    u.name_len = copy_into(&mut u.name, name);
    u.empreinte = empreinte;
    u.home_len = copy_into(&mut u.home, home);
    Ok(uid)
}

/// Initialise la base avec les comptes par defaut : root et guest.
///
/// # Aucun mot de passe par defaut
///
/// Les deux comptes naissaient avec leur propre nom comme mot de passe --
/// `root:root`, `guest:guest`. Un identifiant par defaut connu n'est pas une
/// commodite, c'est une porte : il est le meme sur toutes les installations, il
/// n'est presque jamais change, et il suffit a lui seul pour prendre l'uid 0.
///
/// Les comptes naissent donc VERROUILLES. Aucun mot de passe ne les ouvre, pas
/// meme la chaine vide, tant que `passwd` n'en a pas pose un. C'est un etat sur
/// par defaut : refuser est toujours recuperable, accepter ne l'est pas.
pub fn init() {
    *USERS.lock() = [UserRec::empty(); MAX_USERS];
    let _ = create_verrouille("root", 0, "/");
    let _ = create_verrouille("guest", 1000, "/home/guest");
    SESSION.store(0, Ordering::Release);
}

/// Ajoute un utilisateur (home = /home/<nom>). Renvoie son uid.
pub fn add_user(name: &str, pass: &str) -> Result<u16, &'static str> {
    let empreinte = Empreinte::nouvelle(pass, sel_neuf(), ITERATIONS_DEFAUT);
    installe(name, empreinte, None, &alloc::format!("/home/{}", name))
}

/// Supprime un utilisateur par nom. root (uid 0) ne peut pas etre supprime.
pub fn remove_user(name: &str) -> Result<(), &'static str> {
    modifie(name, |u| {
        if u.uid == 0 { return Err("impossible de supprimer root"); }
        u.used = false;
        Ok(())
    })
}

/// Change le mot de passe d'un utilisateur.
///
/// Un sel NEUF a chaque changement : reutiliser l'ancien laisserait un
/// attaquant qui a vu les deux empreintes savoir que le mot de passe a change
/// sans changer de sel, et reutiliser le travail deja fait sur le premier.
pub fn set_password(name: &str, pass: &str) -> Result<(), &'static str> {
    let empreinte = Empreinte::nouvelle(pass, sel_neuf(), ITERATIONS_DEFAUT);
    suit_le_volume(name, pass)?;
    modifie(name, |u| { u.empreinte = empreinte; Ok(()) })
}

/// Le volume chiffre s'ouvre par le mot de passe de root : l'un change, l'autre
/// aussi, ou aucun des deux.
fn suit_le_volume(name: &str, pass: &str) -> Result<(), &'static str> {
    if uid_of_name(name) != Some(0) || !crate::fs::chiffrement::actif() { return Ok(()); }
    crate::fs::chiffrement::change_secret(pass)
}

/// Le volume vient de s'ouvrir avec `mot` : la session en cours s'en souvient, pour
/// se deverrouiller. Rien n'en est ecrit (`identifiants::exporte`).
pub fn retient(name: &str, mot: &str) {
    let empreinte = Empreinte::nouvelle(mot, sel_neuf(), ITERATIONS_DEFAUT);
    let _ = modifie(name, |u| { u.empreinte = empreinte; Ok(()) });
}

/// Sans son mot de passe, un volume chiffre ne s'ouvrirait plus.
fn garde_le_volume(name: &str) -> Result<(), &'static str> {
    if uid_of_name(name) == Some(0) && crate::fs::chiffrement::actif() { return Err("ce mot de passe ouvre vos fichiers chiffr\u{e9}s"); }
    Ok(())
}

/// Verrouille un compte : plus aucun mot de passe ne l'ouvre.
pub fn verrouille(name: &str) -> Result<(), &'static str> {
    garde_le_volume(name)?;
    modifie(name, |u| { u.empreinte = Empreinte::verrouille(); Ok(()) })
}

/// Ce compte est-il sans mot de passe utilisable ?
pub fn est_verrouille(name: &str) -> bool {
    compte_nomme(name).map_or(true, |u| u.empreinte.est_verrouille())
}

/// Aucun compte n'a de mot de passe utilisable.
///
/// Vrai au tout premier demarrage. L'ecran de connexion s'en sert pour
/// proposer l'enrolement plutot que de refuser indefiniment : sans mot de
/// passe par defaut ET sans enrolement, la machine serait inaccessible.
pub fn aucun_mot_de_passe_defini() -> bool {
    compte(|u| !u.empreinte.est_verrouille()).is_none()
}

// --- Facteurs d'ouverture --------------------------------------------------

use verrou::Facteur;

/// Masque des facteurs que ce compte sait verifier (bits de `Facteur::bit`).
pub fn facteurs_disponibles(name: &str) -> u8 {
    compte_nomme(name).map_or(0, |u| u.facteurs())
}

/// Union des facteurs de tous les comptes : y a-t-il quelque chose a demander ?
pub fn une_session_est_protegee() -> bool {
    compte(|u| u.facteurs() != 0).is_some()
}

/// Les uid des comptes qui protegent la session (au moins un facteur), dans
/// l'ordre de la table. Rend leur nombre.
pub fn comptes_proteges(sortie: &mut [u16; MAX_USERS]) -> usize {
    let mut n = 0;
    for u in USERS.lock().iter().filter(|u| u.used && u.facteurs() != 0) {
        sortie[n] = u.uid;
        n += 1;
    }
    n
}

/// Verifie un facteur. `saisie` est le texte presente ; pour un schema, sa forme
/// canonique (`"14789"`). Un facteur non pose refuse toujours.
pub fn verifie_facteur(name: &str, f: Facteur, saisie: &str) -> bool {
    let Some(mut u) = compte_nomme(name) else { return false };
    let texte = alloc::format!("{}{}", f.domaine(), saisie);
    u.facteur(f).verifie(&texte)
}

/// Pose (ou remplace) un facteur apres controle de sa force. Sel neuf a chaque
/// pose. Ne persiste pas : voir `identifiants::persiste`.
pub fn pose_facteur(name: &str, f: Facteur, secret: &str) -> Result<(), &'static str> {
    match f {
        Facteur::MotDePasse => verrou::mot_de_passe_valide(secret)?,
        Facteur::Pin => verrou::pin_valide(secret)?,
        Facteur::Schema => {
            let mut points = [0u8; verrou::SCHEMA_MAX];
            let n = verrou::schema_depuis_texte(secret, &mut points).ok_or("schema illisible")?;
            verrou::schema_valide(&points[..n])?;
        }
    }
    let texte = alloc::format!("{}{}", f.domaine(), secret);
    let empreinte = Empreinte::nouvelle(&texte, sel_neuf(), ITERATIONS_DEFAUT);
    if f == Facteur::MotDePasse { suit_le_volume(name, secret)?; }
    modifie(name, |u| { *u.facteur(f) = empreinte; Ok(()) })
}

/// Retire un facteur. On ne retire jamais le DERNIER facteur d'un compte qui
/// protege la session : ce serait l'ouvrir sans le dire.
pub fn retire_facteur(name: &str, f: Facteur) -> Result<(), &'static str> {
    if f == Facteur::MotDePasse { garde_le_volume(name)?; }
    modifie(name, |u| {
        if u.facteurs() != 0 && u.facteurs() & !f.bit() == 0 {
            return Err("c'est le dernier facteur : utilisez `session retire-tout`");
        }
        *u.facteur(f) = Empreinte::verrouille();
        Ok(())
    })
}

/// Retire tous les facteurs d'un compte (la session n'est plus protegee).
pub fn retire_tous_facteurs(name: &str) -> Result<(), &'static str> {
    garde_le_volume(name)?;
    modifie(name, |u| {
        for f in [Facteur::MotDePasse, Facteur::Pin, Facteur::Schema] { *u.facteur(f) = Empreinte::verrouille(); }
        Ok(())
    })
}

/// Un sel tire de la source d'aleas du noyau.
fn sel_neuf() -> [u8; LONGUEUR_SEL] {
    let mut sel = [0u8; LONGUEUR_SEL];
    crate::net::security::tls::rng::fill(&mut sel);
    sel
}

/// Verifie un couple (nom, mot de passe). Renvoie l'uid en cas de succes.
pub fn authenticate(name: &str, pass: &str) -> Option<u16> {
    let u = compte_nomme(name)?;
    u.mot_de_passe_correct(pass).then_some(u.uid)
}

/// Resout un nom d'utilisateur en uid.
pub fn uid_of_name(name: &str) -> Option<u16> {
    compte_nomme(name).map(|u| u.uid)
}

/// Renvoie le nom associe a un uid (ou "?" si inconnu).
pub fn name_of_uid(uid: u16) -> String {
    compte(|u| u.uid == uid).map_or_else(|| String::from("?"), |u| String::from(u.name_str()))
}

/// Renvoie le repertoire d'accueil associe a un uid (ou "/").
pub fn home_of_uid(uid: u16) -> String {
    compte(|u| u.uid == uid).map_or_else(|| String::from("/"), |u| String::from(u.home_str()))
}

/// Existe-t-il un compte pour cet uid ?
pub fn uid_exists(uid: u16) -> bool {
    compte(|u| u.uid == uid).is_some()
}

/// Liste tous les comptes (commande `users`).
pub fn list() {
    for u in comptes() {
        crate::println!("{}:x:{}:{}:{}", u.name_str(), u.uid, u.gid, u.home_str());
    }
}

/// Cree dans le RAMFS les repertoires d'accueil manquants (mode 700).
pub fn create_home_dirs() {
    let comptes = comptes();
    let mut fs = crate::fs::ramfs::fs();
    for u in &comptes {
        let home = u.home_str();
        if home == "/" || fs.resolve(home, 0).is_some() { continue; }
        if let Some((parent, name)) = fs.resolve_parent_name(home, 0) {
            if let Ok(idx) = fs.mkdir_at(parent, name) {
                fs.nodes[idx].uid = u.uid;
                fs.nodes[idx].gid = u.uid;
                fs.nodes[idx].mode = 0o700;
            }
        }
    }
}

// --- Session ---------------------------------------------------------------

/// La session courante, telle qu'elle est a cet instant.
#[derive(Clone, Copy)]
pub struct Session {
    uid: u16,
}

impl Session {
    pub fn uid(&self) -> u16 { self.uid }
    pub fn gid(&self) -> u16 { self.uid }
    pub fn is_root(&self) -> bool { self.uid == 0 }
    pub fn username(&self) -> String { name_of_uid(self.uid) }
    pub fn home(&self) -> String { home_of_uid(self.uid) }
}

pub fn session() -> Session { Session { uid: SESSION.load(Ordering::Acquire) } }

/// Ouvre la session de `uid`.
pub fn ouvre_session(uid: u16) { SESSION.store(uid, Ordering::Release) }
