//! BOUCHAUD_PARTAGE_V1 : deux applications se parlent parce que la personne
//! l'a voulu.
//!
//! Une application native ne peut ni en nommer une autre, ni la lancer, ni la
//! voir. Elle propose un GENRE de contenu ; le bureau montre celles qui savent
//! le recevoir ; la personne en choisit une. Chacune recoit un bout du canal,
//! et l'autre apprend de qui il vient. Le canal porte des messages et des
//! poignees reduites : preter un fichier en lecture, c'est l'envoyer.

use super::abi::types::{Error, Result, Rights};
use super::abi::usercopy;
use super::handle;
use super::ipc::channel::ChannelEndpoint;
use super::object::Object;
use crate::kernel::security::{autorisations, natif, policy};
use crate::kernel::sync::{signale_interface, SourceReveil, SpinLock};
use alloc::string::String;
use alloc::vec::Vec;

/// Un bout de canal que son application n'a pas encore pris.
struct Attente { chemin: String, genre: String, de: String, bout: ChannelEndpoint, ouverte: bool }
static ATTENTES: SpinLock<Vec<Attente>> = SpinLock::new(Vec::new());
const ATTENTES_MAX: usize = 8;

/// `choisit(genre, longueur, sortie, capacite)` : rend notre bout du canal ;
/// `sortie` recoit le nom de l'application choisie, termine par un zero.
pub fn choisit(args: [u64; 6]) -> Result<u64> {
    use crate::gui::choix::{demande, Genre, Refus as Non};
    let manifeste = policy::manifeste_courant().ok_or(Error::AccessDenied)?;
    if args[1] > 64 { return Err(Error::InvalidArgument); }
    if args[3] < 256 { return Err(Error::BufferTooSmall); }
    let genre = String::from_utf8(usercopy::read(args[0], args[1] as usize)?).map_err(|_| Error::InvalidArgument)?;
    if !natif::genre_partage(&genre) { return Err(Error::InvalidArgument); }
    let s = policy::current();
    let de = if s.application == 0 { manifeste.nom.clone() } else { autorisations::nom_montre(s.application) };
    let choisi = demande(s.pid, de.clone(), Genre::Partager, &genre).map_err(|r| match r {
        Non::Occupe | Non::ArrierePlan => Error::WouldBlock,
        Non::Annule => Error::Cancelled,
        Non::SansBureau => Error::TimedOut,
    })?;
    let mut nom = choisi.nom.into_bytes();
    nom.push(0);
    usercopy::write(args[2], &nom)?;
    let (notre, bout) = ChannelEndpoint::pair();
    let poignee = handle::install(Object::Channel(notre), Rights::CHANNEL_DEFAULT)?;
    {
        let mut a = ATTENTES.lock();
        if a.len() < ATTENTES_MAX {
            a.push(Attente { chemin: choisi.dossier, genre, de, bout, ouverte: false });
        } else {
            drop(a);
            let _ = handle::current_table().close(poignee);
            return Err(Error::QueueFull);
        }
    }
    signale_interface(SourceReveil::Explicite);
    Ok(poignee.raw())
}

/// Le bureau : l'application a mettre devant pour qu'elle prenne son canal. Une
/// fois par partage.
pub fn a_ouvrir() -> Option<String> {
    ATTENTES.lock().iter_mut().find(|a| !a.ouverte).map(|a| { a.ouverte = true; a.chemin.clone() })
}

/// Elle ne s'ouvre pas : son bout se ferme, et l'autre l'apprend.
pub fn renonce(chemin: &str) {
    let partis: Vec<Attente> = {
        let mut a = ATTENTES.lock();
        let (partis, restent) = core::mem::take(&mut *a).into_iter().partition(|x| x.chemin == chemin && x.ouverte);
        *a = restent;
        partis
    };
    drop(partis);
}

/// Donne au processus `pid`, dont le programme est `chemin`, ce qui l'attend.
/// `envoie` lui porte la charge de `Genre::Partage`.
pub fn livre(pid: u32, chemin: &str, mut envoie: impl FnMut(&[u8]) -> bool) {
    loop {
        let Some(a) = ({
            let mut v = ATTENTES.lock();
            v.iter().position(|a| a.ouverte && a.chemin == chemin).map(|i| v.remove(i))
        }) else { return };
        let Ok(id) = handle::install_for(pid, Object::Channel(a.bout), Rights::CHANNEL_DEFAULT) else { continue };
        let mut charge = Vec::from(id.raw().to_le_bytes());
        charge.extend_from_slice(a.genre.as_bytes());
        charge.push(0);
        charge.extend_from_slice(a.de.as_bytes());
        let livre = envoie(&charge);
        if !livre { let _ = handle::registry::table_for(pid).close(id); }
        crate::serial_println!("BOUCHAUD_PARTAGE_LIVRE pid={} genre={} de=\"{}\" livre={}", pid, a.genre, a.de, livre as u8);
    }
}
