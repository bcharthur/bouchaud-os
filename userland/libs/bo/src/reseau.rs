//! Le reseau : une destination annoncee dans le manifeste, et rien d'autre.

use crate::abi::numbers as nr;
use crate::capacite::{appel, Capability, Result};
use std::io::{self, Read, Write};
use std::time::Duration;

/// Le droit de joindre `hote:port`.
pub struct Network(Capability);

impl Network {
    /// La personne est interrogee la premiere fois.
    pub fn vers(destination: &str) -> Result<Network> { Capability::obtient(4, destination).map(Network) }

    pub fn connecte(&self) -> Result<Stream> {
        // SAFETY : aucun pointeur.
        unsafe { appel(nr::RESEAU_CONNECTE, [self.0.id(), 0, 0, 0, 0, 0]) }
            .map(|id| Stream { capacite: Capability::depuis(id), delai: Duration::from_secs(30) })
    }
    pub fn capacite(&self) -> &Capability { &self.0 }
}

/// Une connexion ouverte. [`Read`] rend 0 quand l'autre a FINI ; une connexion
/// perdue est une erreur, jamais une fin.
pub struct Stream { capacite: Capability, delai: Duration }

impl Stream {
    /// Le temps laisse a chaque lecture et ecriture (30 s au depart).
    pub fn delai(&mut self, delai: Duration) { self.delai = delai; }
    fn echange(&self, numero: u64, ou: u64, n: usize) -> io::Result<usize> {
        if n == 0 { return Ok(0); }
        let ns = self.delai.as_nanos().clamp(1, u64::MAX as u128) as u64;
        // SAFETY : les appelants passent une tranche de `n` octets.
        unsafe { appel(numero, [self.capacite.id(), ou, n as u64, ns, 0, 0]) }.map(|n| n as usize).map_err(io::Error::from)
    }
}

impl Read for Stream {
    fn read(&mut self, o: &mut [u8]) -> io::Result<usize> { self.echange(nr::FLUX_LIT, o.as_mut_ptr() as u64, o.len()) }
}
impl Write for Stream {
    fn write(&mut self, o: &[u8]) -> io::Result<usize> { self.echange(nr::FLUX_ECRIT, o.as_ptr() as u64, o.len()) }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

