//! Memoire partagee System V : `shmget`, `shmat`, `shmdt`, `shmctl`.
//!
//! BOUCHAUD_SHM_SYSV_V1. L'extension MIT-SHM du serveur X n'accepte que
//! celle-ci : sans elle, Java, Qt et Wine recopient chaque image par une socket.
//!
//! Un segment est un nœud anonyme, comme un `memfd`, projete en `SharedFile` :
//! `fork`, `munmap` et la fin d'un processus tiennent deja ses comptes. La
//! table ne garde qu'une reference de plus, rendue par `IPC_RMID` des que la
//! derniere projection est partie.
//!
//! Visibilite : le profil de securite qui l'a cree, et le systeme (le serveur
//! X). Les processus du navigateur et les programmes non surs n'en ont pas.

use alloc::vec::Vec;

use super::errno;
use crate::kernel::abi::{user_read, user_write};
use crate::kernel::partage;
use crate::kernel::security::{capability::Capabilities, policy, profile::SecurityProfile};
use crate::kernel::sync::SpinLock;
use crate::kernel::task;

const IPC_PRIVATE: i32 = 0;
const IPC_CREAT: u32 = 0o1000;
const IPC_EXCL: u32 = 0o2000;
const IPC_RMID: u32 = 0;
const IPC_SET: u32 = 1;
const IPC_STAT: u32 = 2;
const SHM_RDONLY: u32 = 0o10000;
const SHM_RND: u32 = 0o20000;
const SHM_REMAP: u32 = 0o40000;
const SHM_DEST: u32 = 0o1000;

const SEGMENTS_MAX: usize = 256;
const SEGMENT_OCTETS_MAX: u64 = 128 << 20;
const TOTAL_OCTETS_MAX: u64 = 512 << 20;

struct Segment {
    id: i32,
    cle: i32,
    noeud: usize,
    octets: u64,
    mode: u32,
    profil: SecurityProfile,
    /// Cree par un processus qui detient `SECRETS` : ferme aux autres.
    secrets: bool,
    createur: u32,
    dernier: u32,
    retire: bool,
    _tenu: partage::Reference,
}

struct Table {
    suivant: i32,
    segments: Vec<Segment>,
}

static TABLE: SpinLock<Table> = SpinLock::new(Table { suivant: 1, segments: Vec::new() });

fn projections(noeud: usize) -> usize {
    partage::etat(noeud).map_or(0, |(_, mappages, _)| mappages)
}

/// Le profil de l'appelant, s'il a droit a cette memoire.
/// Rend aussi s'il detient `SECRETS`.
fn profil() -> Option<(SecurityProfile, bool)> {
    let courant = policy::current();
    let p = courant.profile;
    matches!(p, SecurityProfile::System | SecurityProfile::User | SecurityProfile::RuntimeJit | SecurityProfile::Installee)
        .then_some((p, courant.capabilities.contains(Capabilities::SECRETS)))
}

fn voit((profil, secrets): (SecurityProfile, bool), s: &Segment) -> bool {
    (profil == SecurityProfile::System || profil == s.profil) && (secrets || !s.secrets)
}

/// Rend les segments retires que plus personne ne projette. Appelee aussi a la
/// fin de chaque espace d'adressage.
pub fn purge() {
    let morts: Vec<Segment> = {
        let mut table = TABLE.lock();
        if !table.segments.iter().any(|s| s.retire) {
            return;
        }
        let mut morts = Vec::new();
        let mut i = 0;
        while i < table.segments.len() {
            let s = &table.segments[i];
            if s.retire && projections(s.noeud) == 0 {
                morts.push(table.segments.swap_remove(i));
            } else {
                i += 1;
            }
        }
        morts
    };
    drop(morts); // rendre les pages, hors du verrou
}

