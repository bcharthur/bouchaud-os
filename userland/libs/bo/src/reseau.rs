//! Le reseau : une destination annoncee dans le manifeste, et rien d'autre.

use crate::abi::numbers as nr;
use crate::capacite::{appel, Capability, Error, Result};
use bouchaud_tls::handshake::{self, EtatFlux, Plateforme, Transport};
use bouchaud_tls::http;
pub use bouchaud_tls::http::Reponse;
use std::io::{self, Read, Write};
use std::time::{Duration, SystemTime};

/// Le droit de joindre `hote:port`.
pub struct Network { capacite: Capability, pub(crate) hote: String }

impl Network {
    /// La personne est interrogee la premiere fois.
    pub fn vers(destination: &str) -> Result<Network> {
        let hote = destination.rsplit_once(':').map_or(destination, |(h, _)| h).to_string();
        Capability::obtient(4, destination).map(|capacite| Network { capacite, hote })
    }

    pub fn connecte(&self) -> Result<Stream> {
        // SAFETY : aucun pointeur.
        unsafe { appel(nr::RESEAU_CONNECTE, [self.capacite.id(), 0, 0, 0, 0, 0]) }
            .map(|id| Stream { capacite: Capability::depuis(id), delai: Duration::from_secs(30) })
    }

    /// La meme connexion, chiffree (TLS 1.3, BOUCHAUD_BO_SUR_V1). Le serveur doit
    /// prouver qu'il est l'hote annonce au manifeste, devant les autorites du
    /// systeme ; sinon [`Error::PasSur`], et rien ne lui est envoye. Il n'y a
    /// pas de reglage pour s'en passer.
    pub fn securise(&self) -> Result<Secure> {
        let secondes = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let conduit = Conduit { flux: self.connecte()?, recu: Vec::new(), fin: false, panne: None };
        let mut session = handshake::connect(conduit, &self.hote, &Plateforme { aleatoire, maintenant: http::stamp_unix(secondes) })
            .map_err(|raison| { crate::journal(&format!("bo: {} : {raison}", self.hote)); Error::PasSur })?;
        let r = &session.report;
        if !(r.trusted && r.hostname_ok && !r.expired) {
            crate::journal(&format!("bo: {} : certificat refuse ({})", self.hote, r.detail));
            session.close();
            return Err(Error::PasSur);
        }
        Ok(Secure { session, reste: Vec::new() })
    }

    pub fn capacite(&self) -> &Capability { &self.capacite }
    /// Recu d'un autre fil. Une autre APPLICATION ne peut pas s'en servir.
    pub fn recu(capacite: Capability) -> Network { Network { capacite, hote: String::new() } }
}

/// BOUCHAUD_SERVICE_V1 : attendre les appareils du reseau local sur le port
/// annonce par `ecoute:`. Rien d'Internet n'y arrive.
pub struct Service { capacite: Capability }

impl Service {
    /// La personne est interrogee la premiere fois. [`Error::ExisteDeja`] : ce port
    /// est deja pris.
    pub fn ouvre(port: u16) -> Result<Service> { Capability::obtient_nombre(5, port as u64).map(|capacite| Service { capacite }) }

    /// La prochaine connexion. [`Error::Delai`] : personne n'est venu.
    pub fn accueille(&self, delai: Duration) -> Result<Stream> {
        let ns = delai.as_nanos().min(u64::MAX as u128) as u64;
        // SAFETY : aucun pointeur.
        unsafe { appel(nr::SERVICE_ACCUEILLE, [self.capacite.id(), ns, 0, 0, 0, 0]) }
            .map(|id| Stream { capacite: Capability::depuis(id), delai: Duration::from_secs(30) })
    }

    /// Ou les autres le joignent, a montrer a la personne.
    pub fn adresse(&self) -> Result<std::net::SocketAddrV4> {
        // SAFETY : aucun pointeur.
        unsafe { appel(nr::SERVICE_ADRESSE, [self.capacite.id(), 0, 0, 0, 0, 0]) }
            .map(|a| std::net::SocketAddrV4::new(((a >> 16) as u32).into(), a as u16))
    }
}

/// Une connexion ouverte. [`Read`] rend 0 quand l'autre a FINI ; une connexion
/// perdue est une erreur, jamais une fin.
pub struct Stream { capacite: Capability, delai: Duration }

