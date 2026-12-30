//! BOUCHAUD_RETRAIT_V1 : retirer un acces coupe aussi ce qui est DEJA ouvert.
//!
//! La porte (`syscall.rs`) et le controle (`filesystem.rs`) ne voient que les
//! nouvelles ouvertures. Un document deja ouvert ou projete, une connexion
//! etablie, une prise UDP ou un nœud graphique resteraient donc utilisables
//! apres le « non » de la personne. Ici, pour chaque processus de
//! l'application :
//!   * le descripteur vise devient un fichier vide : lire rend 0, ecrire
//!     `EBADF`, et le numero reste pris (aucun autre fichier ne s'y glisse) ;
//!   * une connexion est fermee pour tous ceux qui la partagent ;
//!   * les flux d'une application native de meme ; ses fichiers et dossiers
//!     relisent l'accord a chaque usage (`native/stockage.rs`) ;
//!   * une projection de document disparait : y toucher vaut `SIGSEGV`.
//!
//! Limites : ce que l'application a deja lu reste dans sa memoire, et un
//! descripteur en transit dans un message `SCM_RIGHTS` n'est pas suivi.

use alloc::sync::Arc;
use alloc::vec::Vec;

use super::filesystem::canonical_from_node;
use super::permissions::{pour_chemin, Permission, PERMISSIONS};
use crate::kernel::fd::{ferme_hors_verrou, FdKind, FileDesc};
use crate::kernel::sync::SpinLock;
use crate::kernel::task;
use crate::kernel::vma::Backing;

/// Une ouverture controlee juste avant le retrait peut s'installer juste
/// apres : on repasse, jusqu'a un tour qui ne trouve plus rien.
const TOURS_MIN: u32 = 2;
const TOURS_MAX: u32 = 20;
const PAUSE_NS: u64 = 200_000_000;

static A_COUPER: SpinLock<Vec<(u16, Permission)>> = SpinLock::new(Vec::new());

/// Hors du fil du bureau : fermer une connexion ou un client graphique attend.
pub fn coupe(application: u16, permission: Permission) {
    if application == 0 { return; }
    A_COUPER.lock().push((application, permission));
    if !task::spawn_noyau(fil, "retrait-acces") {
        // Sans fil, couper ici : lent vaut mieux que laisse ouvert.
        travaille();
    }
}

pub fn coupe_tout(application: u16) {
    for p in PERMISSIONS { coupe(application, p); }
}

fn fil() -> ! {
    travaille();
    task::exit_current(0)
}

fn travaille() {
    loop {
        let Some((application, permission)) = A_COUPER.lock().pop() else { return };
        let (mut descripteurs, mut projections) = (0, 0);
        for tour in 1..=TOURS_MAX {
            // Rendue entre-temps par la personne : ne plus rien couper.
            if super::autorisations::accordee(application, permission) { break; }
            let (d, p) = passe(application, permission);
            descripteurs += d;
            projections += p;
            if tour >= TOURS_MIN && d + p == 0 { break; }
            task::sleep_ns_signalable(PAUSE_NS);
        }
        crate::serial_println!("BOUCHAUD_RETRAIT application={} permission={} descripteurs={} projections={}",
            application, permission.cle(), descripteurs, projections);
    }
}

fn passe(application: u16, permission: Permission) -> (usize, usize) {
    let (mut descripteurs, mut projections) = (crate::kernel::native::flux::coupe(application, permission), 0);
    for pid in super::policy::processus_de(application) {
        let Some(process) = task::process_by_pid(pid) else { continue };
        descripteurs += coupe_descripteurs(&process, permission);
        if matches!(permission, Permission::Fichiers | Permission::Cles) {
            projections += coupe_projections(&process, permission);
        }
    }
    (descripteurs, projections)
}

fn vise_noeud(node: usize, permission: Permission) -> bool {
    pour_chemin(&canonical_from_node(node, "")) == Some(permission)
}

/// `kind` relève-t-il de cette permission ? Prend l'arborescence : jamais sous
/// le verrou de la table des descripteurs.
fn vise(kind: &FdKind, permission: Permission) -> bool {
    match kind {
        FdKind::File(node) | FdKind::Dir(node) => vise_noeud(*node, permission),
        FdKind::GpuRender(_) | FdKind::GpuAmd(_) => permission == Permission::Graphique,
        FdKind::Socket(etat) => permission == Permission::Reseau && etat.lock().est_internet(),
        _ => false,
    }
}

fn meme(a: &FdKind, b: &FdKind) -> bool {
    match (a, b) {
        (FdKind::File(a), FdKind::File(b)) | (FdKind::Dir(a), FdKind::Dir(b)) => a == b,
        (FdKind::Socket(a), FdKind::Socket(b)) => Arc::ptr_eq(a, b),
        (FdKind::GpuRender(a), FdKind::GpuRender(b)) => Arc::ptr_eq(a, b),
        (FdKind::GpuAmd(a), FdKind::GpuAmd(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

fn coupe_descripteurs(process: &Arc<task::Process>, permission: Permission) -> usize {
    let ouverts: Vec<(i32, FdKind)> = {
        let files = process.files.lock();
        files.numeros(0, u32::MAX).into_iter()
            .filter_map(|fd| Some((fd, files.get(fd)?.kind.clone())))
            .collect()
    };
    let mut retires = Vec::new();
    for (fd, kind) in ouverts {
        if !vise(&kind, permission) { continue; }
        if let FdKind::Socket(etat) = &kind { etat.lock().coupe(); }
        let vide = FileDesc::new(FdKind::Instantane(Arc::new(Vec::new())));
        let mut files = process.files.lock();
        // Le numero a pu etre ferme puis repris pendant le controle.
        if let Some(d) = files.get_mut(fd).filter(|d| meme(&d.kind, &kind)) {
            retires.push(core::mem::replace(d, vide));
        }
    }
    let n = retires.len();
    ferme_hors_verrou(retires);
    // Un fil deja endormi en lecture sur la connexion doit voir sa fin.
    if n > 0 { crate::kernel::fd::notify_readiness(); }
    n
}

fn coupe_projections(process: &Arc<task::Process>, permission: Permission) -> usize {
    let plages: Vec<(u64, u64, u64, usize)> = process.mm.lock().promesses.iter()
        .filter_map(|v| match v.backing {
            Backing::File { node, .. } | Backing::SharedFile { node, .. } => Some((v.id, v.debut, v.fin, node)),
            _ => None,
        })
        .collect();
    let mut n = 0;
    for (id, debut, fin, node) in plages {
        if !vise_noeud(node, permission) { continue; }
        // L'espace a pu changer (`munmap`, `exec`) pendant le controle.
        let encore = process.mm.lock().promesses.iter().any(|v| v.id == id && v.debut == debut && v.fin == fin);
        if !encore { continue; }
        crate::kernel::projection::demappe(process, debut, fin - debut);
        n += 1;
    }
    n
}
