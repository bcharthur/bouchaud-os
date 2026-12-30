//! BOUCHAUD_API_NATIVE_V1 : le reseau d'une application native.
//!
//! Une poignee [`Reseau`] vaut pour UNE destination, annoncee par le manifeste et
//! accordee par la personne : ni balayage, ni serveur inattendu. `connecte` en
//! tire un [`Flux`]. Retirer Internet a l'application coupe les deux.

use alloc::string::String;

use super::abi::types::{Error, HandleId, ObjectKind, Result, Rights};
use super::abi::usercopy;
use super::handle;
use super::object::Object;
use super::stockage::Porte;
use crate::kernel::security::permissions::Permission;
use crate::kernel::timer::monotonic_ns;
use crate::net::ecoute::Ecoute;
use crate::net::flux::{Fin, FluxTcp};
use crate::kernel::sync::SpinLock;

const TRANSFERT_MAX: usize = 1024 * 1024;
/// Copie faite avant d'attendre la place : petite, l'attente peut etre longue.
const ECRITURE_MAX: usize = 64 * 1024;

pub struct Reseau { hote: String, port: u16, porte: Porte }

impl Reseau {
    pub fn vers(hote: &str, port: u16, porte: Porte) -> Reseau { Reseau { hote: String::from(hote), port, porte } }
}

/// BOUCHAUD_SERVICE_V1 : le port que son manifeste annonce, sur le reseau local.
/// Vide : l'acces a ete retire.
pub struct Service { ecoute: SpinLock<Option<Ecoute>>, porte: Porte }

impl Service {
    pub fn sur(port: u16, porte: Porte) -> Result<Service> {
        let ecoute = Ecoute::ouvre(port).ok_or(Error::AlreadyExists)?;
        Ok(Service { ecoute: SpinLock::new(Some(ecoute)), porte })
    }
}

pub struct Flux { tcp: FluxTcp, porte: Porte }

/// L'acces est retire (`security::retrait`) : les connexions de l'application se
/// ferment, chez elle comme chez qui elle les a pretees. Rend leur nombre.
pub fn coupe(application: u16, permission: Permission) -> usize {
    let mut n = 0;
    handle::registry::pour_chaque(|o| {
        match o {
            Object::Flux(f) if f.porte.est(application, permission) => n += f.tcp.coupe() as usize,
            Object::Service(s) if s.porte.est(application, permission) => n += s.ecoute.lock().take().is_some() as usize,
            _ => {}
        }
    });
    n
}

/// `connecte(reseau)` -> flux. Attend l'issue ; un signal l'interrompt.
pub fn connecte(args: [u64; 6]) -> Result<u64> {
    let e = handle::current_table().lookup_kind(HandleId::from_raw(args[0]), Rights::READ | Rights::WRITE, ObjectKind::Reseau)?;
    let Object::Reseau(r) = e.object.as_ref() else { return Err(Error::WrongType) };
    r.porte.verifie()?;
    let ip = crate::net::resolve(&r.hote).ok_or(Error::NotFound)?;
    // Un nom public peut designer la machine elle-meme : ses services locaux ne
    // sont pas a l'application.
    if ip[0] == 127 || ip[0] == 0 || ip == crate::net::our_ip() { return Err(Error::AccessDenied); }
    let tcp = FluxTcp::ouvre(ip, r.port).ok_or(Error::PeerClosed)?;
    // Retire pendant l'attente : ce qui vient de s'ouvrir se referme ici.
    r.porte.verifie()?;
    Ok(handle::install(Object::Flux(Flux { tcp, porte: r.porte }), e.rights)?.raw())
}

/// `accueille(service, delai)` -> flux de la prochaine connexion.
pub fn accueille(args: [u64; 6]) -> Result<u64> {
    let flux = attend(args[0], Rights::READ | Rights::WRITE, ObjectKind::Service, args[1], |o| {
        let Object::Service(s) = o else { return Err(Error::WrongType) };
        s.porte.verifie()?;
        let ecoute = s.ecoute.lock();
        let e = ecoute.as_ref().ok_or(Error::AccessDenied)?;
        Ok(e.accueille().map(|(qui, conn)| Flux { tcp: FluxTcp::accueilli(qui, e.port(), conn), porte: s.porte }))
    })?;
    // Retire a l'instant : ce qui vient de s'ouvrir se referme ici.
    flux.porte.verifie()?;
    Ok(handle::install(Object::Flux(flux), Rights::RESEAU_DEFAULT)?.raw())
}

