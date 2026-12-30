//! BOUCHAUD_SERVICE_V1 : attendre des connexions TCP sur un port.
//!
//! Seul le reseau local est entendu : une demande venue d'ailleurs, ou vers une
//! adresse de diffusion, reste sans reponse, comme si rien n'ecoutait. Tout est
//! borne : une rafale de demandes ne prend ni memoire ni place aux autres ports.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use super::ipv4::Ipv4Addr;
use super::transport::tcp::{Demie, Issue, TcpConn};
use crate::kernel::sync::SpinLock;

const DEMANDES_MAX: usize = 32;
const DEMIES_MAX: usize = 16;

struct Port { numero: u16, demandes: SpinLock<VecDeque<(Ipv4Addr, Vec<u8>)>> }
static PORTS: SpinLock<Vec<Arc<Port>>> = SpinLock::new(Vec::new());

pub struct Ecoute { port: Arc<Port>, demies: SpinLock<Vec<Demie>> }

/// `src` est-elle sur le meme reseau que nous ? Sans masque connu : non.
fn voisine(src: Ipv4Addr) -> bool {
    let (nous, masque) = (super::our_ip(), super::masque());
    masque != [0; 4] && nous != [0; 4] && src != nous && (0..4).all(|i| src[i] & masque[i] == nous[i] & masque[i])
}

/// Un segment TCP adresse a `dst`. Vrai : c'etait une demande de connexion pour
/// un port ecoute. Appele sous le verrou de reception.
pub fn demande(src: Ipv4Addr, dst: Ipv4Addr, segment: &[u8]) -> bool {
    let Some(vers) = super::tcp::port_demande(segment) else { return false };
    let Some(port) = PORTS.lock().iter().find(|p| p.numero == vers).cloned() else { return false };
    if dst == super::our_ip() && voisine(src) {
        let mut d = port.demandes.lock();
        if d.len() < DEMANDES_MAX { d.push_back((src, segment.to_vec())); }
    }
    true
}

impl Ecoute {
    /// `None` : quelqu'un ecoute deja ce port.
    pub fn ouvre(numero: u16) -> Option<Ecoute> {
        let mut ports = PORTS.lock();
        if ports.iter().any(|p| p.numero == numero) { return None; }
        let port = Arc::new(Port { numero, demandes: SpinLock::new(VecDeque::new()) });
        ports.push(port.clone());
        Some(Ecoute { port, demies: SpinLock::new(Vec::new()) })
    }

    pub fn port(&self) -> u16 { self.port.numero }

    /// Une connexion etablie, s'il y en a une. N'attend jamais.
    pub fn accueille(&self) -> Option<(Ipv4Addr, TcpConn)> {
        super::draine_anneau();
        let mut demies = self.demies.lock();
        loop {
            let Some((src, segment)) = self.port.demandes.lock().pop_front() else { break };
            // La meme demande, repetee : notre reponse s'est perdue.
            if let Some(d) = demies.iter_mut().find(|d| d.est(src, &segment)) { d.repond(); continue; }
            if demies.len() >= DEMIES_MAX { demies.remove(0); }
            demies.extend(Demie::neuve(src, &segment));
        }
        let mut i = 0;
        while i < demies.len() {
            match demies[i].avance() {
                Issue::EnCours => i += 1,
                Issue::Perdue => { demies.remove(i); }
                Issue::Ouverte(conn) => return Some((demies.remove(i).qui(), conn)),
            }
        }
        None
    }
}

impl Drop for Ecoute {
    fn drop(&mut self) { PORTS.lock().retain(|p| !Arc::ptr_eq(p, &self.port)); }
}
