use alloc::string::String;
use alloc::vec::Vec;

use crate::fs::ramfs::{self, NodeKind};
use crate::kernel::fd::FdKind;
use crate::kernel::task;

use super::access::{self, AccessMask};
use super::chemins;
use crate::fs::liens;
use super::capability::Capabilities;
use super::path;
use super::policy::Snapshot;
use super::profile::SecurityProfile;

pub const AT_FDCWD: i32 = -100;

const O_ACCMODE: u32 = 0x3;
const O_WRONLY: u32 = 0x1;
const O_RDWR: u32 = 0x2;
const O_CREAT: u32 = 0x40;
const O_TRUNC: u32 = 0x200;
const O_EXCL: u32 = 0x80;
pub const O_NOFOLLOW: u32 = 0x20000;

const PROT_WRITE: u32 = 2;
const MAP_SHARED: u32 = 0x01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsDeny {
    SandboxPath,
    PrivilegedDevice,
    ReadMode,
    WriteMode,
    ParentMutation,
    Ownership,
    StickyDirectory,
    MappingAccess,
    /// BOUCHAUD_JOURNAL_RING3_V1 : la trace du noyau exige `DEBUG`.
    KernelTrace,
    /// BOUCHAUD_SECRETS_V1 : identifiants, ou fichiers du systeme.
    Secret,
    /// BOUCHAUD_PERMISSIONS_V1 : la personne ne l'a pas permis a cette application.
    Permission,
    /// BOUCHAUD_API_NATIVE_V1 : une application native n'ouvre pas de chemin.
    Natif,
    /// BOUCHAUD_AVANT_V1 : un etat d'avant se lit, il ne se modifie pas.
    Fige,
    /// BOUCHAUD_TRAVERSEE_V1 : un dossier du chemin est ferme a ce compte.
    Traversal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutation {
    Create,
    Remove,
    RenameSource,
    RenameTarget,
    LinkTarget,
    SymlinkTarget,
    Chmod,
    Chown,
}

pub const fn detail(reason: FsDeny) -> u64 {
    match reason {
        FsDeny::SandboxPath => 1,
        FsDeny::PrivilegedDevice => 2,
        FsDeny::ReadMode => 3,
        FsDeny::WriteMode => 4,
        FsDeny::ParentMutation => 5,
        FsDeny::Ownership => 6,
        FsDeny::StickyDirectory => 7,
        FsDeny::MappingAccess => 8,
        FsDeny::KernelTrace => 9,
        FsDeny::Secret => 10,
        FsDeny::Permission => 11,
        FsDeny::Natif => 12,
        FsDeny::Fige => 13,
        FsDeny::Traversal => 14,
    }
}

pub const fn reason(reason: FsDeny) -> &'static str {
    match reason {
        FsDeny::SandboxPath => "outside-sandbox",
        FsDeny::PrivilegedDevice => "privileged-device",
        FsDeny::ReadMode => "read-mode-denied",
        FsDeny::WriteMode => "write-mode-denied",
        FsDeny::ParentMutation => "parent-mutation-denied",
        FsDeny::Ownership => "ownership-denied",
        FsDeny::StickyDirectory => "sticky-directory-denied",
        FsDeny::MappingAccess => "mapping-access-denied",
        FsDeny::KernelTrace => "kernel-trace-denied",
        FsDeny::Secret => "secrets-denied",
        FsDeny::Permission => "permission-not-granted",
        FsDeny::Natif => "native-application",
        FsDeny::Fige => "past-state-read-only",
        FsDeny::Traversal => "closed-directory",
    }
}

fn privileged_device(path: &str) -> bool {
    path == "/dev/fb0"
        || path.starts_with("/dev/input/")
        || path == "/dev/mem"
        || path == "/dev/port"
        || path.starts_with("/dev/ata")
        || path.starts_with("/dev/pci")
}

