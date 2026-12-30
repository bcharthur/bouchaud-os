//! Une connexion TCP cliente, sans descripteur ni ABI : ce que les poignees
//! natives (`kernel/native/flux.rs`) emploient, et la lecture que la couche POSIX
//! partage avec elles.

use alloc::vec::Vec;

use super::connexions::Ligne;
use super::ipv4::Ipv4Addr;
use super::transport::reception::FENETRE;
use super::transport::tcp::{Avancee, Poignee, TcpConn};
use crate::kernel::sync::SpinLock;
use crate::kernel::task;

/// Il n'y aura plus rien a lire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fin {
    /// L'autre a fini.
    Normale,
    /// BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : un pair qui n'a plus rien acquitte apres
    /// tous les renvois n'a pas FERME -- la connexion est perdue. Une fin de flux
    /// ferait croire a une reponse complete.
    Perdue,
}

/// Ce qui est deja arrive, sans attendre. `None` : rien encore. `apercu` : le
/// laisser en place.
pub fn prend(conn: &mut TcpConn, len: usize, apercu: bool) -> Result<Option<Vec<u8>>, Fin> {
    // Pomper aussi quand il reste a lire : attendre le tampon vide laissait
    // l'anneau deborder pendant la lecture.
    if conn.rx().len() < FENETRE / 4 && !conn.peer_fin && !conn.closed {
        conn.pump(50_000);
    }
    if !conn.rx().is_empty() {
        Ok(Some(if apercu { conn.rx()[..len.min(conn.rx().len())].to_vec() } else { conn.take(len) }))
    } else if conn.abandonnee {
        Err(Fin::Perdue)
    } else if conn.peer_fin || conn.closed {
        Err(Fin::Normale)
    } else {
        Ok(None)
    }
}

/// Fermee quand elle disparait (`TcpConn`), ou par [`FluxTcp::coupe`].
pub struct FluxTcp { conn: SpinLock<Option<TcpConn>>, suivi: Ligne }

impl FluxTcp {
    /// Une connexion qu'un autre a demandee, sur notre `port`.
    pub fn accueilli(ip: Ipv4Addr, port: u16, conn: TcpConn) -> FluxTcp {
        FluxTcp { conn: SpinLock::new(Some(conn)), suivi: Ligne::ouvre(ip, port, true) }
    }

    /// Attend l'issue. `None` : refusee, sans reponse, ou interrompue.
    pub fn ouvre(ip: Ipv4Addr, port: u16) -> Option<FluxTcp> {
        let mut poignee = Poignee::commence(ip, port);
        let _signalable = task::AttenteSignalable::entre();
        loop {
            match poignee.avance() {
                Avancee::Ouverte(conn) => {
                    return Some(FluxTcp { conn: SpinLock::new(Some(conn)), suivi: Ligne::ouvre(ip, port, true) });
                }
                Avancee::Refusee | Avancee::Expiree => return None,
                Avancee::EnCours if task::signal_interrompt_attente() => return None,
                Avancee::EnCours => task::attends_un_tick(),
            }
        }
    }

    /// Faux : deja coupee.
    pub fn coupe(&self) -> bool {
        let Some(mut conn) = self.conn.lock().take() else { return false };
        // Retiree, elle ne dit pas « j'ai fini » : elle s'arrete dans les deux sens.
        conn.rompt();
        true
    }

    /// `None` : rien encore. Vide : l'autre a fini.
    pub fn recoit(&self, max: usize) -> Result<Option<Vec<u8>>, Fin> {
        let pris = match self.conn.lock().as_mut() {
            None => return Err(Fin::Perdue),
            Some(conn) => prend(conn, max, false),
        };
        match pris {
            Ok(Some(octets)) => { self.suivi.recu(octets.len()); Ok(Some(octets)) }
            Err(Fin::Normale) => Ok(Some(Vec::new())),
            autre => autre,
        }
    }

    /// Octets mis en file ; `None` : pas de place encore.
    pub fn envoie(&self, octets: &[u8]) -> Result<Option<usize>, Fin> {
        let mut garde = self.conn.lock();
        let conn = garde.as_mut().ok_or(Fin::Perdue)?;
        let n = conn.ecrit(octets);
        if n > 0 {
            self.suivi.emis(n);
            Ok(Some(n))
        } else if conn.closed { Err(Fin::Perdue) } else { Ok(None) }
    }
}