impl Stream {
    /// Le temps laisse a chaque lecture et ecriture (30 s au depart).
    pub fn delai(&mut self, delai: Duration) { self.delai = delai; }
    /// Attend que l'autre raccroche, apres avoir tout ecrit : lacher la connexion
    /// plus tot abandonnerait ce que le reseau a perdu et qui reste a renvoyer.
    /// [`Error::Ferme`] : il a coupe avant d'avoir tout recu.
    pub fn termine(mut self, delai: Duration) -> Result<()> {
        let fin = std::time::Instant::now() + delai;
        let mut b = [0; 4096];
        while let Some(reste) = fin.checked_duration_since(std::time::Instant::now()) {
            self.delai(reste);
            if self.echange(nr::FLUX_LIT, b.as_mut_ptr() as u64, b.len())? == 0 { return Ok(()); }
        }
        Err(Error::Delai)
    }
    fn echange(&self, numero: u64, ou: u64, n: usize) -> Result<usize> {
        if n == 0 { return Ok(0); }
        let ns = self.delai.as_nanos().clamp(1, u64::MAX as u128) as u64;
        // SAFETY : les appelants passent une tranche de `n` octets.
        unsafe { appel(numero, [self.capacite.id(), ou, n as u64, ns, 0, 0]) }.map(|n| n as usize)
    }
}

impl Read for Stream {
    fn read(&mut self, o: &mut [u8]) -> io::Result<usize> { self.echange(nr::FLUX_LIT, o.as_mut_ptr() as u64, o.len()).map_err(io::Error::from) }
}
impl Write for Stream {
    fn write(&mut self, o: &[u8]) -> io::Result<usize> { self.echange(nr::FLUX_ECRIT, o.as_ptr() as u64, o.len()).map_err(io::Error::from) }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

/// Une connexion chiffree avec un serveur verifie. [`Read`] rend 0 quand il a DIT
/// sa fin ; une coupure ou un octet change en route est une erreur.
pub struct Secure { session: handshake::Session<Conduit>, reste: Vec<u8> }

impl Secure {
    /// Le temps laisse a chaque lecture et ecriture (30 s au depart).
    pub fn delai(&mut self, delai: Duration) { self.session.conn.flux.delai(delai); }
    pub(crate) fn panne(&self) -> Error { self.session.conn.panne.unwrap_or(if self.session.conn.fin { Error::Ferme } else { Error::PasSur }) }
    pub(crate) fn bloc(&mut self) -> Result<Option<Vec<u8>>> { self.session.recois().map_err(|_| self.panne()) }
}

impl Read for Secure {
    fn read(&mut self, o: &mut [u8]) -> io::Result<usize> {
        if o.is_empty() { return Ok(0); }
        if self.reste.is_empty() {
            let Some(bloc) = self.bloc()? else { return Ok(0) };
            self.reste = bloc;
        }
        let n = o.len().min(self.reste.len());
        o[..n].copy_from_slice(&self.reste[..n]);
        self.reste.drain(..n);
        Ok(n)
    }
}
impl Write for Secure {
    fn write(&mut self, o: &[u8]) -> io::Result<usize> {
        // La taille maximale d'un record.
        let n = o.len().min(1 << 14);
        if n > 0 && !self.session.send_app(&o[..n]) { return Err(self.panne().into()); }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
impl Drop for Secure {
    fn drop(&mut self) { self.session.close(); }
}

/// Le [`Stream`] vu par la pile TLS du systeme.
struct Conduit { flux: Stream, recu: Vec<u8>, fin: bool, panne: Option<Error> }

impl Transport for Conduit {
    fn fill(&mut self, voulu: usize) -> bool {
        while self.recu.len() < voulu {
            if self.fin || self.panne.is_some() { return false; }
            let mut b = [0; 16 << 10];
            match self.flux.echange(nr::FLUX_LIT, b.as_mut_ptr() as u64, b.len()) {
                Ok(0) => self.fin = true,
                Ok(n) => self.recu.extend_from_slice(&b[..n]),
                Err(e) => self.panne = Some(e),
            }
        }
        true
    }
    fn rx(&self) -> &[u8] { &self.recu }
    fn take(&mut self, n: usize) -> Vec<u8> { self.recu.drain(..n.min(self.recu.len())).collect() }
    fn send(&mut self, mut o: &[u8]) -> bool {
        while !o.is_empty() {
            match self.flux.echange(nr::FLUX_ECRIT, o.as_ptr() as u64, o.len()) {
                Ok(n) if n > 0 => o = &o[n..],
                Ok(_) => { self.panne = Some(Error::Ferme); return false; }
                Err(e) => { self.panne = Some(e); return false; }
            }
        }
        true
    }
    fn etat(&self) -> EtatFlux { EtatFlux { peer_fin: self.fin, closed: self.panne.is_some(), rst_seen: false, fin_seen: self.fin } }
    // La poignee se ferme avec la session.
    fn close(&mut self) { self.fin = true; }
}

/// Des octets que personne ne devine : un code, une cle.
pub fn hasard(o: &mut [u8]) { aleatoire(o) }

/// Les cles d'une connexion. Sans hasard, pas de cle.
fn aleatoire(o: &mut [u8]) {
    extern "C" { fn getrandom(ou: *mut u8, n: usize, options: u32) -> isize; }
    for morceau in o.chunks_mut(256) {
        // SAFETY : `morceau` est a nous, et fait la longueur annoncee.
        let n = unsafe { getrandom(morceau.as_mut_ptr(), morceau.len(), 0) };
        assert_eq!(n, morceau.len() as isize, "bo : pas de hasard");
    }
}