/// BOUCHAUD_JOURNAL_RING3_V1 -- la trace du noyau (`/proc/bouchaud/journal`)
/// : adresses noyau, chemins internes, etat des pilotes. Elle etait lue DANS
/// le noyau par l'application Journal ; servie a l'anneau 3, elle se reserve
/// a qui porte `DEBUG` (le profil Systeme), comme `ptrace`.
fn kernel_trace(path: &str) -> bool {
    matches!(path, "/proc/bouchaud/journal" | "/proc/bouchaud/systeme" | "/proc/bouchaud/rapide" | "/proc/bouchaud/osi"
        | "/proc/bouchaud/permissions" | "/proc/bouchaud/diagnostic"
        | "/proc/bouchaud/connexions" | "/proc/bouchaud/services" | "/proc/bouchaud/pourquoi")
}

fn wants_write(flags: u32) -> bool {
    matches!(flags & O_ACCMODE, O_WRONLY | O_RDWR)
        || flags & (O_CREAT | O_TRUNC) != 0
}

fn wants_read(flags: u32) -> bool {
    flags & O_ACCMODE != O_WRONLY
}

fn base_node_for_dirfd(dirfd: i32) -> Option<usize> {
    let process = task::current_process();
    if dirfd == AT_FDCWD {
        return Some(process.metadata.lock().cwd);
    }
    let files = process.files.lock();
    match files.get(dirfd) {
        Some(desc) => match &desc.kind {
            // A regular file is NOT a directory base.  Accepting File here
            // made the security interpretation differ from POSIX *at(2).
            FdKind::Dir(node) => Some(*node),
            _ => None,
        },
        None => None,
    }
}

/// Canonicalise a path relative to an already-resolved directory node.
/// Unlike `canonical_at`, this does not require a current ring3 task and is
/// therefore safe for kernel-side launch/autorun paths.
pub fn canonical_from_node(base_node: usize, raw_path: &str) -> String {
    if raw_path.starts_with('/') {
        return path::normalize_absolute(raw_path);
    }

    let base = {
        let fs = ramfs::fs();
        ramfs::path_string(&fs, base_node)
    };
    path::canonical_from_base(base.as_str(), raw_path)
}

/// Le chemin absolu `chemin`, canonique et sans plus aucun lien symbolique a
/// traverser. Le dernier composant n'est suivi que si `fin`.
pub fn sans_liens(chemin: &str, fin: bool) -> Result<String, liens::Boucle> {
    // Un lien peut mener a un etat d'avant dont les noeuds n'existent pas encore,
    // qui en contient d'autres.
    crate::fs::avant::ouvre(chemin);
    for _ in 0..4 {
        let suivi = liens::suit(&*ramfs::fs(), chemin, fin)?;
        let vrai = suivi.unwrap_or_else(|| path::normalize_absolute(chemin));
        if !crate::fs::avant::ouvre(&vrai) { return Ok(vrai); }
    }
    Err(liens::Boucle)
}

/// Resolve the identity that a path-based security rule must inspect: the
/// target, once every symbolic link is followed (the last one only if `fin`).
/// Invalid/non-directory dirfds return `None`; the real syscall then supplies
/// EBADF/ENOTDIR/ELOOP.  Security never guesses another base directory.
pub fn canonical_at(dirfd: i32, raw_path: &str, fin: bool) -> Option<String> {
    if raw_path.starts_with('/') {
        return sans_liens(raw_path, fin).ok();
    }

    let node = base_node_for_dirfd(dirfd)?;
    let mut chemin = ramfs::path_string(&ramfs::fs(), node);
    chemin.push('/');
    chemin.push_str(raw_path);
    sans_liens(chemin.as_str(), fin).ok()
}

/// `open` suit-il un lien en fin de chemin ?
pub fn open_suit(flags: u32) -> bool {
    flags & O_NOFOLLOW == 0 && flags & (O_CREAT | O_EXCL) != O_CREAT | O_EXCL
}

/// Une mutation porte sur le NOM (creer, retirer, renommer) ou sur l'objet.
pub fn mutation_suit(kind: Mutation) -> bool {
    matches!(kind, Mutation::Chmod | Mutation::Chown)
}

