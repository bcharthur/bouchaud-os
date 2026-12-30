//! La poignee derriere chaque objet : ce qu'elle permet, et rien d'autre.

use crate::abi::{numbers as nr, types::{Error as Code, Rights}};
use std::fmt;

/// Pourquoi le systeme a dit non.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// Le manifeste ne l'annonce pas, ou la personne ne l'a pas permis (ou plus).
    Refuse,
    Introuvable,
    ExisteDeja,
    /// Un dossier ne se retire que vide.
    NonVide,
    /// L'autre extremite est fermee ou la connexion est perdue.
    Ferme,
    Delai,
    PlusDePlace,
    TropGrand,
    Invalide,
    /// Le disque ou la carte reseau a echoue.
    Materiel,
    /// La personne a renonce.
    Annule,
    /// Rien ne prouve que c'est le bon serveur, ou ce qu'il envoie a ete touche.
    PasSur,
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Error::Refuse => "accès refusé",
            Error::Introuvable => "introuvable",
            Error::ExisteDeja => "existe déjà",
            Error::NonVide => "le dossier n'est pas vide",
            Error::Ferme => "connexion fermée",
            Error::Delai => "pas de réponse à temps",
            Error::PlusDePlace => "plus de place",
            Error::TropGrand => "trop grand",
            Error::Invalide => "demande invalide",
            Error::Materiel => "le matériel a échoué",
            Error::Annule => "annulé",
            Error::PasSur => "la connexion n'est pas sûre",
        })
    }
}

impl std::error::Error for Error {}

impl From<Error> for std::io::Error {
    fn from(e: Error) -> Self {
        use std::io::ErrorKind as K;
        let genre = match e {
            Error::Refuse => K::PermissionDenied,
            Error::Introuvable => K::NotFound,
            Error::ExisteDeja => K::AlreadyExists,
            Error::Ferme => K::BrokenPipe,
            Error::Delai => K::TimedOut,
            Error::Invalide => K::InvalidInput,
            _ => K::Other,
        };
        std::io::Error::new(genre, e)
    }
}

fn erreur(code: i64) -> Error {
    const REFUS: i64 = Code::AccessDenied as i64;
    const ABSENT: i64 = Code::NotFound as i64;
    const EXISTE: i64 = Code::AlreadyExists as i64;
    const NON_VIDE: i64 = Code::NotEmpty as i64;
    const FERME: i64 = Code::PeerClosed as i64;
    const DELAI: i64 = Code::TimedOut as i64;
    const ATTENDRE: i64 = Code::WouldBlock as i64;
    const PLACE: i64 = Code::NoSpace as i64;
    const PLEIN: i64 = Code::QueueFull as i64;
    const GRAND: i64 = Code::TooLarge as i64;
    const COURT: i64 = Code::BufferTooSmall as i64;
    const MATERIEL: i64 = Code::DeviceError as i64;
    const ANNULE: i64 = Code::Cancelled as i64;
    match -code {
        REFUS => Error::Refuse,
        ABSENT => Error::Introuvable,
        EXISTE => Error::ExisteDeja,
        NON_VIDE => Error::NonVide,
        FERME => Error::Ferme,
        DELAI | ATTENDRE => Error::Delai,
        PLACE | PLEIN => Error::PlusDePlace,
        GRAND | COURT => Error::TropGrand,
        MATERIEL => Error::Materiel,
        ANNULE => Error::Annule,
        _ => Error::Invalide,
    }
}

/// Un appel natif.
///
/// # Safety
/// Les adresses passees doivent designer de la memoire valide pour cet appel.
pub(crate) unsafe fn appel(numero: u64, a: [u64; 6]) -> Result<u64> {
    let r: i64;
    std::arch::asm!("syscall", inlateout("rax") numero as i64 => r, in("rdi") a[0], in("rsi") a[1], in("rdx") a[2],
        in("r10") a[3], in("r8") a[4], in("r9") a[5], lateout("rcx") _, lateout("r11") _, options(nostack));
    if r < 0 { Err(erreur(r)) } else { Ok(r as u64) }
}

/// L'API de CE systeme, peut-etre plus ancien que l'application : (majeure, mineure).
pub fn version() -> (u16, u16) {
    // SAFETY : aucun argument.
    let v = unsafe { appel(nr::VERSION, [0; 6]) }.unwrap_or(0);
    ((v >> 16) as u16, v as u16)
}

/// Un droit sur UN objet. Le noyau refuse tout ce qu'elle ne porte pas ; elle se
/// ferme quand elle disparait.
#[derive(Debug, PartialEq, Eq)]
pub struct Capability(u64);

impl Capability {
    pub(crate) fn depuis(id: u64) -> Capability { Capability(id) }
    pub(crate) fn id(&self) -> u64 { self.0 }

    /// La racine que ce programme demande (`stockage.rs::obtient`).
    pub(crate) fn obtient(genre: u64, objet: &str) -> Result<Capability> {
        // SAFETY : `objet` vit pendant l'appel.
        unsafe { appel(nr::ACCES_OBTIENT, [genre, objet.as_ptr() as u64, objet.len() as u64, 0, 0, 0]) }.map(Capability)
    }

    /// De meme, pour ce qui se nomme par un nombre.
    pub(crate) fn obtient_nombre(genre: u64, nombre: u64) -> Result<Capability> {
        // SAFETY : aucun pointeur.
        unsafe { appel(nr::ACCES_OBTIENT, [genre, nombre, 0, 0, 0, 0]) }.map(Capability)
    }

    fn info(&self) -> Result<[u32; 4]> {
        let mut o = [0u32; 4];
        // SAFETY : `o` fait les 16 octets que l'appel ecrit.
        unsafe { appel(nr::HANDLE_INFO, [self.0, o.as_mut_ptr() as u64, 0, 0, 0, 0]) }?;
        Ok(o)
    }
    pub fn droits(&self) -> Result<Rights> { self.info().map(|o| Rights(o[1])) }

    /// Une seconde poignee sur le meme objet, avec CES droits. En demander un
    /// que celle-ci n'a pas est refuse.
    pub fn reduite(&self, droits: Rights) -> Result<Capability> {
        // SAFETY : aucun pointeur.
        unsafe { appel(nr::HANDLE_DUP, [self.0, droits.0 as u64, 0, 0, 0, 0]) }.map(Capability)
    }
}

impl Drop for Capability {
    fn drop(&mut self) {
        // SAFETY : aucun pointeur ; la poignee n'est rendue qu'ici.
        let _ = unsafe { appel(nr::HANDLE_CLOSE, [self.0, 0, 0, 0, 0, 0]) };
    }
}
