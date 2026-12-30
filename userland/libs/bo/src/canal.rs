//! Des messages ENTIERS entre deux extremites, avec des poignees dedans : preter
//! un dossier a un autre fil ou processus, c'est l'envoyer.

use crate::abi::{numbers as nr, types::Rights};
use crate::capacite::{appel, Capability, Error, Result};
use std::time::Duration;

/// Bornes du noyau (`ipc/message.rs`).
const OCTETS_MAX: usize = 256 * 1024;
const POIGNEES_MAX: usize = 16;

pub struct Channel { capacite: Capability, attente: Capability }

#[derive(Debug)]
pub struct Message { pub octets: Vec<u8>, pub capacites: Vec<Capability> }

impl Channel {
    pub fn paire() -> Result<(Channel, Channel)> {
        let mut ids = [0u64; 2];
        // SAFETY : `ids` fait les 16 octets que l'appel ecrit.
        unsafe { appel(nr::CHANNEL_CREATE, [ids.as_mut_ptr() as u64, 0, 0, 0, 0, 0]) }?;
        let [a, b] = ids.map(Capability::depuis);
        Ok((Channel::recu(a)?, Channel::recu(b)?))
    }

    /// Un canal recu dans un message.
    pub fn recu(capacite: Capability) -> Result<Channel> {
        // SAFETY : aucun pointeur, ici comme pour l'ajout.
        let attente = unsafe { appel(nr::WAITSET_CREATE, [0; 6]) }.map(Capability::depuis)?;
        unsafe { appel(nr::WAITSET_ADD, [attente.id(), capacite.id(), 0, 0, 0, 0]) }?;
        Ok(Channel { capacite, attente })
    }

    pub fn envoie(&self, octets: &[u8]) -> Result<()> { self.envoie_avec(octets, &[]) }

    /// Envoie aussi ces poignees, chacune REDUITE aux droits donnes. L'emetteur
    /// garde les siennes.
    pub fn envoie_avec(&self, octets: &[u8], pretees: &[(&Capability, Rights)]) -> Result<()> {
        let ids: Vec<u64> = pretees.iter().map(|(c, _)| c.id()).collect();
        let masques: Vec<u32> = pretees.iter().map(|(_, d)| d.0).collect();
        // SAFETY : les quatre tranches vivent pendant l'appel.
        unsafe { appel(nr::CHANNEL_SEND_ATTENUE, [self.capacite.id(), octets.as_ptr() as u64, octets.len() as u64,
            ids.as_ptr() as u64, ids.len() as u64, if ids.is_empty() { 0 } else { masques.as_ptr() as u64 }]) }.map(|_| ())
    }

    /// Le prochain message. [`Error::Ferme`] : l'autre extremite a disparu et
    /// tout ce qu'elle avait envoye est lu.
    pub fn recoit(&self, delai: Duration) -> Result<Message> {
        let mut evenement = [0u64; 2];
        let ns = delai.as_nanos().min(i64::MAX as u128) as u64;
        // SAFETY : une place d'evenement, 16 octets.
        unsafe { appel(nr::WAITSET_WAIT, [self.attente.id(), evenement.as_mut_ptr() as u64, 1, ns, 0, 0]) }?;
        let (mut octets, mut ids, mut meta) = (vec![0u8; OCTETS_MAX], [0u64; POIGNEES_MAX], [0u64; 2]);
        // SAFETY : les capacites annoncees sont celles des trois tampons.
        unsafe { appel(nr::CHANNEL_RECV, [self.capacite.id(), octets.as_mut_ptr() as u64, OCTETS_MAX as u64,
            ids.as_mut_ptr() as u64, POIGNEES_MAX as u64, meta.as_mut_ptr() as u64]) }?;
        octets.truncate(meta[0] as usize);
        let capacites = ids.get(..meta[1] as usize).ok_or(Error::Invalide)?.iter().map(|&i| Capability::depuis(i)).collect();
        Ok(Message { octets, capacites })
    }
}