#[cfg(feature = "banc-gpu-venus")]
fn chemin_rendu_venus(chemin: &str) -> bool {
    if matches!(chemin, "/dev/dri" | "/dev/dri/renderD128"
        | "/sys/dev/char/226:128/device" | "/sys/bus/pci")
    {
        return true;
    }
    chemin.strip_prefix("/sys/dev/char/226:128/device/").is_some_and(|attribut| {
        matches!(attribut, "drm" | "subsystem" | "uevent" | "vendor" | "device"
            | "subsystem_vendor" | "subsystem_device" | "revision")
    })
}

fn sandbox_path_allowed(security: Snapshot, canonical: &str, write: bool) -> bool {
    // Le predicat vient du profil lui-meme : reconstruire la liste ici ferait
    // qu'un profil ajoute plus tard serait oublie dans l'un des controles.
    if super::profile::sandboxe(security.profile) {
        #[cfg(feature = "banc-gpu-venus")]
        if !write && chemin_rendu_venus(canonical) && super::policy::compositor_venus(security.pid)
            && crate::drivers::virtio_gpu::host_visible_venus()
        {
            return true;
        }
        // Les predicats dependent du PROFIL, et pas seulement du chemin : le
        // profil persistant du navigateur appartient a RequestServer et a lui
        // seul. Voir `chemins.rs`.
        if write {
            chemins::ecriture_permise(security.profile, canonical)
        } else {
            chemins::lecture_permise(security.profile, canonical)
        }
    } else {
        true
    }
}

/// Une application installee ne touche ni aux identifiants, ni au systeme. Les
/// roles sandboxes ont leur propre liste, plus stricte.
fn secrets_proteges(security: Snapshot, canonical: &str, write: bool) -> Result<(), FsDeny> {
    if security.capabilities.contains(Capabilities::SECRETS) || super::profile::sandboxe(security.profile)
        || !(chemins::secret(canonical) || write && chemins::reserve_au_systeme(canonical))
    {
        return Ok(());
    }
    Err(FsDeny::Secret)
}

fn permission_accordee(security: Snapshot, canonical: &str) -> Result<(), FsDeny> {
    if super::autorisations::permise_chemin(security, canonical) { Ok(()) } else { Err(FsDeny::Permission) }
}

/// BOUCHAUD_FRONTIERES_V1 : a l'exec, un programme sans `SECRETS` ne garde pas
/// un identifiant laisse ouvert par son lanceur ; `/dev/null` prend sa place.
pub fn retire_descripteurs_secrets(process: &task::Process) {
    let security = super::policy::current();
    if security.capabilities.contains(Capabilities::SECRETS) {
        return;
    }
    let ouverts: Vec<(i32, usize)> = {
        let files = process.files.lock();
        files.numeros(0, u32::MAX).into_iter()
            .filter_map(|fd| match files.get(fd)?.kind {
                FdKind::File(node) | FdKind::Dir(node) => Some((fd, node)),
                _ => None,
            })
            .collect()
    };
    let mut retires = Vec::new();
    for (fd, node) in ouverts {
        if !chemins::secret(canonical_from_node(node, "").as_str()) {
            continue;
        }
        if let Some(d) = process.files.lock().get_mut(fd) {
            retires.push(core::mem::replace(d, crate::kernel::fd::FileDesc::new(FdKind::Null)));
        }
    }
    crate::kernel::fd::ferme_hors_verrou(retires);
}