pub fn sys_shmget(cle: i32, octets: u64, drapeaux: u32) -> i64 {
    let Some(profil) = profil() else { return -errno::ENOSYS };
    let trouve = |table: &Table| -> Option<i64> {
        if cle == IPC_PRIVATE {
            return None;
        }
        let s = table.segments.iter().find(|s| s.cle == cle && !s.retire)?;
        Some(if !voit(profil, s) {
            -errno::EACCES
        } else if drapeaux & (IPC_CREAT | IPC_EXCL) == IPC_CREAT | IPC_EXCL {
            -errno::EEXIST
        } else if octets > s.octets {
            -errno::EINVAL
        } else {
            s.id as i64
        })
    };
    if let Some(issue) = trouve(&TABLE.lock()) {
        return issue;
    }
    if cle != IPC_PRIVATE && drapeaux & IPC_CREAT == 0 {
        return -errno::ENOENT;
    }
    if octets == 0 || octets > SEGMENT_OCTETS_MAX {
        return -errno::EINVAL;
    }
    // L'arborescence ne se prend pas sous le verrou de la table.
    let noeud = match crate::fs::ramfs::fs().cree_anonyme("sysv-shm") {
        Ok(noeud) => noeud,
        Err(_) => return -errno::ENOSPC,
    };
    let tenu = partage::reference(noeud);
    let pid = task::current_process().pid;
    let mut table = TABLE.lock();
    // Un autre fil a pu creer la meme cle entre-temps.
    if let Some(issue) = trouve(&table) {
        drop(table);
        drop(tenu);
        return issue;
    }
    let pris: u64 = table.segments.iter().map(|s| s.octets).sum();
    if table.segments.len() >= SEGMENTS_MAX || pris + octets > TOTAL_OCTETS_MAX {
        drop(table);
        drop(tenu);
        return -errno::ENOSPC;
    }
    let mut id = table.suivant;
    while table.segments.iter().any(|s| s.id == id) {
        id = id.checked_add(1).unwrap_or(1);
    }
    table.suivant = id.checked_add(1).unwrap_or(1);
    table.segments.push(Segment {
        id, cle, noeud, octets, mode: drapeaux & 0o777, profil: profil.0, secrets: profil.1,
        createur: pid, dernier: 0, retire: false, _tenu: tenu,
    });
    id as i64
}

pub fn sys_shmat(id: i32, adresse: u64, drapeaux: u32) -> i64 {
    let Some(profil) = profil() else { return -errno::ENOSYS };
    let adresse = if drapeaux & SHM_RND != 0 { adresse & !0xfff } else { adresse };
    if adresse & 0xfff != 0 || drapeaux & SHM_REMAP != 0 && adresse == 0 {
        return -errno::EINVAL;
    }
    // La seconde reference tient le nœud entre la table et la projection.
    let (noeud, octets, _tenu) = {
        let mut table = TABLE.lock();
        let Some(s) = table.segments.iter_mut().find(|s| s.id == id) else { return -errno::EINVAL };
        if !voit(profil, s) {
            return -errno::EACCES;
        }
        s.dernier = task::current_process().pid;
        (s.noeud, s.octets, partage::reference(s.noeud))
    };
    super::mem::projette_noeud(noeud, adresse, octets, drapeaux & SHM_RDONLY == 0, drapeaux & SHM_REMAP != 0)
}

pub fn sys_shmdt(adresse: u64) -> i64 {
    let process = task::current_process();
    let plage = {
        let mm = process.mm.lock();
        let trouve = mm.partages.iter().find(|p| p.base == adresse).map(|p| (p.node, p.length));
        trouve
    };
    let Some((noeud, longueur)) = plage else { return -errno::EINVAL };
    {
        let mut table = TABLE.lock();
        let Some(s) = table.segments.iter_mut().find(|s| s.noeud == noeud) else { return -errno::EINVAL };
        s.dernier = process.pid;
    }
    let issue = super::mem::sys_munmap(adresse, longueur);
    purge();
    issue
}

pub fn sys_shmctl(id: i32, ordre: u32, tampon: u64) -> i64 {
    let Some(profil) = profil() else { return -errno::ENOSYS };
    let vue = {
        let mut table = TABLE.lock();
        let Some(s) = table.segments.iter_mut().find(|s| s.id == id) else { return -errno::EINVAL };
        if !voit(profil, s) {
            return -errno::EACCES;
        }
        match ordre {
            IPC_RMID => {
                s.retire = true;
                None
            }
            IPC_SET => {
                // `shm_perm.mode`, seul champ qui ait un sens ici.
                let Some(mode) = user_read(tampon.wrapping_add(20), 4) else { return -errno::EFAULT };
                s.mode = u32::from_le_bytes([mode[0], mode[1], mode[2], mode[3]]) & 0o777;
                return 0;
            }
            IPC_STAT => Some(descripteur(s)),
            _ => return -errno::EINVAL,
        }
    };
    match vue {
        Some(octets) => if user_write(tampon, &octets) { 0 } else { -errno::EFAULT },
        None => {
            purge();
            0
        }
    }
}

/// `struct shmid64_ds` de x86_64. Les dates restent a zero.
fn descripteur(s: &Segment) -> [u8; 112] {
    let mut d = [0u8; 112];
    let mut quatre = |ou: usize, v: u32| d[ou..ou + 4].copy_from_slice(&v.to_le_bytes());
    quatre(0, s.cle as u32);
    quatre(20, s.mode | if s.retire { SHM_DEST } else { 0 });
    quatre(80, s.createur);
    quatre(84, s.dernier);
    d[48..56].copy_from_slice(&s.octets.to_le_bytes());
    d[88..96].copy_from_slice(&(projections(s.noeud) as u64).to_le_bytes());
    d
}
