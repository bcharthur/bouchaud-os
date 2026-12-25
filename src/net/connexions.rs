//! BOUCHAUD_CONNEXIONS_V1 : `/proc/bouchaud/connexions`, qui parle a qui.
//!
//! Une ligne par (programme, adresse, port), depuis le demarrage. Le noyau
//! compte ; `/bin/connexions-gui` (anneau 3) presente. Rien ne quitte la
//! machine, rien n'est ecrit sur le disque. Reserve a `DEBUG`, comme le journal.
//!
//!   connexions 1 <ms depuis le demarrage>
//!   <programme> <pid> <tcp|udp> <adresse> <port> <nom> <ouvertes> <total> \
//!       <recus> <emis> <debut_ms> <dernier_ms>       (champs : tabulations)
//!
//! Le nom vient des reponses DNS que la machine a recues : c'est ce que le
//! programme a demande, et une indication, pas une preuve d'identite.
use alloc::{collections::VecDeque, format, string::String, sync::Arc, vec::Vec};
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use crate::kernel::sync::SpinLock;
use crate::net::{dns, ipv4::Ipv4Addr};

const SUIVIS_MAX: usize = 256;
const NOMS_MAX: usize = 512;

struct Suivi {
    programme: String,
    pid: u32,
    tcp: bool,
    ip: Ipv4Addr,
    port: u16,
    debut_ms: u64,
    dernier_ms: AtomicU64,
    recus: AtomicU64,
    emis: AtomicU64,
    ouvertes: AtomicU32,
    total: AtomicU32,
}

static SUIVIS: SpinLock<VecDeque<Arc<Suivi>>> = SpinLock::new(VecDeque::new());
static NOMS: SpinLock<VecDeque<(Ipv4Addr, String)>> = SpinLock::new(VecDeque::new());

/// Ce qu'une prise garde de sa ligne : ses octets se comptent sans verrou
/// global, et la fermer la retire des connexions ouvertes.
pub struct Ligne(Arc<Suivi>);

impl Ligne {
    /// Le programme COURANT ouvre une voie vers `ip:port`.
    pub fn ouvre(ip: Ipv4Addr, port: u16, tcp: bool) -> Ligne {
        let (programme, pid) = {
            let processus = crate::kernel::task::current_process();
            let nom = processus.metadata.lock().name.clone();
            // Une tabulation ou un saut de ligne dans un nom fausserait le releve.
            (nom.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>(), processus.pid)
        };
        let maintenant = crate::kernel::timer::monotonic_ms();
        let mut suivis = SUIVIS.lock();
        let suivi = match suivis.iter().find(|s| s.ip == ip && s.port == port && s.tcp == tcp && s.programme == programme) {
            Some(s) => Arc::clone(s),
            None => {
                if suivis.len() >= SUIVIS_MAX {
                    // La plus ancienne ligne sans connexion ouverte cede sa place.
                    let i = suivis.iter().position(|s| s.ouvertes.load(Relaxed) == 0).unwrap_or(0);
                    suivis.remove(i);
                }
                let s = Arc::new(Suivi {
                    programme, pid, tcp, ip, port, debut_ms: maintenant,
                    dernier_ms: AtomicU64::new(maintenant),
                    recus: AtomicU64::new(0), emis: AtomicU64::new(0),
                    ouvertes: AtomicU32::new(0), total: AtomicU32::new(0),
                });
                suivis.push_back(Arc::clone(&s));
                s
            }
        };
        suivi.ouvertes.fetch_add(1, Relaxed);
        suivi.total.fetch_add(1, Relaxed);
        suivi.dernier_ms.store(maintenant, Relaxed);
        Ligne(suivi)
    }

    pub fn vers(&self, ip: Ipv4Addr, port: u16) -> bool {
        self.0.ip == ip && self.0.port == port
    }

    pub fn recu(&self, octets: usize) {
        self.0.recus.fetch_add(octets as u64, Relaxed);
        self.0.dernier_ms.store(crate::kernel::timer::monotonic_ms(), Relaxed);
    }

    pub fn emis(&self, octets: usize) {
        self.0.emis.fetch_add(octets as u64, Relaxed);
        self.0.dernier_ms.store(crate::kernel::timer::monotonic_ms(), Relaxed);
    }
}

impl Drop for Ligne {
    fn drop(&mut self) {
        self.0.ouvertes.fetch_sub(1, Relaxed);
    }
}

/// Une reponse DNS vient d'arriver : retenir le nom de chaque adresse.
pub fn apprend(reponse: &[u8]) {
    let Some((nom, adresses)) = dns::nom_et_adresses(reponse) else { return };
    let mut noms = NOMS.lock();
    for ip in adresses {
        noms.retain(|(connue, _)| *connue != ip);
        if noms.len() >= NOMS_MAX {
            noms.pop_front();
        }
        noms.push_back((ip, nom.clone()));
    }
}

/// Le texte de `/proc/bouchaud/connexions`.
pub fn texte() -> Vec<u8> {
    let suivis: Vec<Arc<Suivi>> = SUIVIS.lock().iter().map(Arc::clone).collect();
    let noms: Vec<(Ipv4Addr, String)> = NOMS.lock().iter().cloned().collect();
    let mut o = format!("connexions 1 {}\n", crate::kernel::timer::monotonic_ms());
    for s in suivis {
        let nom = noms.iter().find(|(ip, _)| *ip == s.ip).map_or("", |(_, n)| n.as_str());
        let _ = writeln!(o, "{}\t{}\t{}\t{}.{}.{}.{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            s.programme, s.pid, if s.tcp { "tcp" } else { "udp" },
            s.ip[0], s.ip[1], s.ip[2], s.ip[3], s.port, nom,
            s.ouvertes.load(Relaxed), s.total.load(Relaxed),
            s.recus.load(Relaxed), s.emis.load(Relaxed), s.debut_ms, s.dernier_ms.load(Relaxed));
    }
    o.into_bytes()
}