/// Le chemin existe-t-il, ET l'appelant a-t-il le droit de le voir ?
///
/// BOUCHAUD_MKDIR_EEXIST_AVANT_EACCES_V1
///
/// `mkdir` d'un chemin qui existe rend `EEXIST` sous Linux AVANT tout
/// controle de permission -- Landlock compris : `security_path_mkdir` n'est
/// appele qu'apres la recherche du nom. `Core::Directory::ensure_directory`
/// (LibCore) en depend : il cree chaque ancetre en ignorant `EEXIST`. Le
/// noyau controlait la mutation d'abord, et RequestServer recevait `EACCES`
/// sur `mkdir("/persist")` -- un dossier qu'il a le droit de LIRE et qui
/// existe toujours :
///
/// ```text
/// [SECURITY-DENY] pid=16 op=fs-create path=/persist reason=outside-sandbox
/// Unable to create disk cache: mkdir: Permission denied (errno=13)
/// ```
///
/// Le cache HTTP sur disque n'a donc jamais ete cree (smoke 35b64893).
///
/// La reponse `EEXIST` n'est rendue que si le chemin est VISIBLE de
/// l'appelant (lecture permise par son profil) : un rendu confine qui sonde
/// `/persist/Downloads` recoit toujours `EACCES`, et `mkdir` ne devient pas
/// un oracle d'existence pour ce qu'il ne peut pas lire.
pub fn existence_visible(security: Snapshot, dirfd: i32, raw_path: &str) -> bool {
    let Some(canonical) = canonical_at(dirfd, raw_path, false) else {
        return false;
    };
    if !sandbox_path_allowed(security, canonical.as_str(), false) {
        return false;
    }
    atteint(security, canonical.as_str()) && ramfs::fs().resolve(canonical.as_str(), 0).is_some()
}

pub fn node_access_allowed(
    security: Snapshot,
    node: usize,
    wanted: AccessMask,
) -> bool {
    let fs = ramfs::fs();
    if node >= fs.nodes.len() || !fs.nodes[node].used {
        return false;
    }
    let item = &fs.nodes[node];
    access::mode_allows(
        security.credentials,
        item.uid as u32,
        item.gid as u32,
        item.mode as u32,
        wanted,
        item.kind == NodeKind::Dir,
    )
}

/// BOUCHAUD_TRAVERSEE_V1 : chaque dossier du chemin se laisse-t-il traverser ?
/// Un fichier lisible a tous dans un dossier ferme (`/home/x`, 0700) ne l'est pas.
/// Le shell du noyau le verifiait (`resolve_checked`), les appels systeme non.
fn traversee_permise(fs: &ramfs::FileSystem, security: Snapshot, canonical: &str) -> Result<(), FsDeny> {
    if security.credentials.euid == 0 { return Ok(()); }
    let mut dossier = 0;
    for nom in canonical.split('/').filter(|n| !n.is_empty()) {
        let d = &fs.nodes[dossier];
        if d.kind != NodeKind::Dir { return Ok(()); } // ENOTDIR est a l'appel systeme
        if !access::mode_allows(security.credentials, d.uid as u32, d.gid as u32, d.mode as u32, AccessMask::EXECUTE, true) {
            return Err(FsDeny::Traversal);
        }
        match fs.find_child(dossier, nom) { Some(n) => dossier = n, None => return Ok(()) }
    }
    Ok(())
}

pub fn atteint(security: Snapshot, canonical: &str) -> bool {
    traversee_permise(&ramfs::fs(), security, canonical).is_ok()
}

fn parent_mutation_allowed(
    fs: &ramfs::FileSystem,
    security: Snapshot,
    canonical: &str,
    sticky_victim: bool,
) -> Result<(), FsDeny> {
    let Some((parent, _)) = fs.resolve_parent_name(canonical, 0) else {
        return Ok(()); // preserve ENOENT/ENOTDIR from the real syscall
    };
    if parent >= fs.nodes.len() || !fs.nodes[parent].used {
        return Ok(());
    }

    let parent_node = &fs.nodes[parent];
    let wanted = AccessMask::WRITE.union(AccessMask::EXECUTE);
    if !access::mode_allows(
        security.credentials,
        parent_node.uid as u32,
        parent_node.gid as u32,
        parent_node.mode as u32,
        wanted,
        true,
    ) {
        return Err(FsDeny::ParentMutation);
    }

    if sticky_victim {
        if let Some(victim) = fs.resolve(canonical, 0) {
            if victim < fs.nodes.len() && fs.nodes[victim].used {
                if !access::sticky_allows(
                    security.credentials,
                    parent_node.uid as u32,
                    parent_node.mode as u32,
                    fs.nodes[victim].uid as u32,
                ) {
                    return Err(FsDeny::StickyDirectory);
                }
            }
        }
    }
    Ok(())
}

