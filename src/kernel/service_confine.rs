// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_SERVICE_CONFINE_V1 -- un programme qui sert le noyau (`bluetoothd`,
//! `wifid`) : deux tubes, et rien d'autre. Ce qu'il demande est juge par celui qui
//! l'a lance.

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

use super::fd::{self, FdKind, FileDesc, PipeState};
use super::security::{natif::Manifeste, policy};
use super::sync::SpinLock;
use super::{exec, task};

#[path = "../../userland/services/commun/messages.rs"]
mod messages;
use messages::{message, Lecteur};
pub use messages::CHARGE_MAX;

const LUS_PAR_TOUR: usize = 32 * 1024;

type Tube = Arc<SpinLock<PipeState>>;

pub struct Service {
    pub pid: u32,
    vers: Tube,
    de: Tube,
    /// Nos bouts des deux tubes : les lacher, c'est lui dire de finir.
    _bouts: [FileDesc; 2],
    lecteur: Lecteur,
}

fn bout(t: &Tube, lit: bool) -> FileDesc {
    let mut d = FileDesc::new(FdKind::Pipe(t.clone(), lit));
    if !lit { d.flags = 1; } // O_WRONLY
    d
}

impl Service {
    /// Lance `programme` ; `nom` est celui que la personne lit.
    pub fn lance(programme: &str, nom: &str) -> Result<Self, String> {
        let (vers, de) = (fd::new_pipe(), fd::new_pipe());
        let bouts = [bout(&vers, false), bout(&de, true)];
        let mut prepare = |p: &task::Process| {
            let anciens = {
                let mut t = p.files.lock();
                [t.set(0, bout(&vers, true)), t.set(1, bout(&de, false)), t.set(2, FileDesc::new(FdKind::Null))]
            };
            fd::ferme_hors_verrou(anciens.into_iter().flatten());
            policy::confine_natif(p, Manifeste {
                nom: nom.to_string(), version: "1".to_string(), api: (1, 0), reseau: Vec::new(), documents: false,
                cles: false, ecoute: None, recoit: Vec::new(), maj: None,
            });
            Vec::new()
        };
        let pid = exec::lance_detache(programme, &[programme.to_string()], &[], 0, &mut prepare)?;
        crate::serial_println!("BOUCHAUD_SERVICE programme={} pid={} confine=1", programme, pid);
        Ok(Service { pid, vers, de, _bouts: bouts, lecteur: Lecteur::neuf() })
    }

    pub fn vivant(&self) -> bool { task::code_de_sortie(self.pid).is_none() }

    /// `false` : pas la place maintenant.
    pub fn dit(&self, genre: u8, morceaux: &[&[u8]]) -> bool {
        let m = message(genre, morceaux);
        {
            let mut t = self.vers.lock();
            if t.place() < m.len() { return false; }
            t.buffer.extend_from_slice(&m);
        }
        fd::notifie_cle(fd::cle_de(&self.vers));
        true
    }

    /// Releve ce qu'il a dit. Un flot sans fin ne retient pas le noyau : le reste
    /// attend le tour suivant.
    pub fn ecoute(&mut self) {
        let octets: Vec<u8> = {
            let mut t = self.de.lock();
            let n = t.buffer.len().min(LUS_PAR_TOUR);
            t.buffer.drain(..n).collect()
        };
        if octets.is_empty() { return; }
        fd::notifie_cle(fd::cle_de(&self.de));
        self.lecteur.recoit(&octets);
    }

    /// Un message releve. `Err` : illisible, il n'y a plus rien a en attendre.
    pub fn prend(&mut self) -> Result<Option<(u8, Vec<u8>)>, ()> { self.lecteur.prend() }
}

impl Drop for Service {
    fn drop(&mut self) { if self.vivant() { task::tue_processus(self.pid, 137); } }
}

/// Le texte d'un programme, sans rien qui puisse passer pour une autre source.
pub fn texte(octets: &[u8]) -> String {
    String::from_utf8_lossy(octets).chars().map(|c| if c.is_control() && c != '\n' { '?' } else { c }).collect()
}