/// `adresse(service)` -> ou les autres le joignent : IPv4, puis port.
pub fn adresse(args: [u64; 6]) -> Result<u64> {
    let e = handle::current_table().lookup_kind(HandleId::from_raw(args[0]), Rights::READ, ObjectKind::Service)?;
    let Object::Service(s) = e.object.as_ref() else { return Err(Error::WrongType) };
    s.porte.verifie()?;
    let port = s.ecoute.lock().as_ref().ok_or(Error::AccessDenied)?.port();
    let ip = crate::net::our_ip();
    if ip == [0; 4] { return Err(Error::NotFound); }
    Ok((u32::from_be_bytes(ip) as u64) << 16 | port as u64)
}

/// Reessaie `f` jusqu'a un resultat, l'echeance ou le retrait de l'acces.
///
/// BOUCHAUD_ATTENTE_SANS_TENIR_V1 : l'objet se cherche a chaque tour, et ne se
/// tient jamais en dormant. Une application fermee meurt dans son sommeil, sans
/// derouler sa pile : ce qu'elle tiendrait ne serait jamais rendu, et son port ou
/// sa connexion resteraient ouverts jusqu'au redemarrage.
pub(super) fn attend<R>(id: u64, droits: Rights, genre: ObjectKind, delai_ns: u64, mut f: impl FnMut(&Object) -> Result<Option<R>>) -> Result<R> {
    let echeance = monotonic_ns().saturating_add(delai_ns);
    let _signalable = crate::kernel::task::AttenteSignalable::entre();
    let mut tours = 0;
    loop {
        {
            let e = handle::current_table().lookup_kind(HandleId::from_raw(id), droits, genre)?;
            if let Some(r) = f(e.object.as_ref())? { return Ok(r); }
        }
        if delai_ns == 0 { return Err(Error::WouldBlock); }
        if monotonic_ns() >= echeance || crate::kernel::task::signal_interrompt_attente() { return Err(Error::TimedOut); }
        crate::kernel::task::attends_io_adaptatif(&mut tours);
    }
}

fn sur_flux<R>(id: u64, droit: Rights, delai_ns: u64, mut f: impl FnMut(&FluxTcp) -> core::result::Result<Option<R>, Fin>) -> Result<R> {
    attend(id, droit, ObjectKind::Flux, delai_ns, |o| {
        let Object::Flux(flux) = o else { return Err(Error::WrongType) };
        flux.porte.verifie()?;
        f(&flux.tcp).map_err(|_| Error::PeerClosed)
    })
}

/// `lit(flux, tampon, taille, delai)` -> octets, 0 quand l'autre a fini. Une
/// connexion perdue rend `PeerClosed` : jamais prise pour une fin normale.
pub fn lit(args: [u64; 6]) -> Result<u64> {
    let voulus = (args[2] as usize).min(TRANSFERT_MAX);
    if voulus == 0 { return Err(Error::InvalidArgument); }
    // Le tampon se juge avant : des octets retires du flux ne se rendent pas.
    usercopy::validate_write(args[1], voulus)?;
    let octets = sur_flux(args[0], Rights::READ, args[3], |tcp| tcp.recoit(voulus))?;
    usercopy::write(args[1], &octets)?;
    Ok(octets.len() as u64)
}

/// `ecrit(flux, tampon, taille, delai)` -> octets acceptes, au moins un.
pub fn ecrit(args: [u64; 6]) -> Result<u64> {
    if args[2] == 0 { return Ok(0); }
    let octets = usercopy::read(args[1], (args[2] as usize).min(ECRITURE_MAX))?;
    sur_flux(args[0], Rights::WRITE, args[3], |tcp| tcp.envoie(&octets)).map(|n| n as u64)
}