pub fn open_allowed(
    security: Snapshot,
    dirfd: i32,
    path: &str,
    flags: u32,
) -> Result<(), FsDeny> {
    match canonical_at(dirfd, path, open_suit(flags)) {
        Some(canonical) => open_allowed_canonique(security, canonical, flags),
        None => Ok(()), // EBADF/ENOTDIR/ELOOP remains the syscall's responsibility
    }
}

/// Le meme controle sur la cible EXACTE qu'un appel systeme a resolue : aucun
/// lien n'est resuivi, donc rien ne peut changer entre le controle et l'usage.
pub fn open_allowed_canonique(
    security: Snapshot,
    canonical: String,
    flags: u32,
) -> Result<(), FsDeny> {
    if privileged_device(canonical.as_str())
        && !security.capabilities.contains(Capabilities::DEVICE_IO)
    {
        return Err(FsDeny::PrivilegedDevice);
    }
    if kernel_trace(canonical.as_str()) && !security.capabilities.contains(Capabilities::DEBUG) {
        return Err(FsDeny::KernelTrace);
    }

    let write = wants_write(flags);
    if security.natif && (write || !super::natif::ressource_publique(&canonical)) {
        return Err(FsDeny::Natif);
    }
    if write && chemins::fige(&canonical) {
        return Err(FsDeny::Fige);
    }
    secrets_proteges(security, canonical.as_str(), write)?;
    permission_accordee(security, canonical.as_str())?;
    #[cfg(not(feature = "banc-gpu-venus"))]
    let ouvre_rendu_venus = false;
    #[cfg(feature = "banc-gpu-venus")]
    let ouvre_rendu_venus = canonical == "/dev/dri/renderD128"
        && flags & (O_CREAT | O_TRUNC) == 0
        && super::policy::compositor_venus(security.pid)
        && crate::drivers::virtio_gpu::host_visible_venus();
    if !ouvre_rendu_venus && !sandbox_path_allowed(security, canonical.as_str(), write) {
        return Err(FsDeny::SandboxPath);
    }

    let fs = ramfs::fs();
    traversee_permise(&fs, security, canonical.as_str())?;
    match fs.resolve(canonical.as_str(), 0) {
        Some(node) if node < fs.nodes.len() && fs.nodes[node].used => {
            let item = &fs.nodes[node];
            if wants_read(flags)
                && !access::mode_allows(
                    security.credentials,
                    item.uid as u32,
                    item.gid as u32,
                    item.mode as u32,
                    AccessMask::READ,
                    item.kind == NodeKind::Dir,
                )
            {
                return Err(FsDeny::ReadMode);
            }
            if write
                && !access::mode_allows(
                    security.credentials,
                    item.uid as u32,
                    item.gid as u32,
                    item.mode as u32,
                    AccessMask::WRITE,
                    item.kind == NodeKind::Dir,
                )
            {
                return Err(FsDeny::WriteMode);
            }
            Ok(())
        }
        _ if flags & O_CREAT != 0 => {
            parent_mutation_allowed(&fs, security, canonical.as_str(), false)
        }
        _ => Ok(()), // preserve ENOENT
    }
}

pub fn mutation_allowed(
    security: Snapshot,
    dirfd: i32,
    raw_path: &str,
    kind: Mutation,
) -> Result<(), FsDeny> {
    match canonical_at(dirfd, raw_path, mutation_suit(kind)) {
        Some(canonical) => mutation_allowed_canonique(security, canonical, kind),
        None => Ok(()),
    }
}

/// Voir `open_allowed_canonique`.
pub fn mutation_allowed_canonique(
    security: Snapshot,
    canonical: String,
    kind: Mutation,
) -> Result<(), FsDeny> {
    if chemins::fige(&canonical) {
        return Err(FsDeny::Fige);
    }
    if !sandbox_path_allowed(security, canonical.as_str(), true) {
        return Err(FsDeny::SandboxPath);
    }
    secrets_proteges(security, canonical.as_str(), true)?;
    permission_accordee(security, canonical.as_str())?;
    // Un processus confine n'a pas a poser de liens pour d'autres.
    if kind == Mutation::SymlinkTarget && super::profile::sandboxe(security.profile) {
        return Err(FsDeny::SandboxPath);
    }

    let fs = ramfs::fs();
    traversee_permise(&fs, security, canonical.as_str())?;
    match kind {
        Mutation::Create | Mutation::RenameTarget | Mutation::LinkTarget
        | Mutation::SymlinkTarget => {
            parent_mutation_allowed(&fs, security, canonical.as_str(), false)
        }
        Mutation::Remove | Mutation::RenameSource => {
            parent_mutation_allowed(&fs, security, canonical.as_str(), true)
        }
        Mutation::Chown => {
            if security.capabilities.contains(Capabilities::FS_ADMIN) {
                Ok(())
            } else {
                Err(FsDeny::Ownership)
            }
        }
        Mutation::Chmod => {
            let Some(node) = fs.resolve(canonical.as_str(), 0) else {
                return Ok(());
            };
            if node >= fs.nodes.len() || !fs.nodes[node].used {
                return Ok(());
            }
            if security.credentials.euid == fs.nodes[node].uid as u32
                || security.capabilities.contains(Capabilities::FS_ADMIN)
            {
                Ok(())
            } else {
                Err(FsDeny::Ownership)
            }
        }
    }
}

/// Validate the descriptor and DAC requirements of a file-backed mmap.  This
/// closes the classic `open(O_RDONLY) -> MAP_SHARED|PROT_WRITE` bypass.
pub fn mmap_allowed(
    security: Snapshot,
    fd: i32,
    prot: u32,
    flags: u32,
) -> Result<(), FsDeny> {
    let process = task::current_process();
    let (kind, open_flags) = {
        let files = process.files.lock();
        let Some(desc) = files.get(fd) else {
            return Ok(()); // preserve EBADF
        };
        (desc.kind.clone(), desc.flags)
    };

    match kind {
        FdKind::File(node) => {
            let mut wanted = AccessMask::READ;
            if flags & MAP_SHARED != 0 && prot & PROT_WRITE != 0 {
                // Shared writable mappings require an actually writable fd.
                if open_flags & O_ACCMODE != O_RDWR {
                    return Err(FsDeny::MappingAccess);
                }
                wanted = wanted.union(AccessMask::WRITE);
            } else if open_flags & O_ACCMODE == O_WRONLY {
                return Err(FsDeny::MappingAccess);
            }

            if node_access_allowed(security, node, wanted) {
                Ok(())
            } else {
                Err(FsDeny::MappingAccess)
            }
        }
        FdKind::Framebuffer => {
            if security.capabilities.contains(Capabilities::DEVICE_IO) {
                Ok(())
            } else {
                Err(FsDeny::PrivilegedDevice)
            }
        }
        _ => Ok(()),
    }
}

pub fn reference_allowed(
    security: Snapshot,
    dirfd: i32,
    raw_path: &str,
) -> Result<(), FsDeny> {
    let Some(canonical) = canonical_at(dirfd, raw_path, true) else {
        return Ok(());
    };
    if !sandbox_path_allowed(security, canonical.as_str(), false) {
        return Err(FsDeny::SandboxPath);
    }
    secrets_proteges(security, canonical.as_str(), false)?;
    permission_accordee(security, canonical.as_str())?;
    let fs = ramfs::fs();
    traversee_permise(&fs, security, canonical.as_str())?;
    let Some(node) = fs.resolve(canonical.as_str(), 0) else {
        return Ok(());
    };
    if node >= fs.nodes.len() || !fs.nodes[node].used {
        return Ok(());
    }
    let item = &fs.nodes[node];
    if access::mode_allows(
        security.credentials,
        item.uid as u32,
        item.gid as u32,
        item.mode as u32,
        AccessMask::READ,
        item.kind == NodeKind::Dir,
    ) {
        Ok(())
    } else {
        Err(FsDeny::ReadMode)
    }
}

/// `fchown` qui ne change RIEN : le proprietaire du fichier le « remet » a
/// son proprietaire et a son groupe actuels (ou -1, « inchange »).
///
/// BOUCHAUD_FCHOWN_SANS_EFFET_V1
///
/// SQLite le fait sur chaque `-wal`, `-shm` et journal qu'il ouvre quand
/// `geteuid() == 0` -- c'est le cas de tout processus Bouchaud -- pour que ces
/// fichiers aient le proprietaire de la base (`robustFchown`). Le noyau
/// refusait tout `fchown` sans FS_ADMIN : trois `[SECURITY-DENY] op=fs-fchown`
/// par base ouverte, pour le navigateur (historique, reglages) et pour
/// RequestServer (index du cache), dans chaque smoke. Linux accepte ce cas
/// pour le proprietaire sans CAP_CHOWN ; il ne donne rien a personne.
pub fn fchown_sans_effet(security: Snapshot, fd: i32, uid: u32, gid: u32) -> bool {
    let process = task::current_process();
    let kind = {
        let files = process.files.lock();
        let Some(desc) = files.get(fd) else {
            return false;
        };
        desc.kind.clone()
    };
    let (FdKind::File(node) | FdKind::Dir(node)) = kind else {
        return false;
    };
    let fs = ramfs::fs();
    if node >= fs.nodes.len() || !fs.nodes[node].used {
        return false;
    }
    let (proprietaire, groupe) = (fs.nodes[node].uid as u32, fs.nodes[node].gid as u32);
    security.credentials.euid == proprietaire
        && (uid == u32::MAX || uid == proprietaire)
        && (gid == u32::MAX || gid == groupe)
}

/// De meme pour un chemin : `tar` et `cp -p` remettent son proprietaire a chaque
/// fichier. Il faut avoir le droit d'en changer les bits, donc etre chez soi.
pub fn chown_sans_effet(security: Snapshot, dirfd: i32, chemin: &str, uid: u32, gid: u32, suit: bool) -> bool {
    let Some(canonique) = canonical_at(dirfd, chemin, suit) else { return false };
    if mutation_allowed_canonique(security, canonique.clone(), Mutation::Chmod).is_err() {
        return false;
    }
    let fs = ramfs::fs();
    fs.resolve(&canonique, 0).is_some_and(|node| {
        let (proprietaire, groupe) = (fs.nodes[node].uid as u32, fs.nodes[node].gid as u32);
        security.credentials.euid == proprietaire
            && (uid == u32::MAX || uid == proprietaire)
            && (gid == u32::MAX || gid == groupe)
    })
}

pub fn fd_metadata_change_allowed(
    security: Snapshot,
    fd: i32,
    chown: bool,
) -> Result<(), FsDeny> {
    let process = task::current_process();
    let kind = {
        let files = process.files.lock();
        let Some(desc) = files.get(fd) else {
            return Ok(()); // preserve EBADF
        };
        desc.kind.clone()
    };
    let (FdKind::File(node) | FdKind::Dir(node)) = kind else {
        return Ok(());
    };

    if chown {
        if security.capabilities.contains(Capabilities::FS_ADMIN) {
            return Ok(());
        }
        return Err(FsDeny::Ownership);
    }

    {
        let fs = ramfs::fs();
        if node >= fs.nodes.len() || !fs.nodes[node].used {
            return Ok(());
        }
        if security.credentials.euid != fs.nodes[node].uid as u32
            && !security.capabilities.contains(Capabilities::FS_ADMIN)
        {
            return Err(FsDeny::Ownership);
        }
    }
    // Le meme fichier par son chemin serait refuse : un descripteur en lecture
    // seule n'en change pas les droits non plus.
    secrets_proteges(security, canonical_from_node(node, "").as_str(), true)
}
