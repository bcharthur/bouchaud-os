//! Entrees/sorties POSIX : descripteurs, RAMFS, peripheriques, attente.
//!
//! Le RAMFS de l'OS est expose sous les structures binaires exactes de Linux
//! (`struct stat`, `struct linux_dirent64`, `struct statx`) : une libc les
//! deserialise champ par champ, un decalage d'octet suffit a faire croire a un
//! fichier vide ou a un type inattendu.
//!
//! Les ioctls implementes sont ceux qu'une pile graphique interroge au
//! demarrage : `FBIOGET_VSCREENINFO`/`FBIOGET_FSCREENINFO` (geometrie et pas de
//! ligne du framebuffer), `TIOCGWINSZ` et `TCGETS` (la libc s'en sert pour
//! decider si la sortie est un terminal), et les `EVIOC*` de base pour evdev.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::drivers::keyboard::{self, Key};
use crate::fs::backing;
use crate::fs::ramfs::{self, NodeKind};
use crate::kernel::abi::{errno, user_read, user_read_u64, user_write, verrous};
use crate::kernel::fd::{device_for_path, FdKind, FileDesc};
use crate::kernel::input;
use crate::kernel::task;

/// `AT_FDCWD` : chemin relatif au repertoire courant.
pub const AT_FDCWD: i32 = -100;
/// `unlinkat` : retirer un REPERTOIRE (sinon, un fichier).
pub const AT_REMOVEDIR: u32 = 0x200;

const O_ACCMODE: u32 = 3;
const O_WRONLY: u32 = 1;
const O_RDWR: u32 = 2;
const O_CREAT: u32 = 0o100;
const O_EXCL: u32 = 0o200;
const O_TRUNC: u32 = 0o1000;
const O_APPEND: u32 = 0o2000;
const O_NONBLOCK: u32 = 0o4000;
const O_DIRECTORY: u32 = 0o200000;
const O_CLOEXEC: u32 = 0o2000000;

const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o40000;
const S_IFCHR: u32 = 0o20000;
const S_IFIFO: u32 = 0o10000;
/// `S_IFSOCK`. Une socket doit se declarer comme telle : `S_ISSOCK` est la
/// seule facon pour un programme de verifier qu'un descripteur herite est bien
/// un canal de communication et non un fichier quelconque. Ladybird s'en sert
/// avant d'adopter la socket que son lanceur lui passe
/// (`LibCore/SystemServerTakeover.cpp`), et refuse le descripteur si `fstat`
/// repond autre chose.
const S_IFSOCK: u32 = 0o140000;
const S_IFLNK: u32 = 0o120000;
const AT_SYMLINK_NOFOLLOW: u32 = 0x100;
const AT_EMPTY_PATH: u32 = 0x1000;

/// Le type d'un noeud, pour `st_mode`.
fn type_du_noeud(kind: NodeKind) -> u32 {
    match kind {
        NodeKind::Dir => S_IFDIR,
        NodeKind::File => S_IFREG,
        NodeKind::Lien => S_IFLNK,
        NodeKind::Prise => S_IFSOCK,
    }
}

// --- Chemins ----------------------------------------------------------------

/// Rend un chemin absolu a partir du repertoire courant du processus, liens
/// symboliques suivis (le dernier composant seulement si `fin`).
fn absolute(path: String, fin: bool) -> Result<String, i64> {
    let path = if path.starts_with('/') {
        path
    } else {
        let cwd = task::current_process().metadata.lock().cwd;
        let mut base = ramfs::path_string(&ramfs::fs(), cwd);
        if !base.ends_with('/') {
            base.push('/');
        }
        base.push_str(&path);
        base
    };
    let suivi = crate::fs::liens::suit(&*ramfs::fs(), &path, fin).map_err(|_| -errno::ELOOP)?;
    Ok(suivi.unwrap_or(path))
}

/// BOUCHAUD_DESCRIPTEUR_PAR_CHEMIN_V1 : le descripteur OUVERT que designe un
/// chemin (`/dev/fd/N`, `/dev/stdin`, `/proc/self/fd/N`), pour `stat`,
/// `statx` et `access` ; `None` s'il n'en designe pas ou s'il est ferme.
fn descripteur_ouvert(path: &str) -> Option<i32> {
    // Les appels *at ont déjà résolu le répertoire. Une chaîne vide
    // désigne le dirfd lui-même (statx), jamais le répertoire courant.
    if path.is_empty() { return None; }
    // Les chemins usuels sont déjà canoniques. Ne pas reconstruire leur
    // chaîne ni le vecteur de composants à chaque stat/access.
    let normalise;
    let cible = if !crate::fs::vfs::deja_canonique(path) {
        normalise = crate::kernel::security::path::normalize_absolute(path);
        normalise.as_str()
    } else {
        path
    };
    let numero = crate::fs::vfs::descripteur_designe(cible)?;
    task::current_process().files.lock().get(numero).map(|_| numero)
}

/// Resout un chemin utilisateur en index de nœud RAMFS.
fn resolve(path: &str) -> Option<usize> {
    let cwd = task::current_process().metadata.lock().cwd;
    ramfs::fs().resolve(path, cwd)
}

/// Construit la cible absolue d'un appel *at(2) a partir de l'identite du
/// repertoire capturee sous le verrou de la table de fichiers.
///
/// SECURITY_DIRFD_BACKEND_V21 : un fichier ordinaire n'est jamais une base de
/// chemin.  Une fois le noeud copie, fermer/reutiliser le fd dans un autre thread
/// ne change plus la cible de CET appel.
///
/// La cible est canonique et ne traverse plus aucun lien symbolique ; le
/// dernier composant n'est suivi que si `fin`.
fn absolute_at(dirfd: i32, path: &str, fin: bool) -> Result<String, i64> {
    let sans_liens = |chemin: &str| {
        crate::kernel::security::filesystem::sans_liens(chemin, fin).map_err(|_| -errno::ELOOP)
    };
    if path.starts_with('/') {
        return sans_liens(path);
    }

    let base_node = if dirfd == AT_FDCWD {
        task::current_process().metadata.lock().cwd
    } else {
        let process = task::current_process();
        let files = process.files.lock();
        let Some(desc) = files.get(dirfd) else {
            return Err(-errno::EBADF);
        };
        match desc.kind {
            FdKind::Dir(node) => node,
            _ => return Err(-errno::ENOTDIR),
        }
    };

    let mut chemin = ramfs::path_string(&ramfs::fs(), base_node);
    chemin.push('/');
    chemin.push_str(path);
    sans_liens(&chemin)
}

/// BOUCHAUD_STAT_DIRFD_V1 : la cible de `newfstatat`, `statx` et `faccessat`.
/// `dirfd` etait ignore : un chemin relatif se resolvait depuis le repertoire
/// COURANT, et `shutil.rmtree` de Python, qui compare `fstatat(dirfd, nom)` a
/// `fstat`, refusait de vider un dossier ou l'y croyait absent. Un chemin
/// absolu ou relatif a `AT_FDCWD` garde la resolution de `stat`.
fn chemin_at(dirfd: i32, path: String, fin: bool) -> Result<String, i64> {
    if dirfd == AT_FDCWD || path.starts_with('/') {
        absolute(path, fin)
    } else {
        absolute_at(dirfd, &path, fin)
    }
}

/// Recheck the RESOLVED backend target, not only the raw syscall arguments.
/// This closes the dirfd close/reuse window between the architecture gate and
/// the filesystem backend: if another thread changes the fd, the second check
/// sees the path this syscall will actually use.
fn security_recheck_open(path: &str, flags: u32) -> Result<(), i64> {
    let security = crate::kernel::security::policy::current();
    match crate::kernel::security::filesystem::open_allowed_canonique(
        security, crate::kernel::security::path::normalize_absolute(path), flags,
    ) {
        Ok(()) => Ok(()),
        Err(reason) => {
            crate::kernel::security::audit::deny_path(
                security.pid,
                security.credentials.euid,
                "open-path-backend",
                crate::kernel::security::filesystem::detail(reason),
                path,
                crate::kernel::security::filesystem::reason(reason),
            );
            Err(-errno::EACCES)
        }
    }
}

fn security_recheck_mutation(
    path: &str,
    kind: crate::kernel::security::filesystem::Mutation,
    operation: &'static str,
) -> Result<(), i64> {
    let security = crate::kernel::security::policy::current();
    match crate::kernel::security::filesystem::mutation_allowed_canonique(
        security, crate::kernel::security::path::normalize_absolute(path), kind,
    ) {
        Ok(()) => Ok(()),
        Err(reason) => {
            crate::kernel::security::audit::deny_path(
                security.pid,
                security.credentials.euid,
                operation,
                crate::kernel::security::filesystem::detail(reason),
                path,
                crate::kernel::security::filesystem::reason(reason),
            );
            Err(-errno::EACCES)
        }
    }
}

// --- Lecture / ecriture ------------------------------------------------------

/// Ecrit sur la console : ecran (VGA ou bureau) et port serie de debug.
fn console_write(data: &[u8]) {
    // BOUCHAUD_SERIE_FIFO_V1
    //
    // Ce chemin ecrivait `serial_print!("{}", octet as char)` -- un `write_fmt`
    // complet par octet, sous le gros verrou du noyau. Un programme bavard y
    // serialisait les quatre coeurs derriere COM1 ; `[BKL-SYSCALL]` mesurait
    // jusqu'a 152 ms de detention pour un seul `write`.
    //
    // C'etait aussi FAUX : un octet de 0x80 a 0xFF devient un `char` Latin-1,
    // que le formateur reencode en deux octets UTF-8. La sortie UTF-8 d'un
    // programme arrivait en mojibake. Les octets passent maintenant tels quels.
    //
    // En mode non interactif, `print!` recopie deja tout sur COM1 : ecrire ici
    // en plus afficherait chaque ligne du programme en double.
    //
    // BOUCHAUD_SERIE_ECRITURE_ATOMIQUE_V1 : ligne par ligne sous le jeton
    // serie, comme les lignes du noyau -- sans lui, une ligne du noyau emise
    // par un autre coeur coupait la ligne du programme en deux.
    //
    // BOUCHAUD_CONSOLE_POINT_SUR_V1 : et un point sur de preemption ENTRE deux
    // lignes. L'ecriture entiere tenait le coeur en mode noyau, que la demande
    // ordinaire d'une tache prete ne coupe pas : run 39424044836 (KVM), un
    // `writev` sur la console a tenu le coeur 0 jusqu'a 349 ms, une
    // interactive prete derriere lui 62 ms ; banc ABCD TCG, 247 attentes
    // interactives > 200 us derriere un appel systeme (pire 9,9 ms). Les
    // lignes restent entieres (une fin de ligne ne coupe aucune sequence
    // UTF-8) ; seules des lignes d'autres coeurs peuvent s'intercaler.
    let mut reste = data;
    while !reste.is_empty() {
        let fin = reste.iter().position(|&o| o == b'\n').map_or(reste.len(), |i| i + 1);
        let (ligne, suite) = reste.split_at(fin);
        // BOUCHAUD_SERIE_UNE_COPIE_V1 : UNE emission COM1 par ligne, ici, et
        // l'ecran (ou la capture du terminal) sans seconde copie serie.
        // `print!` recopiait la ligne sur COM1 en mode miroir ET dans tout
        // noyau `reference-desktop` : chaque ligne de l'anneau 3 y passait
        // deux fois (banc ota-complet, run local du 13/11 : 48 lignes pour 24
        // parties ; updated, serviced et Ladybird de meme).
        crate::drivers::serial::ecris_lignes(ligne);
        crate::drivers::vga::_print_sans_serie(format_args!("{}", String::from_utf8_lossy(ligne)));
        reste = suite;
        if !reste.is_empty() {
            let _ = crate::kernel::scheduler::preempt::safe_point();
        }
    }
}

/// Lit la console (clavier). Bloque jusqu'a disposer d'au moins un octet.
fn console_read(max: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        while let Some(key) = keyboard::try_key() {
            match key {
                Key::Char(byte) => out.push(byte),
                Key::Enter => out.push(b'\n'),
                Key::Tab => out.push(b'\t'),
                Key::Backspace => {
                    out.pop();
                }
                _ => {}
            }
            if out.len() >= max {
                return out;
            }
        }
        if !out.is_empty() {
            return out;
        }
        // Rien a lire : on rend la main plutot que de monopoliser le CPU.
        //
        // C'etait `attends_un_tick()`, qui EXIGE le gros verrou -- son
        // `debug_assert` le dit -- parce qu'elle le suspend pendant le sommeil.
        // Tant que `read` s'executait sous BKL, cela passait ; la console
        // dormait donc en le tenant, a chaque lecture sans touche en attente.
        //
        // L'attente de readiness, elle, choisit son chemin selon la profondeur
        // reelle : detachee a zero, ancienne au-dessus. Elle convient donc aux
        // deux, et l'echeance d'un tick reproduit exactement l'ancien rythme de
        // reveil -- le clavier signale le compositeur, pas cette file, donc
        // c'est l'echeance qui ramene ici pour relire.
        let ticket = crate::kernel::fd::readiness_ticket();
        let echeance = crate::kernel::timer::monotonic_ns()
            .saturating_add(1_000_000_000 / crate::kernel::timer::TICKS_PER_SECOND);
        crate::kernel::fd::wait_readiness(ticket, Some(echeance));
    }
}

/// Drapeaux d'ouverture d'un descripteur (0 s'il n'existe pas).
///
/// Lus a chaque tour d'une attente et non une fois pour toutes : `fcntl` peut
/// basculer un descripteur en non bloquant depuis un autre thread pendant
/// qu'on attend dessus.
fn fd_flags(fd: i32) -> u32 {
    crate::kernel::abi::processus_courant()
        .files.lock()
        .get(fd)
        .map(|desc| desc.flags)
        .unwrap_or(0)
}

/// `read`.
///
/// Le mode bloquant est lu sur le descripteur, comme le veut POSIX. Un appelant
/// qui porte une intention PLUS FORTE que le descripteur -- `recvfrom` avec
/// `MSG_DONTWAIT`, par exemple -- passe par [`lit_octets`] et la dit
/// explicitement.
pub fn sys_read(fd: i32, buffer: u64, count: usize) -> i64 {
    let non_bloquant = fd_flags(fd) & O_NONBLOCK != 0;
    lit_octets(fd, buffer, count, non_bloquant)
}

/// `read`, avec l'intention bloquante DITE plutot que devinee.
///
/// # Pourquoi ce parametre existe
///
/// `recvfrom` avec `MSG_DONTWAIT` sur une paire de sockets ne pouvait pas se
/// contenter d'appeler `sys_read` : le drapeau est local a l'appel, et poser
/// `O_NONBLOCK` sur le descripteur le temps de la lecture aurait montre aux
/// autres fils un etat qui ne leur appartient pas.
///
/// Il TESTAIT donc le tampon avant d'entrer dans `sys_read`, et ce test devait
/// etre atomique vis-a-vis des autres taches : sans cela, un autre coeur vidant
/// le tampon entre le test et l'entree faisait bloquer deux secondes une
/// lecture declaree non bloquante. C'est le gros verrou qui donnait cette
/// atomicite -- et c'etait la DERNIERE raison pour laquelle le chemin socket le
/// prenait encore.
///
/// Porter l'intention jusqu'ici supprime le test, donc le besoin d'atomicite,
/// donc le verrou. Il n'y a plus de fenetre entre deux decisions : il n'y a
/// qu'une decision.
pub fn lit_octets(fd: i32, buffer: u64, count: usize, non_bloquant: bool) -> i64 {
    if count == 0 {
        return 0;
    }
    let process = task::current_process();
    let kind = match process.files.lock().get(fd) {
        Some(desc) => desc.kind.clone(),
        None => return -errno::EBADF,
    };

    match kind {
        FdKind::Pty(p, c) => super::pty::lit(&p, c, buffer, count, non_bloquant),
        FdKind::Console => {
            let data = console_read(count);
            if !user_write(buffer, &data) {
                return -errno::EFAULT;
            }
            data.len() as i64
        }
        FdKind::Null => 0,
        // Pas de capture : la sortie audio ne se lit pas. Rendre 0 vaut « fin
        // de fichier », ce qu'un programme sait interpreter, alors qu'une
        // erreur le ferait renoncer.
        FdKind::Audio => 0,
        FdKind::Zero => {
            // BOUCHAUD_COPIE_BORNEE_V1 : par tranches, jamais `count` octets
            // de tas noyau d'un coup.
            let zeros = alloc::vec![0u8; count.min(TRANCHE_COPIE)];
            let mut ecrits = 0usize;
            while ecrits < count {
                let n = (count - ecrits).min(zeros.len());
                if !user_write(buffer.wrapping_add(ecrits as u64), &zeros[..n]) {
                    return if ecrits > 0 { ecrits as i64 } else { -errno::EFAULT };
                }
                ecrits += n;
            }
            count as i64
        }
        FdKind::Random => {
            let mut data = alloc::vec![0u8; count.min(4096)];
            crate::net::security::tls::rng::fill(&mut data);
            let len = data.len();
            if user_write(buffer, &data) {
                len as i64
            } else {
                -errno::EFAULT
            }
        }
        FdKind::File(node) => {
            let offset = process
                .files.lock()
                .get(fd)
                .map(|d| d.position())
                .unwrap_or(0);
            let total = backing::logical_len(node);
            if offset >= total {
                return 0;
            }
            let wanted = core::cmp::min(count, total - offset);
            let got = match lit_fichier_par_tranches(node, offset, buffer, wanted) {
                Ok(got) => got,
                Err(code) => return code,
            };
            if let Some(desc) = process.files.lock().get_mut(fd) {
                desc.place_position(offset + got);
            }
            got as i64
        }
        // Instantane : un fichier ordinaire, mais dont le contenu vit dans le
        // descripteur et non dans le RAMFS. La glibc lit `/proc/self/maps` par
        // `getdelim`, donc en plusieurs `read` successifs : le decalage doit
        // avancer comme pour un vrai fichier.
        FdKind::Instantane(ref contenu) => {
            let offset = process
                .files.lock()
                .get(fd)
                .map(|d| d.position())
                .unwrap_or(0);
            if offset >= contenu.len() {
                return 0;
            }
            let fin = core::cmp::min(contenu.len(), offset.saturating_add(count));
            if !user_write(buffer, &contenu[offset..fin]) {
                return -errno::EFAULT;
            }
            if let Some(desc) = process.files.lock().get_mut(fd) {
                desc.place_position(fin);
            }
            (fin - offset) as i64
        }
        FdKind::Dir(_) | FdKind::DossierMonte(_) => -errno::EISDIR,
        FdKind::Framebuffer | FdKind::VirtualTerminal | FdKind::GpuRender(_) | FdKind::GpuAmd(_) | FdKind::GpuTravail(_) => -errno::EINVAL,
        #[cfg(feature = "banc-gpu-venus")]
        FdKind::GpuFence(_) => -errno::EINVAL,
        FdKind::InputKeyboard => read_input(buffer, count, input::Device::Keyboard),
        FdKind::InputMouse => read_input(buffer, count, input::Device::Mouse),
        FdKind::Pipe(shared, readable) => {
            if !readable {
                return -errno::EBADF;
            }
            let non_bloquant = fd_flags(fd) & O_NONBLOCK != 0;
            let data: Vec<u8> = loop {
                let ticket = crate::kernel::fd::readiness_ticket();
                // BOUCHAUD_TUBE_LECTEURS_V1 : les octets se prennent sous le
                // MEME verrou que le test « vide ». Relu a part, un autre
                // lecteur prenait le dernier octet entre les deux, et celui-ci
                // rendait 0 -- une fin de fichier -- alors que des ecrivains
                // existaient (cargo -j16 : « early EOF on jobserver pipe »).
                // Le guard ne survit jamais a l'attente : l'ecrivain qu'on
                // attend a besoin du meme SpinLock.
                let plus_d_ecrivain = {
                    let mut state = shared.lock();
                    if !state.buffer.is_empty() {
                        let len = core::cmp::min(count, state.buffer.len());
                        break state.buffer.drain(..len).collect();
                    }
                    state.writers == 0
                };
                // Tube vide et plus personne pour ecrire : c'est la fin de
                // fichier, pas une attente.
                if plus_d_ecrivain {
                    return 0;
                }
                if non_bloquant {
                    return -errno::EAGAIN;
                }
                // Un `read` bloquant attend. Sans cela, tout code qui lit un
                // tube sans passer par `poll` — c'est-a-dire l'immense
                // majorite — recevrait EAGAIN sur un tube parfaitement valide.
                // BOUCHAUD_SMP_BLOCKING_IO_FIX_V1: une attente bloquante doit
                // marquer la tache Blocked afin que schedule() libere le BKL global
                // pendant que le producteur/consommateur progresse sur un autre CPU.
                crate::kernel::fd::wait_readiness(ticket, None);
            };
            // BOUCHAUD_REVEIL_CIBLE_V1 : les ecrivains de CE tube seulement.
            crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&shared)); // le tube redevient inscriptible
            if user_write(buffer, &data) {
                data.len() as i64
            } else {
                -errno::EFAULT
            }
        }
        FdKind::EventFd(state) => {
            if count < 8 {
                return -errno::EINVAL;
            }
            let mut state = state.lock();
            if state.counter == 0 {
                return -errno::EAGAIN;
            }
            // Mode normal : on rend le compteur entier et on le vide. Mode
            // semaphore : une unite a la fois.
            let value = if state.semaphore { 1 } else { state.counter };
            state.counter -= value;
            drop(state);
            if user_write(buffer, &value.to_le_bytes()) {
                8
            } else {
                -errno::EFAULT
            }
        }
        FdKind::Inotify(etat) => loop {
            let ticket = crate::kernel::fd::readiness_ticket();
            let lu = etat.lock().instance.lit(count);
            match lu {
                Err(code) => return code,
                Ok(octets) if !octets.is_empty() => {
                    return if user_write(buffer, &octets) { octets.len() as i64 } else { -errno::EFAULT };
                }
                Ok(_) => {}
            }
            if non_bloquant {
                return -errno::EAGAIN;
            }
            if task::signal_interrompt_attente() {
                return -errno::EINTR;
            }
            crate::kernel::fd::wait_readiness(ticket, None);
        },
        FdKind::TimerFd(state) => {
            if count < 8 {
                return -errno::EINVAL;
            }
            let expired = {
                let mut state = state.lock();
                refresh_timerfd(&mut state);
                let value = state.expirations;
                state.expirations = 0;
                value
            };
            crate::kernel::fd::note_activite(crate::kernel::fd::cle_de(&state));
            if expired == 0 {
                return -errno::EAGAIN;
            }
            if user_write(buffer, &expired.to_le_bytes()) {
                8
            } else {
                -errno::EFAULT
            }
        }
        FdKind::Socket(_) => {
            // Le seul puits de `read` dont l'etat reste global sans verrou :
            // l'anneau e1000 et la pile inet. Le domaine est borne a la
            // mutation reseau elle-meme, exactement comme la branche
            // symetrique de `ecrit_octets` -- la resolution du descripteur et
            // la recopie vers l'utilisateur restent paralleles.
            //
            // Le domaine est `Reseau` et non `Fd` : ce n'est pas la couche des
            // descripteurs qui a besoin du verrou, c'est l'anneau. L'attribuer
            // a `Fd` faisait porter au sous-systeme des descripteurs une dette
            // qui n'est pas la sienne, et cachait la seule qui reste ici.
            // BOUCHAUD_C8_READ_SOCKET_SANS_BKL_EXTERNE_V2
            // `sys_recvfrom` borne maintenant lui-meme le legacy inet autour
            // des pumps TCP/UDP ; aucune attente ne doit rester sous un BKL
            // englobant depuis read(2).
            crate::kernel::abi::net::sys_recvfrom(fd, buffer, count, 0, 0, 0)
        }
        FdKind::SocketPair(inbox, _) => {
            // Une lecture bloquante attend que l'autre bout ecrive. Rendre
            // `EAGAIN` tout de suite, comme on le faisait, obligeait chaque
            // appelant a boucler lui-meme — et surtout, cela faisait echouer le
            // premier `recvmsg` d'un dialogue entre deux processus, celui qui
            // arrive avant que le pair ait eu la main.
            if inbox.lock().octets.is_empty() && !non_bloquant {
                let echeance = crate::kernel::timer::monotonic_ns().saturating_add(2_000_000_000);
                loop {
                    let ticket = crate::kernel::fd::readiness_ticket();
                    if !inbox.lock().octets.is_empty()
                        || crate::kernel::timer::monotonic_ns() >= echeance
                    {
                        break;
                    }
                    crate::kernel::fd::wait_readiness(ticket, Some(echeance));
                }
            }
            let mut guard = inbox.lock();
            if guard.octets.is_empty() {
                return -errno::EAGAIN;
            }
            let (data, droits) = guard.retire(count);
            drop(guard);
            // Un `read` ordinaire perd les descripteurs de l'envoi, comme sous Linux.
            crate::kernel::fd::ferme_hors_verrou(droits);
            crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&inbox)); // le pair peut de nouveau ecrire
            if user_write(buffer, &data) {
                data.len() as i64
            } else {
                -errno::EFAULT
            }
        }
        FdKind::Epoll(_) => -errno::EINVAL,
    }
}

/// Met a jour le compteur d'expirations d'un `timerfd` en fonction de l'heure.
fn refresh_timerfd(state: &mut crate::kernel::fd::TimerFdState) {
    if state.deadline == 0 {
        return;
    }
    let now = crate::kernel::timer::ticks();
    if now < state.deadline {
        return;
    }
    if state.interval == 0 {
        state.expirations += 1;
        state.deadline = 0; // one-shot : desarme
    } else {
        let late = now - state.deadline;
        let count = late / state.interval + 1;
        state.expirations += count;
        state.deadline += count * state.interval;
    }
}

/// `write`.
/// `write`.
pub fn sys_write(fd: i32, buffer: u64, count: usize) -> i64 {
    if count == 0 {
        return 0;
    }
    // BOUCHAUD_COPIE_BORNEE_V1 : par tranches. Un seul `write` de 200 Mio
    // allouait 200 Mio de tas noyau contigu, et l'echec d'allocation est une
    // panique : n'importe quel programme arretait la machine. On enchaine les
    // tranches tant que chacune passe ENTIERE ; une ecriture partielle ou une
    // erreur s'arrete la, exactement comme un appel unique.
    //
    // Exception : un FICHIER ordinaire s'ecrit en UN seul appel, sous un seul
    // verrou du systeme de fichiers, comme avant -- sinon deux `O_APPEND` de
    // plus d'une tranche pouvaient s'entrelacer (revue #340). La copie y reste
    // bornee : jamais plus que la taille maximale d'un fichier RAMFS, au-dela
    // de laquelle l'ecriture serait refusee de toute facon.
    // Un `memfd` creux (BOUCHAUD_MEMFD_CREUX_V1) passe par tranches : il peut
    // etre plus grand que ce que le tas noyau sait porter d'un bloc.
    let fichier = match task::current_process().files.lock().get(fd).map(|d| &d.kind) {
        Some(FdKind::File(node)) => Some(*node),
        _ => None,
    };
    let gros = count > ramfs::SEUIL_GROS;
    let est_fichier = fichier.is_some_and(|node| !gros && !crate::kernel::partage::est_creux(node));
    if est_fichier {
        let n = count.min(crate::fs::ramfs::MAX_FILE_SIZE);
        return match user_read(buffer, n) {
            Some(data) => ecrit_octets(fd, &data),
            None => -errno::EFAULT,
        };
    }
    // BOUCHAUD_MEMFD_CREUX_ATOMIQUE_V1 : un `write` volumineux dans un `memfd`
    // creux traverse plusieurs tranches. Le verrou des ecritures creuses est
    // tenu d'un bout a l'autre : deux `O_APPEND` de plus d'une tranche ne
    // s'entrelacent plus (chacun reste un bloc contigu a la fin logique), et
    // une troncature ne s'intercale pas entre deux tranches. Les copies
    // utilisateur se font sous ce verrou dormant ; le defaut de page d'une
    // projection du meme memfd ne le prend jamais.
    let _ecriture_creuse = fichier
        .filter(|node| gros || crate::kernel::partage::est_creux(*node))
        .map(|_| ECRITURES_CREUX.lock());
    let verrou_tenu = _ecriture_creuse.is_some();
    let mut ecrits = 0usize;
    while ecrits < count {
        let n = (count - ecrits).min(TRANCHE_COPIE);
        let data = match user_read(buffer.wrapping_add(ecrits as u64), n) {
            Some(data) => data,
            None => return if ecrits > 0 { ecrits as i64 } else { -errno::EFAULT },
        };
        let r = ecrit_octets_interne(fd, &data, verrou_tenu);
        if r < 0 {
            return if ecrits > 0 { ecrits as i64 } else { r };
        }
        ecrits += r as usize;
        if (r as usize) < n {
            break;
        }
    }
    ecrits as i64
}

/// Taille d'une tranche de copie entre espace utilisateur et noyau.
///
/// BOUCHAUD_COPIE_BORNEE_V1 : un `read`/`write` ne tient jamais plus que cela
/// de tas noyau, quelle que soit la taille demandee par le programme.
pub(crate) const TRANCHE_COPIE: usize = 256 * 1024;

/// Lit `wanted` octets de `node` a `offset` vers `buffer`, par tranches.
///
/// Rend le nombre d'octets copies (moins que `wanted` seulement en fin de
/// fichier), ou `-EFAULT` si rien n'a pu etre ecrit chez l'appelant.
fn lit_fichier_par_tranches(node: usize, offset: usize, buffer: u64, wanted: usize) -> Result<usize, i64> {
    crate::kernel::partage::coherence_avant_lecture(node);
    let mut tampon = alloc::vec![0u8; wanted.min(TRANCHE_COPIE)];
    let mut copies = 0usize;
    while copies < wanted {
        let n = (wanted - copies).min(tampon.len());
        let got = backing::read_at(node, offset + copies, &mut tampon[..n]);
        if got == 0 {
            break;
        }
        if !user_write(buffer.wrapping_add(copies as u64), &tampon[..got]) {
            return if copies > 0 { Ok(copies) } else { Err(-errno::EFAULT) };
        }
        copies += got;
        // PAS d'arret sur une lecture courte : `backing::read_at` s'arrete a
        // la frontiere d'une etendue du disque paresseux (64 Kio), sans que ce
        // soit la fin du fichier. Rendre ce morceau a l'appelant donnait des
        // `read`/`pread` courts au milieu d'un fichier ordinaire -- ce
        // qu'aucun lecteur n'attend : la JVM lisait des classes tronquees
        // dans `lib/modules` (ClassFormatError). Seul `got == 0` est la fin.
    }
    Ok(copies)
}

/// Ecrit dans un `memfd` creux et l'agrandit au besoin. Les pages recoivent
/// les octets AVANT que la taille ne les rende visibles.
/// Serialise les ecritures par descripteur dans les `memfd` creux
/// (BOUCHAUD_MEMFD_CREUX_SERIALISE_V1). Dormant : tenu pendant l'allocation.
static ECRITURES_CREUX: crate::kernel::sync::SleepMutex<()> = crate::kernel::sync::SleepMutex::new(());

fn ecrit_memfd_creux(node: usize, debut: usize, data: &[u8]) -> i64 {
    let Some(fin) = debut.checked_add(data.len()).filter(|fin| *fin <= ramfs::MAX_CREUX) else {
        return -errno::EFBIG;
    };
    let ecrits = crate::kernel::partage::ecrit_creux(node, debut, data);
    if ecrits == 0 && fin > debut {
        return -errno::ENOSPC;
    }
    let mut fs = ramfs::fs();
    let creux = &mut fs.nodes[node].creux;
    *creux = (*creux).max(debut + ecrits);
    fs.touche(node);
    ecrits as i64
}

/// Un fichier qui atteindrait `fin` doit-il quitter le tas
/// (BOUCHAUD_GROS_FICHIERS_V1) ? Jamais sous `/persist`.
fn doit_grossir(fs: &ramfs::FileSystem, node: usize, fin: usize) -> bool {
    fin > ramfs::SEUIL_GROS && fs.nodes[node].creux == 0
        && fs.racine_durable(node) != Some(ramfs::Durable::Persist)
}

/// Agrandit un fichier ordinaire, zeros a la fin. La longueur vient d'un
/// programme : `resize` seul ferait paniquer le noyau quand le tas n'a pas de
/// bloc assez grand. `false` = plus de place.
fn agrandit(content: &mut Vec<u8>, longueur: usize) -> bool {
    if longueur <= content.len() {
        return true;
    }
    let manque = longueur - content.len();
    if content.try_reserve(manque).is_err() && content.try_reserve_exact(manque).is_err() {
        return false;
    }
    content.resize(longueur, 0);
    true
}

/// Change la taille d'un fichier que l'appelant tient.
fn retaille(node: usize, length: usize) -> i64 {
    if length > ramfs::MAX_CREUX {
        return -errno::EFBIG;
    }
    // BOUCHAUD_MEMFD_CREUX_SERIALISE_V1 : une troncature d'un fichier creux
    // choisit la taille logique, efface les pages au-dela, puis la publie ;
    // une ecriture creuse fait les memes pas dans l'autre sens. Les deux
    // doivent s'exclure : sinon une reduction efface le contenu d'une page
    // qu'une ecriture concurrente vient de remplir (donnees perdues), ou la
    // taille `creux` publiee ne designe plus les pages reellement remplies.
    // Le meme verrou dormant que l'ecriture, pris AVANT `fs` comme elle.
    let _ecriture = ECRITURES_CREUX.lock();
    let (nomme, creux, grossir) = {
        let fs = ramfs::fs();
        // Un `memfd` vide sait devenir creux sans rien recopier.
        let direct = fs.est_anonyme(node) && fs.nodes[node].content.is_empty();
        (!fs.est_anonyme(node), fs.nodes[node].creux != 0, !direct && doit_grossir(&fs, node, length))
    };
    if grossir && crate::kernel::partage::grossit(node).is_none() {
        return -errno::ENOSPC;
    }
    if nomme && creux && length == 0 {
        // Vide, un fichier nomme reprend la forme ordinaire. Ses pages encore
        // projetees se relisent a zero.
        crate::kernel::partage::efface_creux_apres(node, 0);
        let mut fs = ramfs::fs();
        fs.nodes[node].creux = 0;
        crate::kernel::partage::abandonne(node);
        fs.touche(node);
        return 0;
    }
    let mut fs = ramfs::fs();
    match fs.retaille_creux(node, length) {
        Some(Ok(ancienne)) => {
            drop(fs);
            if length < ancienne {
                crate::kernel::partage::efface_creux_apres(node, length);
            }
            return 0;
        }
        Some(Err(())) => return -errno::EFBIG,
        None => {}
    }
    if length > ramfs::MAX_FILE_SIZE {
        return -errno::EFBIG;
    }
    let content = &mut fs.nodes[node].content;
    content.truncate(length);
    if !agrandit(content, length) {
        return -errno::ENOSPC;
    }
    fs.touche(node); // BOUCHAUD_MTIME_STABLE_V1
    0
}

/// `write`, une fois les octets deja en memoire noyau.
///
/// Separe de [`sys_write`] pour que `sendfile` puisse ecrire vers n'importe
/// quelle sorte de descripteur sans repasser par un tampon utilisateur : la
/// source d'un `sendfile` est un fichier, sa destination est le plus souvent
/// une socket ou un tube, et les deux bouts vivent dans le noyau.
pub fn ecrit_octets(fd: i32, data: &[u8]) -> i64 {
    ecrit_octets_interne(fd, data, false)
}

/// `verrou_tenu` : l'appelant tient deja `ECRITURES_CREUX` (ecriture par
/// tranches d'un `memfd` creux) ; ce verrou dormant n'est pas reentrant.
/// BOUCHAUD_FRONTIERES_V1 : le droit d'ecrire se juge a l'ouverture ; un
/// fichier ouvert en lecture seule ne s'ecrit ni ne se tronque ensuite.
fn fichier_en_lecture_seule(desc: &FileDesc) -> bool {
    matches!(desc.kind, FdKind::File(_)) && desc.flags & O_ACCMODE == 0
}

fn ecrit_octets_interne(fd: i32, data: &[u8], verrou_tenu: bool) -> i64 {
    let count = data.len();
    if count == 0 {
        return 0;
    }
    // V14: no TASKS/BKL lookup on the hot write path. The Process Arc is
    // CPU-local and each descriptor/object supplies its own synchronisation.
    let process = crate::kernel::abi::processus_courant();
    let kind = match process.files.lock().get(fd) {
        Some(desc) if fichier_en_lecture_seule(desc) => return -errno::EBADF,
        Some(desc) => desc.kind.clone(),
        None => return -errno::EBADF,
    };

    match kind {
        FdKind::Pty(p, c) => super::pty::ecrit(&p, c, data, fd_flags(fd) & O_NONBLOCK != 0),
        FdKind::Console => {
            // LE SEUL CANAL PAR OU UN REFUS DE NAVIGATION SORT DE L'ANNEAU 3.
            //
            // Le `RequestServer` renonce a une requete AVANT tout `connect`
            // quand le resolveur n'est pas configure : aucun appel systeme
            // reseau n'a lieu, et le noyau ne voit rien. La seule trace est la
            // ligne que notre propre correctif fait ecrire sur la sortie
            // d'erreur -- que ce chemin transporte deja.
            //
            // On ne lit pas la sortie du navigateur : on reconnait un marqueur
            // qu'on y a mis. Le test est borne a un seul motif, et tout le
            // reste passe sans examen.
            let navigation_now = crate::kernel::timer::monotonic_ns();
            crate::kernel::services::navigation::reconnait_un_refus(
                &data,
                navigation_now,
            );
            // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
            crate::kernel::services::navigation::reconnait_document_charge(
                &data,
                navigation_now,
            );
            // La console porte son propre verrou (BOUCHAUD_CONSOLE_VERROU_V1),
            // COM1 son jeton d'emission : le gros verrou ne protegeait plus rien.
            console_write(&data);
            count as i64
        }
        FdKind::Null => count as i64,
        FdKind::Zero => count as i64,
        FdKind::Random => count as i64,
        // `/proc/self/maps` decrit un etat, il ne le recoit pas.
        FdKind::Instantane(_) => -errno::EBADF,
        FdKind::Audio => {
            // Le pilote AC97 porte son propre verrou (BOUCHAUD_AC97_VERROU_V1) :
            // chaque appel ci-dessous est atomique, et l'attente de place se
            // fait sans rien tenir.
            if !crate::drivers::ac97::pret() && !crate::drivers::ac97::init() {
                return -errno::ENODEV;
            }
            let ecrits = crate::drivers::ac97::ecrit(&data);
            if ecrits == 0 {
                // Les tampons sont pleins. En mode bloquant on attend qu'un
                // tampon se libere plutot que de rendre une erreur : c'est ce
                // qu'attend un programme qui pousse du son en boucle.
                let bloquant = {
                    let borrowed = process.files.lock();
                    borrowed.get(fd)
                        .map(|d| d.flags & O_NONBLOCK == 0)
                        .unwrap_or(true)
                };
                if !bloquant {
                    return -errno::EAGAIN;
                }
                let echeance =
                    crate::kernel::timer::ticks() + crate::kernel::timer::ms_to_ticks(200);
                while crate::drivers::ac97::libres() == 0
                    && crate::kernel::timer::ticks() < echeance
                {
                    task::attends_un_tick();
                }
                let ecrits = crate::drivers::ac97::ecrit(&data);
                if ecrits == 0 {
                    -errno::EAGAIN
                } else {
                    ecrits as i64
                }
            } else {
                ecrits as i64
            }
        }
        FdKind::File(node) => {
            if !crate::fs::atelier::rend_modifiable(node) {
                return -errno::EROFS;
            }
            // Le gros verrou ne protegeait plus ici que le RAMFS, qui a
            // desormais le sien. Ce qu'il masquait EN PLUS, c'est un ordre :
            // la table des descripteurs (rang `FdTable`) se prend AVANT le
            // systeme de fichiers (rang `Vfs`), jamais pendant. Le report de
            // l'offset attend donc que le systeme de fichiers soit rendu.
            //
            // L'ajout en fin de fichier reste atomique : `start` se lit et
            // s'ecrit sous le meme garde `fs`.
            let (position, append) = {
                let borrowed = process.files.lock();
                let desc = borrowed.get(fd).unwrap();
                (desc.position_partagee(), desc.flags & O_APPEND != 0)
            };
            let end = {
                let mut fs = ramfs::fs();
                if fs.nodes[node].creux != 0 {
                    // BOUCHAUD_MEMFD_CREUX_SERIALISE_V1 : l'ecriture creuse
                    // alloue des pages, donc ne peut pas garder `fs`. Le choix
                    // de l'offset, l'ecriture et le report de la position
                    // restent pourtant un seul pas, comme pour un fichier
                    // ordinaire : sinon deux ecrivains qui partagent la
                    // position (fils, `fork`) ou ajoutent en fin (`O_APPEND`)
                    // lisent le meme debut et s'ecrasent. Verrou dormant, pris
                    // `fs` rendu ; `fs` n'est repris qu'en dessous de lui.
                    drop(fs);
                    let _ecriture = if verrou_tenu { None } else { Some(ECRITURES_CREUX.lock()) };
                    // Le mode a pu changer pendant l'attente du verrou
                    // (troncature a zero, puis ecriture ordinaire). Verrou
                    // tenu, il ne bouge plus : on rejuge, une seule fois.
                    if !verrou_tenu && ramfs::fs().nodes[node].creux == 0 {
                        return ecrit_octets_interne(fd, data, true);
                    }
                    let start = if append { ramfs::fs().nodes[node].creux } else { position.load(core::sync::atomic::Ordering::Acquire) };
                    let ecrits = ecrit_memfd_creux(node, start, data);
                    if ecrits > 0 {
                        position.store(start + ecrits as usize, core::sync::atomic::Ordering::Release);
                    }
                    return ecrits;
                }
                let content = &mut fs.nodes[node].content;
                let start = if append { content.len() } else { position.load(core::sync::atomic::Ordering::Acquire) };
                if start.checked_add(data.len()).is_some_and(|fin| doit_grossir(&fs, node, fin)) {
                    drop(fs);
                    let _ecriture = if verrou_tenu { None } else { Some(ECRITURES_CREUX.lock()) };
                    if crate::kernel::partage::est_creux(node) {
                        return ecrit_octets_interne(fd, data, true);
                    }
                    let Some(taille) = crate::kernel::partage::grossit(node) else { return -errno::ENOSPC };
                    let start = if append { taille } else { position.load(core::sync::atomic::Ordering::Acquire) };
                    let ecrits = ecrit_memfd_creux(node, start, data);
                    if ecrits > 0 {
                        position.store(start + ecrits as usize, core::sync::atomic::Ordering::Release);
                    }
                    return ecrits;
                }
                let content = &mut fs.nodes[node].content;
                let end = start.saturating_add(data.len());
                if end > ramfs::MAX_FILE_SIZE {
                    return -errno::EFBIG;
                }
                if !agrandit(content, end) {
                    return -errno::ENOSPC;
                }
                content[start..end].copy_from_slice(&data);
                fs.touche(node); // BOUCHAUD_MTIME_STABLE_V1
                // Sous le meme garde : deux processus qui partagent la
                // position n'ecrivent jamais au meme endroit.
                position.store(end, core::sync::atomic::Ordering::Release);
                end
            };
            crate::kernel::partage::coherence_apres_ecriture(node, end - data.len(), &data);
            data.len() as i64
        }
        FdKind::Dir(_) | FdKind::DossierMonte(_) => -errno::EISDIR,
        FdKind::Framebuffer | FdKind::VirtualTerminal | FdKind::GpuRender(_) | FdKind::GpuAmd(_) | FdKind::GpuTravail(_) => -errno::EINVAL,
        #[cfg(feature = "banc-gpu-venus")]
        FdKind::GpuFence(_) => -errno::EINVAL,
        FdKind::InputKeyboard | FdKind::InputMouse => count as i64,
        FdKind::Pipe(shared, readable) => {
            if readable {
                return -errno::EBADF;
            }
            let non_bloquant = fd_flags(fd) & O_NONBLOCK != 0;
            // Ecriture courte au-dela de PIPE_BUF : on ecrit ce qui tient et on
            // le dit. C'est la semantique POSIX d'un tube presque plein, et
            // c'est elle qui donne sa contre-pression a l'appelant. Jusqu'a
            // PIPE_BUF, tout ou rien (BOUCHAUD_TUBE_ATOMIQUE_V1).
            //
            // La place se juge et l'ecriture se fait sous le MEME verrou : la
            // place relue hors verrou laissait deux ecrivains la prendre
            // ensemble, et une ecriture partielle laissait un autre ecrivain
            // se glisser entre ses deux moities (tube-atomicite-probe).
            let ecrits = match attends_place(
                || {
                    let mut state = shared.lock();
                    if state.readers == 0 {
                        return Capacite::Rompu;
                    }
                    let n = crate::kernel::fd::octets_admis(state.place(), data.len());
                    state.buffer.extend_from_slice(&data[..n]);
                    Capacite::Place(n)
                },
                non_bloquant,
            ) {
                Ok(ecrits) => ecrits,
                Err(erreur) => return erreur,
            };
            crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&shared));
            ecrits as i64
        }
        FdKind::EventFd(state) => {
            if count < 8 {
                return -errno::EINVAL;
            }
            let mut value = [0u8; 8];
            value.copy_from_slice(&data[..8]);
            let value = u64::from_le_bytes(value);
            // u64::MAX est reserve par l'ABI (valeur interdite en ecriture).
            if value == u64::MAX {
                return -errno::EINVAL;
            }
            state.lock().counter += value;
            crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&state));
            8
        }
        FdKind::TimerFd(_) | FdKind::Inotify(_) => -errno::EINVAL,
        FdKind::Socket(_) => {
            // Lot B7 (BOUCHAUD_RESEAU_SANS_BKL_V1) : SocketState et anneaux
            // reseau sous leurs verrous propres, dans `envoie_octets`.
            crate::kernel::abi::net::envoie_octets(fd, data, 0, 0, 0)
        }
        FdKind::SocketPair(_, outbox) => {
            let non_bloquant = fd_flags(fd) & O_NONBLOCK != 0;
            // Meme regle que le tube (BOUCHAUD_TUBE_ATOMIQUE_V1) : place jugee
            // et octets ecrits sous le meme verrou, tout ou rien jusqu'a
            // PIPE_BUF -- un message IPC court ne se coupe pas.
            let ecrits = match attends_place(
                || {
                    let mut canal = outbox.lock();
                    if canal.lecteurs == 0 {
                        return Capacite::Rompu;
                    }
                    let n = crate::kernel::fd::octets_admis(canal.place(), data.len());
                    canal.octets.extend_from_slice(&data[..n]);
                    Capacite::Place(n)
                },
                non_bloquant,
            ) {
                Ok(ecrits) => ecrits,
                Err(erreur) => return erreur,
            };
            let (reveille, natif) = {
                let canal = outbox.lock();
                (ecrits != 0 && canal.reveille_compositeur, ecrits != 0 && canal.reveille_natif)
            };
            crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&outbox));
            if natif {
                crate::kernel::native::activite::publie_depuis(crate::kernel::native::activite::Origine::Ecriture);
            }
            // BOUCHAUD_GUI_EVENT_DRIVEN_V1 : seul le canal client -> WM porte
            // ce drapeau. Un `write` de zero octet n'annonce rien.
            if reveille && ecrits != 0 {
                crate::kernel::sync::signale_interface(
                    crate::kernel::sync::SourceReveil::Client,
                );
            }
            ecrits as i64
        }
        FdKind::Epoll(_) => -errno::EINVAL,
    }
}

/// Vecteurs par appel, comme Linux (`UIO_MAXIOV`). Des vecteurs vides ne
/// coutent rien au programme : sans borne, il en faisait lire sans fin au noyau.
pub(super) const IOV_MAX: usize = 1024;

/// `readv` : lectures vectorisees (`struct iovec { void *base; size_t len; }`).
pub fn sys_readv(fd: i32, iov: u64, count: usize) -> i64 {
    if count > IOV_MAX {
        return -errno::EINVAL;
    }
    let mut total = 0i64;
    for index in 0..count {
        let base = match user_read_u64(iov.wrapping_add((index * 16) as u64)) {
            Some(value) => value,
            None => return -errno::EFAULT,
        };
        let len = match user_read_u64(iov.wrapping_add((index * 16) as u64).wrapping_add(8)) {
            Some(value) => value as usize,
            None => return -errno::EFAULT,
        };
        if len == 0 {
            continue;
        }
        // POINT SUR DE PREEMPTION.
        //
        // Un `readv`/`writev` de trente vecteurs est UN appel systeme, et le
        // noyau n'en avait qu'un seul point de preemption : son retour. Une
        // tache pouvait donc tenir son coeur pendant la totalite du transfert,
        // et c'est exactement ce que fait un navigateur qui vide ses tampons.
        //
        // `safe_point()` est auto-garde : il REFUSE de commuter si le gros
        // verrou est tenu, si une section critique de rang est ouverte, si la
        // preemption est desactivee, si les interruptions sont coupees ou si
        // l'on est en contexte d'interruption. L'appeler entre deux vecteurs ne
        // peut donc pas rendre la main au mauvais moment ; il ne peut que la
        // rendre a un moment ou elle etait deja rendable.
        let _ = crate::kernel::scheduler::preempt::safe_point();
        let result = sys_read(fd, base, len);
        if result < 0 {
            return if total > 0 { total } else { result };
        }
        total += result;
        if (result as usize) < len {
            break;
        }
    }
    total
}

/// Les vecteurs d'un `writev`, rassembles s'ils sont plusieurs et tiennent en
/// `PIPE_BUF` octets ; `None` sinon (chemin vecteur par vecteur).
fn rassemble_court(iov: u64, count: usize) -> Option<Result<Vec<u8>, i64>> {
    if !(2..=IOV_MAX).contains(&count) {
        return None;
    }
    let mut vecteurs = Vec::with_capacity(count);
    let mut total = 0usize;
    for index in 0..count {
        let base = user_read_u64(iov.wrapping_add((index * 16) as u64))?;
        let len = user_read_u64(iov.wrapping_add((index * 16) as u64).wrapping_add(8))? as usize;
        total = total.checked_add(len)?;
        if total > crate::kernel::fd::PIPE_BUF {
            return None;
        }
        vecteurs.push((base, len));
    }
    let mut data = Vec::with_capacity(total);
    for (base, len) in vecteurs {
        if len == 0 {
            continue;
        }
        match user_read(base, len) {
            Some(octets) => data.extend_from_slice(&octets),
            None => return Some(Err(-errno::EFAULT)),
        }
    }
    Some(Ok(data))
}

/// `writev` : le chemin qu'emprunte tout `printf` de musl.
pub fn sys_writev(fd: i32, iov: u64, count: usize) -> i64 {
    if count > IOV_MAX {
        return -errno::EINVAL;
    }
    // BOUCHAUD_TUBE_ATOMIQUE_V1 : un `writev` est UNE ecriture. Jusqu'a
    // PIPE_BUF octets en tout, ses vecteurs partent d'un seul `ecrit_octets` :
    // musl vide son tampon stdio par un `writev` a deux vecteurs, qu'un autre
    // ecrivain du meme tube coupait en deux.
    if let Some(rassemble) = rassemble_court(iov, count) {
        return match rassemble {
            Ok(data) => ecrit_octets(fd, &data),
            Err(erreur) => erreur,
        };
    }
    let mut total = 0i64;
    for index in 0..count {
        let base = match user_read_u64(iov.wrapping_add((index * 16) as u64)) {
            Some(value) => value,
            None => return -errno::EFAULT,
        };
        let len = match user_read_u64(iov.wrapping_add((index * 16) as u64).wrapping_add(8)) {
            Some(value) => value as usize,
            None => return -errno::EFAULT,
        };
        if len == 0 {
            continue;
        }
        // POINT SUR DE PREEMPTION.
        //
        // Un `readv`/`writev` de trente vecteurs est UN appel systeme, et le
        // noyau n'en avait qu'un seul point de preemption : son retour. Une
        // tache pouvait donc tenir son coeur pendant la totalite du transfert,
        // et c'est exactement ce que fait un navigateur qui vide ses tampons.
        //
        // `safe_point()` est auto-garde : il REFUSE de commuter si le gros
        // verrou est tenu, si une section critique de rang est ouverte, si la
        // preemption est desactivee, si les interruptions sont coupees ou si
        // l'on est en contexte d'interruption. L'appeler entre deux vecteurs ne
        // peut donc pas rendre la main au mauvais moment ; il ne peut que la
        // rendre a un moment ou elle etait deja rendable.
        let _ = crate::kernel::scheduler::preempt::safe_point();
        let result = sys_write(fd, base, len);
        if result < 0 {
            return if total > 0 { total } else { result };
        }
        total += result;
        // Ecriture courte : le canal est plein. Passer au vecteur suivant
        // laisserait un trou au milieu du flux — l'appelant croirait avoir
        // transmis une suite continue alors qu'il manquerait sa fin. On rend ce
        // qui est parti, et c'est a lui de reprendre a cet endroit.
        if (result as usize) < len {
            break;
        }
    }
    total
}

/// `sendfile`.
///
/// Copie jusqu'a `count` octets de `in_fd` vers `out_fd` sans passer par
/// l'espace utilisateur. Si `offset_ptr` n'est pas nul, la lecture commence a
/// `*offset_ptr`, la position de `in_fd` n'est PAS modifiee, et `*offset_ptr`
/// avance du nombre d'octets lus ; sinon la position du descripteur sert de
/// point de depart et avance.
///
/// Linux exige que `in_fd` designe quelque chose de projetable en memoire,
/// c'est-a-dire un fichier ordinaire, et rend EINVAL sinon. Bouchaud repond de
/// meme : un tube ou une socket en source rend EINVAL, pas un resultat partiel
/// qui laisserait croire a une copie.
///
/// L'appel manquait, et RequestServer s'en sert precisement pour servir une
/// reponse HTTP depuis son cache disque
/// (`Core::System::transfer_file_through_socket`). Au run 32474068384, au
/// SECOND demarrage -- celui ou le cache existe deja --, l'ENOSYS remontait
/// jusqu'au JavaScript sous la forme « RequestServer encountered an error
/// reading a cached HTTP response », et le test HTTPS echouait alors qu'il
/// avait reussi au demarrage precedent.
pub fn sys_sendfile(out_fd: i32, in_fd: i32, offset_ptr: u64, count: usize) -> i64 {
    if count == 0 {
        return 0;
    }
    let process = task::current_process();

    let (source, position_courante) = {
        let borrowed = process.files.lock();
        match borrowed.get(in_fd) {
            Some(desc) => (desc.kind.clone(), desc.position()),
            None => return -errno::EBADF,
        }
    };
    if process.files.lock().get(out_fd).is_none() {
        return -errno::EBADF;
    }

    // La source doit etre un fichier : c'est la regle de Linux, et la seule
    // qui permette de lire a un decalage sans consommer un flux.
    let node = match source {
        FdKind::File(node) => node,
        _ => return -errno::EINVAL,
    };

    let explicite = offset_ptr != 0;
    let depart = if explicite {
        match user_read_u64(offset_ptr) {
            Some(valeur) => valeur as usize,
            None => return -errno::EFAULT,
        }
    } else {
        position_courante
    };

    let total = backing::logical_len(node);
    if depart >= total {
        return 0;
    }
    let voulu = core::cmp::min(count, total - depart);
    // Ce qu'une projection partagee a ecrit, comme `read`.
    crate::kernel::partage::coherence_avant_lecture(node);

    // Par tranches : `count` vient de l'application et peut valoir la taille
    // entiere d'une reponse HTTP. Une seule allocation de cette taille dans le
    // tas noyau serait un cout inutile, et un refus d'allocation transformerait
    // une copie en panne.
    const TRANCHE: usize = 64 * 1024;
    let mut tampon = alloc::vec![0u8; core::cmp::min(voulu, TRANCHE)];
    let mut envoyes = 0usize;

    while envoyes < voulu {
        let bloc = core::cmp::min(TRANCHE, voulu - envoyes);
        let lus = backing::read_at(node, depart + envoyes, &mut tampon[..bloc]);
        if lus == 0 {
            break;
        }
        let ecrits = ecrit_octets(out_fd, &tampon[..lus]);
        if ecrits < 0 {
            // Rien n'est encore parti : l'erreur est celle de l'appel. Si en
            // revanche des octets ont deja ete transmis, c'est ce compte qui
            // fait foi -- un appelant doit pouvoir reprendre la ou il en est.
            if envoyes == 0 {
                return ecrits;
            }
            break;
        }
        envoyes += ecrits as usize;
        if (ecrits as usize) < lus {
            // Ecriture partielle : la destination est pleine.
            break;
        }
    }

    if explicite {
        if !user_write(offset_ptr, &((depart + envoyes) as u64).to_le_bytes()) {
            return -errno::EFAULT;
        }
    } else if let Some(desc) = process.files.lock().get_mut(in_fd) {
        desc.place_position(depart + envoyes);
    }

    envoyes as i64
}

/// `copy_file_range` (BOUCHAUD_COPY_FILE_RANGE_V1), par le chemin de `sendfile`.
/// Java et `cp` l'essaient a chaque fichier copie. Une position explicite en
/// destination rend EOPNOTSUPP, que Linux permet : l'appelant copie lui-meme.
pub fn sys_copy_file_range(entree: i32, pos_entree: u64, sortie: i32, pos_sortie: u64, count: usize, options: u64) -> i64 {
    // Une copie partielle est permise, l'appelant reprend : le processus reste
    // interruptible entre deux.
    const MAX: usize = 16 << 20;
    if options != 0 {
        return -errno::EINVAL;
    }
    let process = task::current_process();
    let decrit = |fd: i32| process.files.lock().get(fd).map(|d| (d.kind.clone(), d.position(), d.flags));
    let (Some((source, lue, mode_e)), Some((cible, ecrite, mode_s))) = (decrit(entree), decrit(sortie)) else {
        return -errno::EBADF;
    };
    let (source, cible) = match (source, cible) {
        (FdKind::File(s), FdKind::File(c)) => (s, c),
        (FdKind::Dir(_) | FdKind::DossierMonte(_), _) | (_, FdKind::Dir(_) | FdKind::DossierMonte(_)) => return -errno::EISDIR,
        _ => return -errno::EINVAL,
    };
    if mode_e & 3 == 1 || mode_s & 3 == 0 || mode_s & O_APPEND != 0 {
        return -errno::EBADF;
    }
    if pos_sortie != 0 {
        return -errno::ENOTSUP;
    }
    let count = count.min(MAX);
    if source == cible {
        let de = if pos_entree != 0 {
            match user_read_u64(pos_entree) {
                Some(v) => v as usize,
                None => return -errno::EFAULT,
            }
        } else {
            lue
        };
        if de < ecrite.saturating_add(count) && ecrite < de.saturating_add(count) {
            return -errno::EINVAL;
        }
    }
    sys_sendfile(sortie, entree, pos_entree, count)
}

/// `pread64`.
// BOUCHAUD_PREAD_POSITIONNE_V1
//
// `pread`/`pwrite` deplacaient TEMPORAIREMENT le decalage partage du
// descripteur : sauver, poser, `read`/`write`, restaurer. C'est faux des qu'un
// second fil touche le meme descripteur -- un `read` concurrent (hors gros
// verrou depuis c1) lisait au decalage emprunte, deux `pread` paralleles
// s'ecrasaient mutuellement. POSIX : `pread`/`pwrite` ne modifient PAS le
// decalage du fichier. Ils lisent/ecrivent donc ici a la position demandee,
// sans jamais y toucher. Tube et socket : ESPIPE.
pub fn sys_pread(fd: i32, buffer: u64, count: usize, offset: i64) -> i64 {
    if offset < 0 {
        return -errno::EINVAL;
    }
    let offset = offset as usize;
    let process = task::current_process();
    let kind = match process.files.lock().get(fd) {
        Some(desc) => desc.kind.clone(),
        None => return -errno::EBADF,
    };
    match kind {
        FdKind::File(node) => {
            let total = backing::logical_len(node);
            if offset >= total || count == 0 {
                return 0;
            }
            let wanted = core::cmp::min(count, total - offset);
            match lit_fichier_par_tranches(node, offset, buffer, wanted) {
                Ok(got) => got as i64,
                Err(code) => code,
            }
        }
        FdKind::Instantane(ref contenu) => {
            if offset >= contenu.len() {
                return 0;
            }
            let fin = core::cmp::min(contenu.len(), offset.saturating_add(count));
            if !user_write(buffer, &contenu[offset..fin]) {
                return -errno::EFAULT;
            }
            (fin - offset) as i64
        }
        FdKind::Dir(_) | FdKind::DossierMonte(_) => -errno::EISDIR,
        FdKind::Pty(..) | FdKind::Pipe(..) | FdKind::Socket(_) | FdKind::SocketPair(..) => -errno::ESPIPE,
        // Peripheriques sans position (null, zero, random...) : le decalage
        // n'a pas de sens, la lecture est la lecture ordinaire.
        _ => sys_read(fd, buffer, count),
    }
}

pub fn sys_pwrite(fd: i32, buffer: u64, count: usize, offset: i64) -> i64 {
    if offset < 0 {
        return -errno::EINVAL;
    }
    let offset = offset as usize;
    let process = task::current_process();
    let kind = match process.files.lock().get(fd) {
        Some(desc) if fichier_en_lecture_seule(desc) => return -errno::EBADF,
        Some(desc) => desc.kind.clone(),
        None => return -errno::EBADF,
    };
    match kind {
        FdKind::File(node) => {
            if !crate::fs::atelier::rend_modifiable(node) {
                return -errno::EROFS;
            }
            // BOUCHAUD_MEMFD_CREUX_ATOMIQUE_V1 : le mode creux se juge SOUS le
            // verrou des ecritures creuses. Juge avant, il pouvait changer
            // entre le test et la prise (troncature a zero, puis ecriture
            // ordinaire) : l'ecriture creuse en retard aurait alors republie
            // une taille logique qui masque les octets ecrits entre-temps.
            // Un petit fichier nomme ne prend pas ce verrou global.
            let Some(fin) = offset.checked_add(count) else { return -errno::EFBIG };
            let voulu = {
                let fs = ramfs::fs();
                fs.est_anonyme(node) || fs.nodes[node].creux != 0 || doit_grossir(&fs, node, fin)
            };
            let ecriture = if voulu { Some(ECRITURES_CREUX.lock()) } else { None };
            // Rejuge sous le verrou : un autre ecrivain a pu s'en charger.
            let grossir = ecriture.is_some() && fin <= ramfs::MAX_CREUX && doit_grossir(&ramfs::fs(), node, fin);
            if grossir && crate::kernel::partage::grossit(node).is_none() {
                return -errno::ENOSPC;
            }
            if ecriture.is_some() && crate::kernel::partage::est_creux(node) {
                let _ecriture = ecriture;
                let mut ecrits = 0usize;
                while ecrits < count {
                    let n = (count - ecrits).min(TRANCHE_COPIE);
                    let r = match user_read(buffer.wrapping_add(ecrits as u64), n) {
                        Some(data) => ecrit_memfd_creux(node, offset.saturating_add(ecrits), &data),
                        None => -errno::EFAULT,
                    };
                    if r <= 0 {
                        return if ecrits > 0 { ecrits as i64 } else { r };
                    }
                    ecrits += r as usize;
                }
                return ecrits as i64;
            }
            // Garde jusqu'au bout pour un memfd : rendu ici, un `ftruncate`
            // pouvait le rendre creux avant l'ecriture ordinaire, dont les
            // octets seraient alors invisibles.
            let _ecriture = ecriture;
            let data = match user_read(buffer, count) {
                Some(data) => data,
                None => return -errno::EFAULT,
            };
            // Meme discipline que `write` : la table des descripteurs est deja
            // rendue ; tout se fait sous une seule prise de `fs()`.
            let mut fs = ramfs::fs();
            if fs.nodes[node].creux != 0 {
                // Devenu gros pendant la copie : reprendre par l'autre chemin.
                drop(fs);
                drop(_ecriture);
                return sys_pwrite(fd, buffer, count, offset as i64);
            }
            let content = &mut fs.nodes[node].content;
            let end = offset.saturating_add(data.len());
            if end > ramfs::MAX_FILE_SIZE {
                return -errno::EFBIG;
            }
            if !agrandit(content, end) {
                return -errno::ENOSPC;
            }
            content[offset..end].copy_from_slice(&data);
            fs.touche(node); // BOUCHAUD_MTIME_STABLE_V1
            drop(fs);
            crate::kernel::partage::coherence_apres_ecriture(node, offset, &data);
            data.len() as i64
        }
        FdKind::Dir(_) | FdKind::DossierMonte(_) => -errno::EISDIR,
        FdKind::Pty(..) | FdKind::Pipe(..) | FdKind::Socket(_) | FdKind::SocketPair(..) => -errno::ESPIPE,
        _ => sys_write(fd, buffer, count),
    }
}

// --- Ouverture / fermeture ---------------------------------------------------

/// `openat` (et `open`, avec `AT_FDCWD`).
/// `memfd_create` : un fichier anonyme en memoire.
///
/// Sans nom dans l'arborescence, mais mappable en `MAP_SHARED` — et c'est tout
/// l'interet. Un moteur web multi-processus s'en sert pour ses tampons
/// d'image : le processus qui dessine et celui qui compose voient la meme
/// memoire physique, sans copie. Le nœud etant anonyme, il disparait quand le
/// dernier descripteur se ferme.
pub fn sys_memfd_create(nom_addr: u64, _flags: u32) -> i64 {
    let nom = match super::user_string(nom_addr) {
        Some(nom) => nom,
        None => return -errno::EFAULT,
    };
    let idx = match crate::fs::ramfs::fs().cree_anonyme(&nom) {
        Ok(idx) => idx,
        Err(_) => return -errno::ENFILE,
    };
    {
        // SECURITY_OWNER_MEMFD
        let (owner_uid, owner_gid) =
            crate::kernel::security::policy::filesystem_owner();
        let mut fs = crate::fs::ramfs::fs();
        fs.nodes[idx].uid = owner_uid;
        fs.nodes[idx].gid = owner_gid;
    }
    let process = task::current_process();
    // `MFD_CLOEXEC` vaut 1 : c'est le seul drapeau que les appelants posent en
    // pratique, et le respecter evite qu'un tampon fuie dans un `execve`.
    let mut desc = FileDesc::fichier_partage_inscriptible(idx);
    desc.cloexec = _flags & 1 != 0;
    let fd = process.files.installe(desc);
    fd as i64
}

/// Traduit l'echec d'une creation de nœud en numero d'erreur POSIX.
///
/// Ces echecs rendaient tous ENOSPC. Un nom trop long se presentait donc a
/// l'application comme un disque plein, ce qui envoie chercher la cause a
/// l'oppose de la verite : au run 32427953935, chaque telechargement de
/// Ladybird echouait sur un nom de 67 octets et le journal annoncait ENOSPC
/// sur un disque de 1166 Mio dont 4 % des inodes seulement etaient pris. La
/// couche WASI faisait deja cette distinction ; l'ABI native, non.
fn errno_creation(raison: &'static str) -> i64 {
    match raison {
        "invalid name" => errno::ENAMETOOLONG,
        "no free inode" => errno::ENOSPC,
        "parent not a directory" => errno::ENOTDIR,
        "already exists" => errno::EEXIST,
        _ => errno::ENOSPC,
    }
}

pub fn sys_openat(dirfd: i32, path_addr: u64, flags: u32, mode: u32) -> i64 {
    let raw_path = match crate::kernel::abi::resolve_user_path(path_addr) {
        Some(path) => path,
        None => return -errno::EFAULT,
    };
    let suit = crate::kernel::security::filesystem::open_suit(flags);
    let path = match absolute_at(dirfd, raw_path.as_str(), suit) {
        Ok(path) => path,
        Err(code) => return code,
    };
    if let Err(code) = security_recheck_open(path.as_str(), flags) {
        return code;
    }
    // BOUCHAUD_PROC_EXE_SUIVI_V1 : `/proc/<pid>/exe` et `/cwd` sont des liens.
    // Un executable qui porte ses donnees (Bun, donc Claude Code) se relit
    // ainsi ; un pseudo-fichier vide lui faisait croire qu'il etait tronque.
    // Les droits valent pour le lien ET pour sa cible.
    let path = match crate::kernel::fd::lien_proc(&path) {
        Some(cible) => {
            if let Err(code) = security_recheck_open(cible.as_str(), flags) {
                return code;
            }
            cible
        }
        None => path,
    };

    let process = task::current_process();

    // BOUCHAUD_DESCRIPTEUR_PAR_CHEMIN_V1 : `/dev/fd/N`, `/dev/stdin`...
    // dupliquent le descripteur N. `/dev/stdin` ouvrait la CONSOLE : un
    // `cat /dev/stdin` au bout d'un tube lisait le clavier, et `diff <(...)`
    // de bash echouait sur `/dev/fd/63` introuvable. Sans descripteur N, les
    // trois noms standard gardent la console ; `/dev/fd/N` rend ENOENT.
    if let Some(numero) = crate::fs::vfs::descripteur_designe(&path) {
        let ouvert = process.files.lock().get(numero).cloned();
        match ouvert {
            Some(mut copie) => {
                if flags & O_DIRECTORY != 0 && !matches!(copie.kind, FdKind::Dir(_) | FdKind::DossierMonte(_)) {
                    return -errno::ENOTDIR;
                }
                copie.cloexec = flags & O_CLOEXEC != 0;
                return process.files.installe(copie) as i64;
            }
            None if !path.starts_with("/dev/std") => return -errno::ENOENT,
            None => {}
        }
    }

    if let Some(resultat) = super::pty::ouvre(&path) {
        if flags & O_ACCMODE != O_RDWR { return -errno::EACCES; }
        if flags & O_DIRECTORY != 0 { return -errno::ENOTDIR; }
        let kind = match resultat {
            Ok(k) => k,
            Err(e) => return e,
        };
        let mut desc = FileDesc::new(kind);
        desc.flags = flags;
        desc.cloexec = flags & O_CLOEXEC != 0;
        let fd = process.files.installe(desc);
        return fd as i64;
    }

    // Peripheriques synthetiques d'abord : ils n'existent pas dans le RAMFS.
    if let Some(kind) = device_for_path(&path) {
        // Ouvrir le framebuffer, c'est demander un ecran : on bascule la carte
        // en mode graphique lineaire si ce n'est pas deja fait. Sans cela,
        // `mmap` renverrait des pages valides mais invisibles (la carte serait
        // restee en mode texte).
        // Un ecran virtuel ne demande rien au materiel : la carte est deja
        // programmee par le gestionnaire de fenetres, qui la garde. Appeler
        // `enter()` ici reinitialiserait BGA et le double-tampon du bureau au
        // beau milieu d'une session — c'est-a-dire ferait clignoter l'ecran
        // chaque fois qu'une application s'ouvre.
        // Test et bascule sous le verrou propre de l'affichage
        // (BOUCHAUD_AFFICHAGE_BASCULE_V1) : plus de gros verrou ici.
        if matches!(kind, FdKind::Framebuffer) && ecran_virtuel().is_none() {
            crate::drivers::gfx::entre_si_inactif();
        }
        // Un client du gestionnaire de fenetres ne lit pas les entrees : c'est
        // le bureau qui possede le clavier et la souris, et qui lui transmet ce
        // qui le concerne, converti dans le repere de sa fenetre.
        //
        // Le refus est ici, dans le noyau, et non dans la configuration du
        // client. Les deux consommateurs puisent dans la *meme* file de
        // scancodes : les laisser coexister ne partagerait pas les touches, il
        // en perdrait une sur deux de chaque cote. C'est le genre de defaut qui
        // se diagnostique en une heure et se reproduit a chaque nouveau client
        // — a moins que le systeme ne le rende impossible.
        if matches!(kind, FdKind::InputKeyboard | FdKind::InputMouse) && ecran_virtuel().is_some() {
            return -errno::EACCES;
        }
        // De meme pour la souris : son IRQ n'est armee qu'a l'entree du bureau.
        // Sans cela, /dev/input/event1 resterait muet. On prend ensuite un
        // instantane de son etat pour que la premiere lecture parte de zero.
        if matches!(kind, FdKind::InputMouse) {
            // Armement sous le verrou propre du pilote
            // (BOUCHAUD_SOURIS_ARMEMENT_V1) ; `sync_mouse` ecrit sous
            // ETAT_SOURIS.
            crate::drivers::mouse::init();
            input::sync_mouse();
        }
        let mut desc = FileDesc::new(kind);
        desc.flags = flags;
        desc.cloexec = flags & O_CLOEXEC != 0;
        let fd = process.files.installe(desc);
        return fd as i64;
    }

    let existing = resolve(&path);
    let node = match existing {
        Some(node) => {
            if flags & (O_CREAT | O_EXCL) == (O_CREAT | O_EXCL) {
                return -errno::EEXIST;
            }
            node
        }
        None => {
            if flags & O_CREAT == 0 {
                return -errno::ENOENT;
            }
            let (cwd, umask) = {
                let metadata = process.metadata.lock();
                (metadata.cwd, metadata.umask)
            };
            let mut fs = ramfs::fs();
            let (parent, name) = match fs.resolve_parent_name(&path, cwd) {
                Some(value) => value,
                None => return -errno::ENOENT,
            };
            // BOUCHAUD_VFS_UNE_SEULE_PRISE_V1 : un autre `open(O_CREAT)` a pu
            // creer le nom depuis la resolution ci-dessus, faite sous une autre
            // prise. On le revoit ICI, sous la prise qui cree : sans cela le
            // second ouvreur recevait EEXIST au lieu du fichier.
            if let Some(deja) = fs.find_child(parent, name) {
                if flags & O_EXCL != 0 {
                    return -errno::EEXIST;
                }
                deja
            } else {
            match fs.touch_at(parent, name) {
                Ok(node) => {
                    // SECURITY_OWNER_OPEN
                    let (owner_uid, owner_gid) =
                        crate::kernel::security::policy::filesystem_owner();
                    fs.nodes[node].mode = (mode & 0o777) as u16 & !umask;
                    fs.nodes[node].uid = owner_uid;
                    fs.nodes[node].gid = owner_gid;
                    node
                }
                Err(raison) => return -errno_creation(raison),
            }
            }
        }
    };

    // BOUCHAUD_SUPPRIME_OUVERT_V1 : tenir le nœud, PUIS verifier qu'il porte
    // toujours ce nom. Supprime entre la resolution et ici, son numero a pu
    // aller a un autre fichier -- que O_TRUNC viderait. L'attente d'une
    // eviction (`ouvre`) interdit de prendre la reference sous `fs()`.
    let _reference = crate::kernel::partage::reference(node);
    if matches!(flags & O_ACCMODE, O_WRONLY | O_RDWR) || flags & O_TRUNC != 0 {
        // Un refus (fichier du systeme) se dit plus bas, dans l'ordre de Linux.
        let _ = crate::fs::atelier::rend_modifiable(node);
    }

    // `Vfs` se rend avant de prendre `FdTable` : l'ordre des rangs va de la
    // table des descripteurs vers le systeme de fichiers, et `insert` ci-dessous
    // prend la premiere. Tout ce que le noeud doit fournir est donc lu ici, et
    // le garde meurt avec ce bloc.
    let (is_dir, longueur, tronque) = {
        let mut fs = ramfs::fs();
        match fs.resolve(&path, 0) {
            Some(n) if n == node => {}
            Some(_) => {
                drop(fs);
                return sys_openat(dirfd, path_addr, flags, mode);
            }
            None => return -errno::ENOENT,
        }
        // `O_NOFOLLOW`, ou un lien pose depuis la resolution du chemin.
        if fs.nodes[node].kind == NodeKind::Lien {
            return -errno::ELOOP;
        }
        // Une socket se joint par `connect`, elle ne s'ouvre pas.
        if fs.nodes[node].kind == NodeKind::Prise {
            return -errno::ENXIO;
        }
        let is_dir = fs.nodes[node].kind == NodeKind::Dir;
        if flags & O_DIRECTORY != 0 && !is_dir {
            return -errno::ENOTDIR;
        }
        let access = flags & O_ACCMODE;
        if is_dir && (access == O_WRONLY || access == O_RDWR) {
            return -errno::EISDIR;
        }
        if !is_dir
            && backing::is_disk_backed(node)
            && (access == O_WRONLY || access == O_RDWR || flags & O_TRUNC != 0)
        {
            return -errno::EROFS;
        }
        let tronque = flags & O_TRUNC != 0 && !is_dir;
        let gros = fs.nodes[node].creux != 0;
        if tronque && !gros {
            fs.nodes[node].content.clear();
            fs.touche(node); // BOUCHAUD_MTIME_STABLE_V1
        }
        (is_dir, if tronque { 0 } else { fs.nodes[node].taille_logique() }, tronque && gros)
    };
    if tronque {
        let code = retaille(node, 0);
        if code < 0 {
            return code;
        }
    }

    let mut desc = FileDesc::new(if is_dir {
        FdKind::Dir(node)
    } else {
        FdKind::File(node)
    });
    desc.flags = flags;
    desc.cloexec = flags & O_CLOEXEC != 0;
    if flags & O_APPEND != 0 {
        desc.place_position(backing::disk_len(node).unwrap_or(longueur));
    }
    let fd = process.files.installe(desc);
    fd as i64
}

/// `close`.
pub fn sys_close(fd: i32) -> i64 {
    let process = task::current_process();

    // POSIX : fermer n'importe quel descripteur d'un processus sur un fichier
    // relache TOUS les verrous d'enregistrement de ce processus sur ce fichier,
    // meme s'il lui en reste d'autres ouverts dessus. SQLite compte dessus pour
    // rendre la base a la fermeture ; sans cela un verrou survit au `close` et
    // la reouverture suivante se croit bloquee par un fantome.
    let verrouille = {
        let borrowed = process.files.lock();
        match borrowed.get(fd) {
            Some(desc) => match desc.kind {
                FdKind::File(node) => Some((node, process.pid)),
                _ => None,
            },
            None => None,
        }
    };

    let (closed, change) = {
        let mut files = process.files.lock();
        let change = files.get(fd).is_some_and(|d| d.kind.a_une_disponibilite());
        (files.close(fd), change)
    };
    if let Some((node, pid)) = verrouille {
        verrous::libere_fichier(node, pid);
        // `flock` appartient sous Linux a la description de fichier ouverte,
        // et ne tombe qu'a la fermeture de sa DERNIERE copie. Bouchaud le
        // rattache au processus, comme `fcntl` : il tombe des le premier
        // `close` sur ce fichier. Plus tot que Linux, jamais plus tard --
        // aucun verrou fantome.
        verrous::libere_fichier(verrous::cle_flock(node), pid);
    }
    if closed {
        // EOF/HUP et place d'un canal peuvent changer a la disparition de la
        // derniere extremite. Le FileTable lock est deja relache ici.
        if change { crate::kernel::fd::notify_readiness(); }
        0
    } else {
        -errno::EBADF
    }
}

/// `lseek`.
pub fn sys_lseek(fd: i32, offset: i64, whence: u32) -> i64 {
    const SEEK_SET: u32 = 0;
    const SEEK_CUR: u32 = 1;
    const SEEK_END: u32 = 2;
    let process = task::current_process();
    let mut borrowed = process.files.lock();
    let desc = match borrowed.get_mut(fd) {
        Some(desc) => desc,
        None => return -errno::EBADF,
    };
    let size = match desc.kind {
        FdKind::File(node) => backing::logical_len(node) as i64,
        FdKind::Dir(_) => 0,
        FdKind::Instantane(ref contenu) => contenu.len() as i64,
        FdKind::Console | FdKind::Pty(..) | FdKind::Pipe(_, _) => return -errno::ESPIPE,
        _ => 0,
    };
    let base = match whence {
        SEEK_SET => 0,
        SEEK_CUR => desc.position() as i64,
        SEEK_END => size,
        _ => return -errno::EINVAL,
    };
    let target = base + offset;
    if target < 0 {
        return -errno::EINVAL;
    }
    desc.place_position(target as usize);
    target
}

/// `dup`.
pub fn sys_dup(fd: i32) -> i64 {
    let process = task::current_process();
    let ouvert = process.files.lock().get(fd).cloned();
    let Some(mut desc) = ouvert else { return -errno::EBADF };
    // P17_POSIX_DUP_CLOEXEC
    // dup() cree un NOUVEAU descripteur : FD_CLOEXEC n'est pas copie.
    desc.cloexec = false;
    process.files.installe(desc) as i64
}

/// `dup2`.
pub fn sys_dup2(old: i32, new: i32) -> i64 {
    if new < 0 {
        return -errno::EBADF;
    }

    let process = task::current_process();
    let mut borrowed = process.files.lock();

    if old == new {
        return if borrowed.get(old).is_some() { new as i64 } else { -errno::EBADF };
    }

    let mut desc = match borrowed.get(old) {
        Some(desc) => desc.clone(),
        None => return -errno::EBADF,
    };
    if new as usize >= borrowed.limites().0 {
        drop(borrowed);
        crate::kernel::fd::ferme_hors_verrou([desc]);
        return -errno::EBADF;
    }
    desc.cloexec = false;
    let ancien = borrowed.set(new as usize, desc);
    drop(borrowed);
    // BOUCHAUD_EOF_HORS_CLOSE_V1 : `new` etait peut-etre la derniere
    // extremite d'un tube.
    crate::kernel::fd::ferme_hors_verrou(ancien);
    new as i64
}

/// `dup3`.
pub fn sys_dup3(old: i32, new: i32, flags: u32) -> i64 {
    if new < 0 {
        return -errno::EBADF;
    }
    if old == new {
        return -errno::EINVAL;
    }
    if flags & !O_CLOEXEC != 0 {
        return -errno::EINVAL;
    }

    let process = task::current_process();
    let mut borrowed = process.files.lock();
    let mut desc = match borrowed.get(old) {
        Some(desc) => desc.clone(),
        None => return -errno::EBADF,
    };
    if new as usize >= borrowed.limites().0 {
        drop(borrowed);
        crate::kernel::fd::ferme_hors_verrou([desc]);
        return -errno::EBADF;
    }
    desc.cloexec = flags & O_CLOEXEC != 0;
    let ancien = borrowed.set(new as usize, desc);
    drop(borrowed);
    crate::kernel::fd::ferme_hors_verrou(ancien); // BOUCHAUD_EOF_HORS_CLOSE_V1
    new as i64
}

/// `pipe` / `pipe2`.
pub fn sys_pipe(addr: u64, flags: u32) -> i64 {
    let shared = crate::kernel::fd::new_pipe();
    let process = task::current_process();
    let mut read_end = FileDesc::new(FdKind::Pipe(shared.clone(), true));
    let mut write_end = FileDesc::new(FdKind::Pipe(shared, false));
    read_end.flags = flags;
    write_end.flags = flags;
    read_end.cloexec = flags & O_CLOEXEC != 0;
    write_end.cloexec = flags & O_CLOEXEC != 0;
    let (read_fd, write_fd) = match process.files.installe_paire(read_end, write_end) {
        Ok(paire) => paire,
        Err(code) => return code,
    };
    if !user_write(addr, &read_fd.to_le_bytes()) || !user_write(addr.wrapping_add(4), &write_fd.to_le_bytes()) {
        return -errno::EFAULT;
    }
    0
}

/// `fcntl`.
pub fn sys_fcntl(fd: i32, command: u32, arg: u64) -> i64 {
    const F_DUPFD: u32 = 0;
    const F_GETFD: u32 = 1;
    const F_SETFD: u32 = 2;
    const F_GETFL: u32 = 3;
    const F_SETFL: u32 = 4;
    const F_GETLK: u32 = 5;
    const F_SETLK: u32 = 6;
    const F_SETLKW: u32 = 7;
    const F_DUPFD_CLOEXEC: u32 = 1030;
    const FD_CLOEXEC: u64 = 1;

    // Les verrous d'enregistrement prennent leur propre chemin : ils lisent et
    // reecrivent une structure utilisateur, et `F_SETLKW` attend, ce qu'on ne
    // ne peut pas faire en tenant le verrou de la table du processus.
    if command == F_GETLK || command == F_SETLK || command == F_SETLKW {
        return fcntl_verrou(fd, command, arg);
    }

    let process = task::current_process();
    let mut borrowed = process.files.lock();
    match command {
        F_DUPFD | F_DUPFD_CLOEXEC => {
            let mut desc = match borrowed.get(fd) {
                Some(desc) => desc.clone(),
                None => return -errno::EBADF,
            };
            desc.cloexec = command == F_DUPFD_CLOEXEC;
            let hors_limite = arg >= borrowed.limites().0 as u64;
            let refuse = match borrowed.insert_at_least(desc, arg as usize) {
                Ok(fd) => return fd as i64,
                Err(desc) => desc,
            };
            drop(borrowed);
            crate::kernel::fd::ferme_hors_verrou([refuse]);
            if hors_limite { -errno::EINVAL } else { -errno::EMFILE }
        }
        F_GETFD => match borrowed.get(fd) {
            Some(desc) => {
                if desc.cloexec {
                    FD_CLOEXEC as i64
                } else {
                    0
                }
            }
            None => -errno::EBADF,
        },
        F_SETFD => match borrowed.get_mut(fd) {
            Some(desc) => {
                desc.cloexec = arg & FD_CLOEXEC != 0;
                0
            }
            None => -errno::EBADF,
        },
        F_GETFL => match borrowed.get(fd) {
            // Le mode d'acces (O_ACCMODE) fait partie de la reponse sous Linux. libuv
            // (Node) lit O_RDONLY sur un terminal et en conclut que le flux n'est pas
            // inscriptible : toute ecriture rendait EPIPE.
            Some(desc) => {
                let acces: u32 = match &desc.kind {
                    FdKind::Console | FdKind::Pty(..) => 2,
                    FdKind::Socket(_) | FdKind::SocketPair(_, _) => 2,
                    FdKind::Pipe(_, true) => 0,
                    FdKind::Pipe(_, false) => 1,
                    FdKind::File(_) => desc.flags & 3,
                    _ => 0,
                };
                ((desc.flags & !3) | acces) as i64
            }
            None => -errno::EBADF,
        },
        F_SETFL => match borrowed.get_mut(fd) {
            Some(desc) => {
                // Le mode d'acces est fixe a l'ouverture : Linux l'ignore ici.
                desc.flags = (desc.flags & 3) | (arg as u32 & !3);
                0
            }
            None => -errno::EBADF,
        },
        // Une commande qu'on ne sait pas honorer doit le dire. Repondre « 0 »
        // a tout faisait croire a chaque appelant que sa demande avait ete
        // prise en compte -- c'est ainsi que les verrous d'enregistrement
        // semblaient fonctionner alors que rien n'etait pose.
        _ => -errno::EINVAL,
    }
}

/// `struct flock` de l'ABI Linux x86-64, 32 octets :
///
/// ```text
/// 0   i16  l_type      F_RDLCK / F_WRLCK / F_UNLCK
/// 2   i16  l_whence    SEEK_SET / SEEK_CUR / SEEK_END
/// 4        (bourrage d'alignement pour l_start)
/// 8   i64  l_start
/// 16  i64  l_len       0 = jusqu'a la fin du fichier
/// 24  i32  l_pid       rempli par F_GETLK
/// 28       (bourrage de fin)
/// ```
const TAILLE_FLOCK: usize = 32;

/// `fcntl(F_GETLK/F_SETLK/F_SETLKW)` : verrous d'enregistrement POSIX.
///
/// Voir `crate::kernel::abi::verrous` pour le modele et pour ce dont SQLite
/// depend exactement.
fn fcntl_verrou(fd: i32, command: u32, arg: u64) -> i64 {
    const F_GETLK: u32 = 5;
    const F_SETLKW: u32 = 7;
    const SEEK_SET: i16 = 0;
    const SEEK_CUR: i16 = 1;
    const SEEK_END: i16 = 2;

    let brut = match user_read(arg, TAILLE_FLOCK) {
        Some(octets) => octets,
        None => return -errno::EFAULT,
    };
    let genre = i16::from_le_bytes([brut[0], brut[1]]);
    let origine = i16::from_le_bytes([brut[2], brut[3]]);
    let depart = i64::from_le_bytes(brut[8..16].try_into().unwrap());
    let longueur = i64::from_le_bytes(brut[16..24].try_into().unwrap());

    if genre != verrous::F_RDLCK && genre != verrous::F_WRLCK && genre != verrous::F_UNLCK {
        return -errno::EINVAL;
    }

    // Identite du fichier et contexte necessaires a la resolution de l_whence.
    let process = task::current_process();
    let (noeud, position, taille, pid) = {
        let borrowed = process.files.lock();
        let desc = match borrowed.get(fd) {
            Some(desc) => desc,
            None => return -errno::EBADF,
        };
        let noeud = match desc.kind {
            FdKind::File(node) => node,
            // POSIX : les verrous d'enregistrement ne valent que pour les
            // fichiers ordinaires. Un tube ou un socket doit recevoir EINVAL,
            // pas un acquiescement muet.
            _ => return -errno::EINVAL,
        };
        (
            noeud,
            desc.position() as i64,
            backing::logical_len(noeud) as i64,
            process.pid,
        )
    };

    let base = match origine {
        SEEK_SET => 0,
        SEEK_CUR => position,
        SEEK_END => taille,
        _ => return -errno::EINVAL,
    };

    // Une longueur negative decrit la plage qui PRECEDE l_start (POSIX.1-2001).
    let (debut_signe, longueur_absolue) = if longueur < 0 {
        (base + depart + longueur, -longueur)
    } else {
        (base + depart, longueur)
    };
    if debut_signe < 0 {
        return -errno::EINVAL;
    }
    let debut = debut_signe as u64;
    let longueur_absolue = longueur_absolue as u64;

    if command == F_GETLK {
        let mut sortie = brut.clone();
        match verrous::interroge(noeud, pid, genre, debut, longueur_absolue) {
            Some((genre_bloquant, debut_bloquant, longueur_bloquante, pid_bloquant)) => {
                sortie[0..2].copy_from_slice(&genre_bloquant.to_le_bytes());
                sortie[2..4].copy_from_slice(&SEEK_SET.to_le_bytes());
                sortie[8..16].copy_from_slice(&(debut_bloquant as i64).to_le_bytes());
                sortie[16..24].copy_from_slice(&(longueur_bloquante as i64).to_le_bytes());
                sortie[24..28].copy_from_slice(&(pid_bloquant as i32).to_le_bytes());
            }
            None => {
                // Rien ne bloque : c'est CETTE ecriture que SQLite lit pour
                // decider qu'il peut avancer.
                sortie[0..2].copy_from_slice(&verrous::F_UNLCK.to_le_bytes());
            }
        }
        if !user_write(arg, &sortie) {
            return -errno::EFAULT;
        }
        return 0;
    }

    // F_SETLK / F_SETLKW.
    //
    // `F_SETLKW` attend que la plage se libere. Bouchaud n'a pas de file
    // d'attente par verrou ; on rend la main a l'ordonnanceur, comme le fait
    // deja une lecture bloquante sur un tube. La patience est bornee : un
    // interblocage franc doit se voir en EDEADLK, pas figer le systeme.
    let patience = 5 * crate::kernel::timer::TICKS_PER_SECOND;
    let depart_attente = crate::kernel::timer::ticks();
    loop {
        match verrous::pose(noeud, pid, genre, debut, longueur_absolue) {
            verrous::Pose::Accorde => return 0,
            verrous::Pose::Occupe => {
                if command != F_SETLKW {
                    return -errno::EAGAIN;
                }
                if crate::kernel::timer::ticks().saturating_sub(depart_attente) > patience {
                    return -errno::EDEADLK;
                }
                // BOUCHAUD_SMP_BLOCKING_IO_FIX_V1: une attente bloquante doit
                // marquer la tache Blocked afin que schedule() libere le BKL global
                // pendant que le producteur/consommateur progresse sur un autre CPU.
                task::attends_un_tick();
            }
        }
    }
}

/// `flock(fd, operation)` -- BOUCHAUD_FLOCK_V1.
///
/// Verrou consultatif sur le fichier entier : partage (`LOCK_SH`) ou exclusif
/// (`LOCK_EX`), `LOCK_NB` pour ne pas attendre. HotSpot l'utilise sur ses
/// fichiers de performance ; un lanceur de jeu, sur ses fichiers d'instance.
/// Sans attente bornee, comme Linux : un processus tue sort de l'attente par
/// la preemption.
pub fn sys_flock(fd: i32, operation: u32) -> i64 {
    const LOCK_SH: u32 = 1;
    const LOCK_EX: u32 = 2;
    const LOCK_NB: u32 = 4;
    const LOCK_UN: u32 = 8;

    let genre = match operation & !LOCK_NB {
        LOCK_SH => verrous::F_RDLCK,
        LOCK_EX => verrous::F_WRLCK,
        LOCK_UN => verrous::F_UNLCK,
        _ => return -errno::EINVAL,
    };
    let process = task::current_process();
    let noeud = match process.files.lock().get(fd).map(|desc| desc.kind.clone()) {
        Some(FdKind::File(node)) | Some(FdKind::Dir(node)) => node,
        Some(_) => return -errno::EINVAL,
        None => return -errno::EBADF,
    };
    let cle = verrous::cle_flock(noeud);
    // Une CONVERSION (partage <-> exclusif) retire d'abord le verrou tenu,
    // comme Linux (`flock_lock_inode`) : elle n'est pas atomique. Sinon deux
    // processus qui tiennent LOCK_SH et demandent LOCK_EX s'attendraient
    // l'un l'autre pour toujours (revue #341). Meme avec LOCK_NB, l'ancien
    // verrou est perdu si le nouveau est refuse -- c'est aussi Linux.
    if genre != verrous::F_UNLCK && verrous::tient_autre_genre(cle, process.pid, genre) {
        verrous::pose(cle, process.pid, verrous::F_UNLCK, 0, 0);
    }
    loop {
        match verrous::pose(cle, process.pid, genre, 0, 0) {
            verrous::Pose::Accorde => return 0,
            verrous::Pose::Occupe => {
                if operation & LOCK_NB != 0 {
                    return -errno::EAGAIN;
                }
                task::attends_un_tick();
            }
        }
    }
}

// --- Metadonnees -------------------------------------------------------------

/// Remplit un `struct stat` x86-64 (144 octets) pour un nœud RAMFS.
fn fill_stat(node: usize) -> [u8; 144] {
    let fs = ramfs::fs();
    let entry = &fs.nodes[node];
    let mode = (entry.mode as u32 & 0o7777)
        | type_du_noeud(entry.kind);
    let size = if entry.kind == NodeKind::Dir {
        0
    } else {
        backing::disk_len(node).unwrap_or(entry.taille_logique()) as u64
    };
    let mut buffer = stat_bytes_date(node as u64, mode, entry.uid as u32, entry.gid as u32, size, entry.mtime);
    buffer[72..80].copy_from_slice(&entry.atime.to_le_bytes());
    buffer[80..84].copy_from_slice(&entry.atime_ns.to_le_bytes());
    buffer[96..100].copy_from_slice(&entry.mtime_ns.to_le_bytes());
    buffer[104..112].copy_from_slice(&entry.ctime.to_le_bytes());
    buffer
}

/// Compose les 144 octets d'un `struct stat`.
fn stat_bytes(inode: u64, mode: u32, uid: u32, gid: u32, size: u64) -> [u8; 144] {
    // Peripheriques, tubes, prises, instantanes : produits a l'instant.
    stat_bytes_date(inode, mode, uid, gid, size, crate::kernel::abi::unix_time())
}

/// `struct stat` d'un objet date. BOUCHAUD_MTIME_STABLE_V1 : un fichier ou
/// un repertoire du RAMFS porte SA date (`Node::mtime`), pas l'heure du
/// `stat` -- voir `FileSystem::touche`.
fn stat_bytes_date(inode: u64, mode: u32, uid: u32, gid: u32, size: u64, now: u64) -> [u8; 144] {
    let mut buffer = [0u8; 144];
    buffer[0..8].copy_from_slice(&1u64.to_le_bytes()); // st_dev
    buffer[8..16].copy_from_slice(&inode.to_le_bytes()); // st_ino
    buffer[16..24].copy_from_slice(&1u64.to_le_bytes()); // st_nlink
    buffer[24..28].copy_from_slice(&mode.to_le_bytes()); // st_mode
    buffer[28..32].copy_from_slice(&uid.to_le_bytes()); // st_uid
    buffer[32..36].copy_from_slice(&gid.to_le_bytes()); // st_gid
    buffer[48..56].copy_from_slice(&size.to_le_bytes()); // st_size
    buffer[56..64].copy_from_slice(&4096u64.to_le_bytes()); // st_blksize
    buffer[64..72].copy_from_slice(&size.div_ceil(512).to_le_bytes()); // st_blocks
    for offset in [72usize, 88, 104] {
        buffer[offset..offset + 8].copy_from_slice(&now.to_le_bytes());
    }
    buffer
}

/// `stat` / `lstat` (pas de lien symbolique dans le RAMFS : meme resultat).
fn stat_gpu_render() -> [u8; 144] {
    let mut buffer = stat_bytes(128, S_IFCHR | 0o666, 0, 0, 0);
    buffer[40..48].copy_from_slice(&((226u64 << 8) | 128).to_le_bytes());
    buffer
}

pub fn sys_stat_path(path_addr: u64, out: u64, no_follow: bool) -> i64 {
    let Some(path) = crate::kernel::abi::resolve_user_path(path_addr) else { return -errno::EFAULT };
    match absolute(path, !no_follow) {
        Ok(path) => stat_chemin(path, out),
        Err(code) => code,
    }
}

/// `struct stat` d'un chemin deja absolu.
fn stat_chemin(path: String, out: u64) -> i64 {
    if let Some(numero) = descripteur_ouvert(&path) {
        return sys_fstat(numero, out); // BOUCHAUD_DESCRIPTEUR_PAR_CHEMIN_V1
    }
    let path = suit_lien_proc(path);
    if super::pty::existe(&path) {
        let buffer = stat_bytes(1, S_IFCHR | 0o620, 0, 0, 0);
        return if user_write(out, &buffer) { 0 } else { -errno::EFAULT };
    }
    if let Some(kind) = device_for_path(&path) {
        // Un instantane est un fichier ordinaire, pas un peripherique : c'est
        // ce que `stat` doit dire, et avec sa taille. La glibc dimensionne le
        // tampon de `fopen` dessus ; annoncer 0 octet la ferait lire
        // caractere par caractere, et un `S_IFCHR` lui interdirait de chercher.
        let (mode, taille) = match kind {
            FdKind::Instantane(ref contenu) => (S_IFREG | 0o444, contenu.len() as u64),
            FdKind::DossierMonte(_) => (S_IFDIR | 0o555, 0),
            FdKind::Framebuffer | FdKind::InputKeyboard | FdKind::InputMouse => {
                (S_IFCHR | 0o660, 0)
            }
            _ => (S_IFCHR | 0o666, 0),
        };
        let buffer = if matches!(kind, FdKind::GpuRender(_) | FdKind::GpuAmd(_)) {
            stat_gpu_render()
        } else {
            stat_bytes(1, mode, 0, 0, taille)
        };
        return if user_write(out, &buffer) {
            0
        } else {
            -errno::EFAULT
        };
    }
    match resolve(&path) {
        Some(node) => {
            let buffer = fill_stat(node);
            if user_write(out, &buffer) {
                0
            } else {
                -errno::EFAULT
            }
        }
        None => -errno::ENOENT,
    }
}

/// `struct stat` du descripteur `fd` (`fstat`, et `statx` d'un objet hors RAMFS).
fn stat_descripteur(fd: i32) -> Result<[u8; 144], i64> {
    let process = task::current_process();
    let kind = match process.files.lock().get(fd) {
        Some(desc) => desc.kind.clone(),
        None => return Err(-errno::EBADF),
    };
    Ok(match kind {
        FdKind::GpuRender(_) | FdKind::GpuAmd(_) => stat_gpu_render(),
        FdKind::File(node) | FdKind::Dir(node) => fill_stat(node),
        FdKind::Console | FdKind::Pty(..) => stat_bytes(0, S_IFCHR | 0o620, 0, 0, 0),
        FdKind::Pipe(_, _) => stat_bytes(0, S_IFIFO | 0o600, 0, 0, 0),
        // Les deux sortes de sockets. Sans ce cas, elles tombaient dans le
        // fourre-tout `S_IFCHR` ci-dessous et `S_ISSOCK` etait faux : le
        // lanceur de Ladybird passe ses services par `SOCKET_TAKEOVER`, et le
        // service refusait le descripteur avant meme d'ouvrir sa boucle
        // d'evenements.
        FdKind::Socket(_) | FdKind::SocketPair(_, _) => {
            stat_bytes(0, S_IFSOCK | 0o777, 0, 0, 0)
        }
        // Un fichier ordinaire, avec sa taille : la glibc dimensionne le tampon
        // de `fopen` dessus. Le declarer caractere ferait lire octet par octet.
        FdKind::Instantane(ref contenu) => {
            stat_bytes(0, S_IFREG | 0o444, 0, 0, contenu.len() as u64)
        }
        FdKind::DossierMonte(_) => stat_bytes(0, S_IFDIR | 0o555, 0, 0, 0),
        FdKind::Framebuffer => {
            let (_, hauteur, pas) = geometrie_ecran();
            stat_bytes(1, S_IFCHR | 0o660, 0, 0, (pas * hauteur) as u64)
        }
        _ => stat_bytes(0, S_IFCHR | 0o666, 0, 0, 0),
    })
}

/// `fstat`.
pub fn sys_fstat(fd: i32, out: u64) -> i64 {
    let buffer = match stat_descripteur(fd) {
        Ok(buffer) => buffer,
        Err(code) => return code,
    };
    if user_write(out, &buffer) {
        0
    } else {
        -errno::EFAULT
    }
}

/// BOUCHAUD_STATX_DESCRIPTEUR_V1 : `struct statx` deduite d'une `struct stat`
/// (memes champs de base). Sert les descripteurs qui ne sont pas des noeuds
/// du RAMFS -- tube, socket, console, instantane : `statx(fd, "",
/// AT_EMPTY_PATH)`, que libuv emploie pour `fstat`, rendait ENOENT.
fn statx_depuis_stat(stat: &[u8; 144]) -> [u8; 256] {
    let u64_a = |o: usize| u64::from_le_bytes(stat[o..o + 8].try_into().unwrap());
    let mut sx = [0u8; 256];
    sx[0..4].copy_from_slice(&0x0000_07FFu32.to_le_bytes()); // stx_mask
    sx[4..8].copy_from_slice(&(u64_a(56) as u32).to_le_bytes()); // stx_blksize
    sx[16..20].copy_from_slice(&(u64_a(16) as u32).to_le_bytes()); // stx_nlink
    sx[20..28].copy_from_slice(&stat[28..36]); // stx_uid, stx_gid
    sx[28..30].copy_from_slice(&stat[24..26]); // stx_mode
    sx[32..40].copy_from_slice(&stat[8..16]); // stx_ino
    sx[40..48].copy_from_slice(&stat[48..56]); // stx_size
    sx[48..56].copy_from_slice(&stat[64..72]); // stx_blocks
    // stx_atime, stx_btime, stx_ctime, stx_mtime <- st_atime, st_mtime, st_ctime, st_mtime.
    for (dest, src) in [(64usize, 72usize), (80, 88), (96, 104), (112, 88)] {
        sx[dest..dest + 8].copy_from_slice(&stat[src..src + 8]);
        sx[dest + 8..dest + 12].copy_from_slice(&stat[src + 8..src + 12]);
    }
    // stx_rdev_major/minor (128, 132) depuis st_rdev = (major << 8) | minor.
    let rdev = u64_a(40);
    sx[128..132].copy_from_slice(&((rdev >> 8) as u32).to_le_bytes());
    sx[132..136].copy_from_slice(&((rdev & 0xff) as u32).to_le_bytes());
    // stx_dev_major/minor (136, 140).
    sx[140..144].copy_from_slice(&(u64_a(0) as u32).to_le_bytes());
    sx
}

/// `newfstatat`.
pub fn sys_newfstatat(dirfd: i32, path_addr: u64, out: u64, flags: u32) -> i64 {
    let path = match crate::kernel::abi::resolve_user_path(path_addr) {
        Some(path) => path,
        None if flags & AT_EMPTY_PATH != 0 => String::new(),
        None => return -errno::EFAULT,
    };
    // AT_EMPTY_PATH AUTORISE un chemin vide ; un chemin fourni garde son sens.
    if path.is_empty() {
        return sys_fstat(dirfd, out);
    }
    match chemin_at(dirfd, path, flags & AT_SYMLINK_NOFOLLOW == 0) {
        Ok(path) => stat_chemin(path, out),
        Err(code) => code,
    }
}

/// `statx` : `struct statx` de 256 octets.
pub fn sys_statx(dirfd: i32, path_addr: u64, flags: u32, _mask: u32, out: u64) -> i64 {
    let path = crate::kernel::abi::resolve_user_path(path_addr).unwrap_or_default();
    let path = if path.is_empty() {
        path
    } else {
        match chemin_at(dirfd, path, flags & AT_SYMLINK_NOFOLLOW == 0) {
            Ok(path) => path,
            Err(code) => return code,
        }
    };
    // BOUCHAUD_DESCRIPTEUR_PAR_CHEMIN_V1 : `/dev/fd/N` vaut `statx(N, "")`.
    let (dirfd, path) = match descripteur_ouvert(&path) {
        Some(numero) if !path.is_empty() => (numero, String::new()),
        _ => (dirfd, path),
    };
    let node = if path.is_empty() {
        let process = task::current_process();
        let found = {
            let borrowed = process.files.lock();
            match borrowed.get(dirfd) {
                Some(desc) => match desc.kind {
                    FdKind::File(node) | FdKind::Dir(node) => Ok(Some(node)),
                    _ => Ok(None),
                },
                None => Err(()),
            }
        };
        match found {
            Ok(Some(node)) => Some(node),
            // BOUCHAUD_STATX_DESCRIPTEUR_V1 : tube, socket, console...
            Ok(None) => {
                let stat = match stat_descripteur(dirfd) {
                    Ok(stat) => stat,
                    Err(code) => return code,
                };
                return if user_write(out, &statx_depuis_stat(&stat)) { 0 } else { -errno::EFAULT };
            }
            Err(()) => return -errno::EBADF,
        }
    } else {
        resolve(&suit_lien_proc(path.clone()))
    };

    let (mode, size, uid, gid, inode, dates) = match node {
        Some(node) => {
            let fs = ramfs::fs();
            let entry = &fs.nodes[node];
            let mode = (entry.mode as u32 & 0o7777)
                | type_du_noeud(entry.kind);
            let size = if entry.kind == NodeKind::Dir {
                0
            } else {
                backing::disk_len(node).unwrap_or(entry.taille_logique()) as u64
            };
            (mode, size, entry.uid as u32, entry.gid as u32, node as u64,
                [(entry.atime, entry.atime_ns), (0, 0), (entry.ctime, 0), (entry.mtime, entry.mtime_ns)])
        }
        None if !path.is_empty() => {
            // Les fichiers de /proc sont produits à la demande. Garder le
            // même instantané pour déterminer le type et la taille.
            let Some(kind) = device_for_path(&path) else { return -errno::ENOENT };
            let maintenant = crate::kernel::abi::unix_time();
            match kind {
                FdKind::Instantane(contenu) => {
                    (S_IFREG | 0o444, contenu.len() as u64, 0, 0, 1, [(maintenant, 0); 4])
                }
                FdKind::DossierMonte(_) => (S_IFDIR | 0o555, 0, 0, 0, 1, [(maintenant, 0); 4]),
                _ => (S_IFCHR | 0o666, 0, 0, 0, 1, [(maintenant, 0); 4]),
            }
        }
        None => return -errno::ENOENT,
    };

    let mut buffer = [0u8; 256];
    // STATX_BASIC_STATS : tous les champs de base sont renseignes.
    buffer[0..4].copy_from_slice(&0x0000_07FFu32.to_le_bytes()); // stx_mask
    buffer[4..8].copy_from_slice(&4096u32.to_le_bytes()); // stx_blksize
    buffer[16..20].copy_from_slice(&1u32.to_le_bytes()); // stx_nlink
    buffer[20..24].copy_from_slice(&uid.to_le_bytes());
    buffer[24..28].copy_from_slice(&gid.to_le_bytes());
    buffer[28..30].copy_from_slice(&(mode as u16).to_le_bytes());
    buffer[32..40].copy_from_slice(&inode.to_le_bytes());
    buffer[40..48].copy_from_slice(&size.to_le_bytes());
    buffer[48..56].copy_from_slice(&size.div_ceil(512).to_le_bytes());
    // stx_atime, stx_btime, stx_ctime, stx_mtime : { i64 tv_sec; u32 tv_nsec; i32 }.
    // Ils restaient a zero alors que le masque les annonce.
    for (offset, (sec, ns)) in [64usize, 80, 96, 112].into_iter().zip(dates) {
        buffer[offset..offset + 8].copy_from_slice(&sec.to_le_bytes());
        buffer[offset + 8..offset + 12].copy_from_slice(&ns.to_le_bytes());
    }
    if user_write(out, &buffer) {
        0
    } else {
        -errno::EFAULT
    }
}

/// `access` / `faccessat`.
pub fn sys_faccessat(dirfd: i32, path_addr: u64, _mode: u32) -> i64 {
    let path = match crate::kernel::abi::resolve_user_path(path_addr) {
        Some(path) => match chemin_at(dirfd, path, true) {
            Ok(path) => path,
            Err(code) => return code,
        },
        None => return -errno::EFAULT,
    };
    if descripteur_ouvert(&path).is_some() || super::pty::existe(&path)
        || device_for_path(&path).is_some() || resolve(&path).is_some()
    {
        0
    } else {
        -errno::ENOENT
    }
}

/// Cargo restaure les dates des fichiers extraits. musl utilise aussi
/// utimensat(fd, NULL, ...) pour futimens. Lire les deux dates avant toute
/// mutation et conserver la politique de changement de metadonnees.
pub fn sys_utimensat(dirfd: i32, path_addr: u64, times: u64, flags: u32) -> i64 {
    use crate::kernel::security::{filesystem::Mutation, policy, Capabilities};
    const NOW: u64 = (1 << 30) - 1;
    const OMIT: u64 = NOW - 1;
    if flags & !(AT_EMPTY_PATH | AT_SYMLINK_NOFOLLOW) != 0 || (path_addr == 0 && flags != 0) {
        return -errno::EINVAL;
    }
    let now = crate::kernel::abi::unix_time();
    let mut dates = [Some((now, 0u32)); 2];
    if times != 0 {
        let Some(raw) = user_read(times, 32) else { return -errno::EFAULT };
        for (date, ts) in dates.iter_mut().zip(raw.chunks_exact(16)) {
            let sec = u64::from_le_bytes(ts[..8].try_into().unwrap());
            *date = match u64::from_le_bytes(ts[8..].try_into().unwrap()) {
                NOW => Some((now, 0)),
                OMIT => None,
                ns @ 0..=999_999_999 => Some((sec, ns as u32)),
                _ => return -errno::EINVAL,
            };
        }
        if dates == [None, None] {
            return 0;
        }
    }
    let path = if path_addr == 0 {
        String::new()
    } else {
        let Some(raw) = crate::kernel::abi::resolve_user_path(path_addr) else { return -errno::EFAULT };
        if raw.is_empty() && flags & AT_EMPTY_PATH == 0 {
            return -errno::ENOENT;
        }
        raw
    };
    let (path, expected) = if path.is_empty() {
        let node = match genre_du_fd(dirfd) {
            Some(FdKind::File(node) | FdKind::Dir(node)) => node,
            Some(_) => return -errno::EINVAL,
            None => return -errno::EBADF,
        };
        (ramfs::path_string(&ramfs::fs(), node), Some(node))
    } else {
        match absolute_at(dirfd, &path, flags & AT_SYMLINK_NOFOLLOW == 0) {
            Ok(p) => (p, None),
            Err(e) => return e,
        }
    };
    if let Err(e) = security_recheck_mutation(&path, Mutation::Chmod, "utimensat-backend") {
        return e;
    }
    let security = policy::current();
    let mut fs = ramfs::fs();
    // Un fichier sans nom (`tmpfile`) reste date par son descripteur.
    let sans_nom = expected.filter(|&n| fs.nodes[n].est_supprime());
    let Some(node) = sans_nom.or_else(|| fs.resolve(&path, 0)) else { return -errno::ENOENT };
    if expected.is_some_and(|fd_node| node != fd_node) {
        return -errno::EBADF;
    }
    let entry = &mut fs.nodes[node];
    if security.credentials.euid != entry.uid as u32
        && !security.capabilities.contains(Capabilities::FS_ADMIN)
    {
        return -errno::EACCES;
    }
    if let Some((sec, ns)) = dates[0] {
        entry.atime = sec;
        entry.atime_ns = ns;
    }
    if let Some((sec, ns)) = dates[1] {
        entry.mtime = sec;
        entry.mtime_ns = ns;
    }
    entry.ctime = now;
    0
}

/// `chmod` : change les bits de permission d'un fichier du systeme de fichiers.
pub fn sys_chmod(path_addr: u64, mode: u32) -> i64 {
    let path = match crate::kernel::abi::resolve_user_path(path_addr).map(|p| absolute(p, true)) {
        Some(Ok(path)) => path,
        Some(Err(code)) => return code,
        None => return -errno::EFAULT,
    };
    // La cible resolue, pas seulement l'argument deja juge par la porte.
    if let Err(code) = security_recheck_mutation(
        &path, crate::kernel::security::filesystem::Mutation::Chmod, "fs-chmod-backend",
    ) {
        return code;
    }
    match resolve(&path) {
        Some(node) => { let mut fs = ramfs::fs(); fs.nodes[node].mode = (mode & 0o7777) as u16; fs.note_durable(node); 0 }
        None => -errno::ENOENT,
    }
}

/// L'objet que designent `fchmodat` et `fchownat`. Un chemin vide avec
/// `AT_EMPTY_PATH` est le descripteur lui-meme (`None`).
fn cible_at(dirfd: i32, path_addr: u64, flags: u32) -> Result<Option<String>, i64> {
    if flags & !(AT_SYMLINK_NOFOLLOW | AT_EMPTY_PATH) != 0 {
        return Err(-errno::EINVAL);
    }
    let brut = crate::kernel::abi::resolve_user_path(path_addr).ok_or(-errno::EFAULT)?;
    if brut.is_empty() {
        return if flags & AT_EMPTY_PATH != 0 { Ok(None) } else { Err(-errno::ENOENT) };
    }
    absolute_at(dirfd, &brut, flags & AT_SYMLINK_NOFOLLOW == 0).map(Some)
}

/// `fchmodat` et `fchmodat2`. `tar` s'en sert pour chaque dossier deplie.
pub fn sys_fchmodat(dirfd: i32, path_addr: u64, mode: u32, flags: u32) -> i64 {
    use crate::kernel::security::filesystem::Mutation;
    let path = match cible_at(dirfd, path_addr, flags) {
        Ok(Some(path)) => path,
        Ok(None) => return sys_fchmod(dirfd, mode),
        Err(code) => return code,
    };
    if let Err(code) = security_recheck_mutation(&path, Mutation::Chmod, "fs-fchmodat-backend") {
        return code;
    }
    let mut fs = ramfs::fs();
    let Some(node) = fs.resolve(&path, 0) else { return -errno::ENOENT };
    if fs.nodes[node].kind == ramfs::NodeKind::Lien {
        return -errno::ENOTSUP; // un lien n'a pas de droits a lui
    }
    fs.nodes[node].mode = (mode & 0o7777) as u16;
    fs.note_durable(node);
    0
}

/// `fchownat` : la porte a deja refuse tout vrai changement a qui n'en a pas le
/// droit. Comme `chown`, il ne deplace pas la propriete : tous les programmes
/// ont le meme utilisateur.
pub fn sys_fchownat(dirfd: i32, path_addr: u64, flags: u32) -> i64 {
    match cible_at(dirfd, path_addr, flags) {
        Ok(Some(path)) if ramfs::fs().resolve(&path, 0).is_none() => -errno::ENOENT,
        Ok(None) if genre_du_fd(dirfd).is_none() => -errno::EBADF,
        Ok(_) => 0,
        Err(code) => code,
    }
}

/// `fchmod` : idem sur un descripteur de fichier (l'editeur de liens GNU s'en sert
/// pour rendre son executable executable).
pub fn sys_fchmod(fd: i32, mode: u32) -> i64 {
    match genre_du_fd(fd) {
        Some(FdKind::File(node) | FdKind::Dir(node)) => { let mut fs = ramfs::fs(); fs.nodes[node].mode = (mode & 0o7777) as u16; fs.note_durable(node); 0 }
        Some(_) => 0,
        None => -errno::EBADF,
    }
}

/// La cible si `path` est un lien de `/proc/self`, sinon `path`. Ceux d'un autre
/// processus diraient a `stat` ce qu'il a ouvert, sans controle : pas suivis.
fn suit_lien_proc(path: String) -> String {
    let cible = if path.starts_with("/proc/self/") { crate::kernel::fd::lien_proc(&path) } else { None };
    cible.unwrap_or(path)
}

/// `close_range(first, last, flags)` : sans effet sur les numeros libres.
/// `CLOSE_RANGE_UNSHARE` n'est pas fourni et le dit (`EINVAL`).
pub fn sys_close_range(first: u32, last: u32, flags: u32) -> i64 {
    const CLOSE_RANGE_CLOEXEC: u32 = 4;
    if first > last || flags & !CLOSE_RANGE_CLOEXEC != 0 {
        return -errno::EINVAL;
    }
    let process = task::current_process();
    let ouverts = process.files.lock().numeros(first, last);
    for fd in ouverts {
        if flags & CLOSE_RANGE_CLOEXEC == 0 {
            sys_close(fd);
        } else if let Some(desc) = process.files.lock().get_mut(fd) {
            desc.cloexec = true;
        }
    }
    0
}

/// `symlink` / `symlinkat`. La cible est gardee telle quelle ; elle peut ne pas
/// exister, et n'est jugee qu'a l'usage.
pub fn sys_symlinkat(cible_addr: u64, dirfd: i32, path_addr: u64) -> i64 {
    let Some(cible) = crate::kernel::abi::user_string(cible_addr) else { return -errno::EFAULT };
    let Some(raw) = crate::kernel::abi::resolve_user_path(path_addr) else { return -errno::EFAULT };
    if cible.is_empty() || raw.is_empty() {
        return -errno::ENOENT;
    }
    if cible.len() > crate::fs::liens::CIBLE_MAX {
        return -errno::ENAMETOOLONG;
    }
    let path = match absolute_at(dirfd, &raw, false) {
        Ok(path) => path,
        Err(code) => return code,
    };
    if let Err(code) = security_recheck_mutation(
        &path, crate::kernel::security::filesystem::Mutation::SymlinkTarget, "fs-symlink-backend",
    ) {
        return code;
    }
    let (uid, gid) = crate::kernel::security::policy::filesystem_owner();
    let mut fs = ramfs::fs();
    let Some((parent, nom)) = fs.resolve_parent_name(&path, 0) else { return -errno::ENOENT };
    if fs.find_child(parent, nom).is_some() {
        return -errno::EEXIST;
    }
    match fs.lien_at(parent, nom, &cible) {
        Ok(node) => {
            fs.nodes[node].uid = uid;
            fs.nodes[node].gid = gid;
            0
        }
        Err(raison) => -errno_creation(raison),
    }
}

/// `bind` d'une socket locale : le fichier apparait, designe par `numero`.
pub fn pose_prise(chemin: &[u8], numero: u64) -> Result<(), i64> {
    let brut = core::str::from_utf8(chemin).map_err(|_| -errno::EINVAL)?;
    let path = absolute_at(AT_FDCWD, brut, false)?;
    security_recheck_mutation(
        &path, crate::kernel::security::filesystem::Mutation::Create, "fs-bind-backend",
    )?;
    let (uid, gid) = crate::kernel::security::policy::filesystem_owner();
    let umask = task::current_process().metadata.lock().umask;
    let mut fs = ramfs::fs();
    let (parent, nom) = fs.resolve_parent_name(&path, 0).ok_or(-errno::ENOENT)?;
    if fs.find_child(parent, nom).is_some() {
        return Err(-errno::EADDRINUSE);
    }
    let node = fs.prise_at(parent, nom, numero).map_err(|raison| -errno_creation(raison))?;
    let n = &mut fs.nodes[node];
    (n.mode, n.uid, n.gid) = (0o777 & !umask, uid, gid);
    Ok(())
}

/// Le numero de la socket locale que `connect` designe par son chemin.
pub fn trouve_prise(chemin: &[u8]) -> Result<u64, i64> {
    let brut = core::str::from_utf8(chemin).map_err(|_| -errno::ENOENT)?;
    let path = absolute_at(AT_FDCWD, brut, true)?;
    // Se connecter demande le droit d'ecrire, comme sous Linux.
    security_recheck_open(&path, O_RDWR)?;
    let fs = ramfs::fs();
    let node = fs.resolve(&path, 0).ok_or(-errno::ENOENT)?;
    fs.prise(node).ok_or(-errno::ECONNREFUSED)
}

/// `readlink` : liens symboliques, et ceux que fournissent /proc et /sys.
pub fn sys_readlinkat(dirfd: i32, path_addr: u64, buffer: u64, size: usize) -> i64 {
    let path = match crate::kernel::abi::resolve_user_path(path_addr).map(|p| chemin_at(dirfd, p, false)) {
        Some(Ok(path)) => path,
        Some(Err(code)) => return code,
        None => return -errno::EFAULT,
    };
    if let Some(cible) = crate::kernel::fd::lien_proc(&path) {
        // Un autre processus : memes droits que pour ouvrir ses fichiers.
        if !path.starts_with("/proc/self/") {
            if let Err(code) = security_recheck_open(&path, 0) {
                return code;
            }
        }
        let bytes = cible.as_bytes();
        let len = bytes.len().min(size);
        if !user_write(buffer, &bytes[..len]) {
            return -errno::EFAULT;
        }
        return len as i64;
    }
    if path == "/sys/dev/char/226:128/device/subsystem"
        && resolve("/sys/dev/char/226:128/device/drm").is_some()
    {
        let cible = b"/sys/bus/pci";
        let len = size.min(cible.len());
        return if user_write(buffer, &cible[..len]) { len as i64 } else { -errno::EFAULT };
    }
    let cible = {
        let fs = ramfs::fs();
        fs.resolve(&path, 0).map(|n| (fs.nodes[n].kind == NodeKind::Lien).then(|| fs.nodes[n].content.clone()))
    };
    let cible = match cible {
        Some(Some(cible)) => cible,
        None if device_for_path(&path).is_none() => return -errno::ENOENT,
        _ => return -errno::EINVAL,
    };
    if let Err(code) = security_recheck_open(&path, 0) {
        return code;
    }
    let len = cible.len().min(size);
    if user_write(buffer, &cible[..len]) { len as i64 } else { -errno::EFAULT }
}

/// `getdents64` : `struct linux_dirent64` a la suite dans le tampon.
pub fn sys_getdents64(fd: i32, buffer: u64, size: usize) -> i64 {
    let process = task::current_process();
    let (source, start) = match process.files.lock().get(fd) {
        Some(desc) => match desc.kind {
            FdKind::Dir(node) => (Ok(node), desc.position()),
            FdKind::DossierMonte(ref entrees) => (Err(entrees.clone()), desc.position()),
            _ => return -errno::ENOTDIR,
        },
        None => return -errno::EBADF,
    };

    // Le garde du systeme de fichiers ne couvre que le releve. Le tenir plus
    // loin serait faux deux fois : `user_write` ci-dessous peut declencher une
    // faute de demande, donc rentrer a nouveau dans le RAMFS, et le report de
    // l'offset prend `FdTable`, de rang inferieur a `Vfs`.
    // Rang parmi `children`, croissant, et `d_type` de ce qui n'est ni un
    // dossier ni un fichier.
    let mut speciaux: Vec<(usize, u8)> = Vec::new();
    let (children, ramfs_count, mount_base) = match source {
        Err(entrees) => (entrees.as_ref().clone(), 0, 0),
        Ok(node) => {
            let (mut children, chemin) = {
                let fs = ramfs::fs();
                let mut children = Vec::new();
                for index in fs.enfants(node) {
                    let entry = &fs.nodes[index];
                    match entry.kind {
                        NodeKind::Lien => speciaux.push((children.len(), 10)),
                        NodeKind::Prise => speciaux.push((children.len(), 12)),
                        _ => {}
                    }
                    children.push((
                        index as u64,
                        entry.name_str().to_string(),
                        entry.kind == NodeKind::Dir,
                    ));
                }
                (children, ramfs::path_string(&fs, node))
            };
            // BOUCHAUD_VFS_DOSSIERS_MONTES_V1 : un repertoire RAMFS couvert
            // par un montage (`/proc`, `/dev`) liste AUSSI ce que le systeme
            // monte y sert -- les pids vivants, les peripheriques. Releve
            // hors du garde RAMFS (procfs prend la table des processus).
            let chemin = if chemin.is_empty() { String::from("/") } else { chemin };
            let count = children.len();
            if let Some(montees) = crate::kernel::fd::montages().liste(&chemin) {
                crate::fs::vfs::ajoute_absents(
                    &mut children,
                    montees.into_iter().map(|(inode, e)| (inode, e.nom, e.dossier)),
                    |e| e.1.as_str(),
                );
            }
            (children, count, ramfs::MAX_NODES)
        }
    };

    let mut out: Vec<u8> = Vec::new();
    let mut consumed = start;
    // Un nettoyage de cache Cargo supprime chaque fichier juste après
    // readdir. Le rang des suivants change, leur indice RAMFS reste stable.
    // Les entrées virtuelles ajoutées commencent après les indices RAMFS.
    for (rang, &(inode, ref name, is_dir)) in children.iter().enumerate() {
        let position = if rang < ramfs_count {
            inode as usize
        } else {
            mount_base + (rang - ramfs_count)
        };
        if position < start {
            continue;
        }
        let record = (19 + name.len() + 1 + 7) & !7; // aligne sur 8 octets
        if out.len() + record > size {
            if out.is_empty() {
                return -errno::EINVAL;
            }
            break;
        }
        consumed = position + 1;
        let mut entry = alloc::vec![0u8; record];
        entry[0..8].copy_from_slice(&inode.to_le_bytes()); // d_ino
        entry[8..16].copy_from_slice(&(consumed as u64).to_le_bytes()); // d_off
        entry[16..18].copy_from_slice(&(record as u16).to_le_bytes()); // d_reclen
        // DT_DIR, DT_LNK ou DT_SOCK, DT_REG
        entry[18] = match speciaux.binary_search_by_key(&rang, |s| s.0) {
            _ if is_dir => 4,
            Ok(i) => speciaux[i].1,
            Err(_) => 8,
        };
        entry[19..19 + name.len()].copy_from_slice(name.as_bytes());
        out.extend_from_slice(&entry);
    }

    if out.is_empty() {
        return 0;
    }
    if !user_write(buffer, &out) {
        return -errno::EFAULT;
    }
    if let Some(desc) = process.files.lock().get_mut(fd) {
        desc.place_position(consumed);
    }
    out.len() as i64
}

/// `getcwd`.
pub fn sys_getcwd(buffer: u64, size: usize) -> i64 {
    let cwd = task::current_process().metadata.lock().cwd;
    let mut path = ramfs::path_string(&ramfs::fs(), cwd);
    if path.is_empty() {
        path = "/".to_string();
    }
    let mut bytes = path.into_bytes();
    bytes.push(0);
    if bytes.len() > size {
        return -errno::ERANGE;
    }
    if !user_write(buffer, &bytes) {
        return -errno::EFAULT;
    }
    bytes.len() as i64
}

/// `chdir`.
pub fn sys_chdir(path_addr: u64) -> i64 {
    let path = match crate::kernel::abi::resolve_user_path(path_addr).map(|p| absolute(p, true)) {
        Some(Ok(path)) => path,
        Some(Err(code)) => return code,
        None => return -errno::EFAULT,
    };
    match resolve(&path) {
        Some(node) if ramfs::fs().nodes[node].kind == NodeKind::Dir => {
            task::current_process().metadata.lock().cwd = node;
            0
        }
        Some(_) => -errno::ENOTDIR,
        None => -errno::ENOENT,
    }
}

/// `fchdir(fd)` : le repertoire courant devient celui que designe `fd`.
/// Meme regle que `chdir` : un repertoire, sinon ENOTDIR.
pub fn sys_fchdir(fd: i32) -> i64 {
    let process = task::current_process();
    let kind = process.files.lock().get(fd).map(|desc| desc.kind.clone());
    match kind {
        Some(FdKind::Dir(node)) if ramfs::fs().nodes[node].kind == NodeKind::Dir => {
            process.metadata.lock().cwd = node;
            0
        }
        Some(_) => -errno::ENOTDIR,
        None => -errno::EBADF,
    }
}

/// `mkdir` / `mkdirat`.
pub fn sys_mkdir(path_addr: u64, mode: u32) -> i64 {
    sys_mkdirat(AT_FDCWD, path_addr, mode)
}

pub fn sys_mkdirat(dirfd: i32, path_addr: u64, mode: u32) -> i64 {
    let raw_path = match crate::kernel::abi::resolve_user_path(path_addr) {
        Some(path) => path,
        None => return -errno::EFAULT,
    };
    let path = match absolute_at(dirfd, raw_path.as_str(), false) {
        Ok(path) => path,
        Err(code) => return code,
    };
    // L'ordre de Linux : un chemin qui existe rend EEXIST avant le controle de
    // permission -- s'il est visible de l'appelant. Voir
    // `security::filesystem::existence_visible`.
    if crate::kernel::security::filesystem::existence_visible(
        crate::kernel::security::policy::current(),
        AT_FDCWD,
        path.as_str(),
    ) {
        return -errno::EEXIST;
    }
    if let Err(code) = security_recheck_mutation(
        path.as_str(),
        crate::kernel::security::filesystem::Mutation::Create,
        "fs-at-create-backend",
    ) {
        return code;
    }

    let umask = task::current_process().metadata.lock().umask;
    let mut fs = ramfs::fs();
    let (parent, name) = match fs.resolve_parent_name(&path, 0) {
        Some(value) => value,
        None => return -errno::ENOENT,
    };
    if fs.find_child(parent, name).is_some() {
        return -errno::EEXIST;
    }
    match fs.mkdir_at(parent, name) {
        Ok(node) => {
            // SECURITY_OWNER_MKDIR
            let (owner_uid, owner_gid) =
                crate::kernel::security::policy::filesystem_owner();
            fs.nodes[node].mode = (mode & 0o777) as u16 & !umask;
            fs.nodes[node].uid = owner_uid;
            fs.nodes[node].gid = owner_gid;
            0
        }
        Err(raison) => -errno_creation(raison),
    }
}

/// `unlink` / `unlinkat`.
pub fn sys_unlink(path_addr: u64) -> i64 {
    sys_unlinkat(AT_FDCWD, path_addr, 0)
}

/// `rmdir`. BOUCHAUD_RMDIR_V1 : l'appel n'etait pas aiguille (ENOSYS) ; musl
/// `remove()` fait `unlink` puis, sur EISDIR, `rmdir`.
pub fn sys_rmdir(path_addr: u64) -> i64 {
    sys_unlinkat(AT_FDCWD, path_addr, AT_REMOVEDIR)
}

pub fn sys_unlinkat(dirfd: i32, path_addr: u64, flags: u32) -> i64 {
    if flags & !AT_REMOVEDIR != 0 {
        return -errno::EINVAL;
    }
    let retire_repertoire = flags & AT_REMOVEDIR != 0;
    let raw_path = match crate::kernel::abi::resolve_user_path(path_addr) {
        Some(path) => path,
        None => return -errno::EFAULT,
    };
    let path = match absolute_at(dirfd, raw_path.as_str(), false) {
        Ok(path) => path,
        Err(code) => return code,
    };
    if let Err(code) = security_recheck_mutation(
        path.as_str(),
        crate::kernel::security::filesystem::Mutation::Remove,
        "fs-at-remove-backend",
    ) {
        return code;
    }
    // BOUCHAUD_VFS_UNE_SEULE_PRISE_V1 : resoudre et retirer sous la MEME
    // prise de `fs()`. En deux prises, un `unlink` + une creation concurrents
    // pouvaient recycler l'index entre les deux, et l'on retirait un autre
    // fichier. Le gros verrou de l'aiguilleur masquait cette fenetre.
    // `is_disk_backed` prend EXTENTS sous FS : EXTENTS ne prend jamais FS.
    let mut fs = ramfs::fs();
    match fs.resolve(&path, 0) {
        Some(node) if node != 0 => {
            if backing::est_systeme(node) {
                return -errno::EROFS;
            }
            // BOUCHAUD_RMDIR_V1 : la semantique POSIX de `AT_REMOVEDIR`. Le
            // drapeau etait ignore : `unlink` retirait un repertoire vide, et
            // `unlinkat(AT_REMOVEDIR)` un fichier.
            let est_repertoire = fs.nodes[node].kind == NodeKind::Dir;
            if retire_repertoire && !est_repertoire {
                return -errno::ENOTDIR;
            }
            if !retire_repertoire && est_repertoire {
                return -errno::EISDIR;
            }
            if est_repertoire && !fs.is_empty_dir(node) {
                return -errno::ENOTEMPTY;
            }
            // BOUCHAUD_MTIME_STABLE_V1 : une entree en moins, le repertoire change.
            let parent = fs.nodes[node].parent;
            fs.touche(parent);
            fs.libere_noeud(node);
            drop(fs);
            crate::kernel::partage::balaie();
            0
        }
        Some(_) => -errno::EBUSY,
        None => -errno::ENOENT,
    }
}

/// `rename`.
pub fn sys_rename(from_addr: u64, to_addr: u64) -> i64 {
    sys_renameat2(AT_FDCWD, from_addr, AT_FDCWD, to_addr, 0)
}

/// `renameat` / `renameat2`.
///
/// BOUCHAUD_RENOMMAGE_POSIX_V1 : la DECISION est `fs::renommage::decide`,
/// pure et testee sur l'hote (`tools/fs/test_renommage.rs`) ; ici on resout,
/// on decide et on applique sous UNE prise de `fs()` -- en deux prises, un
/// `unlink` concurrent pouvait recycler un index entre la resolution et
/// l'ecriture (BOUCHAUD_VFS_UNE_SEULE_PRISE_V1).
///
/// Le renommage d'avant rattachait la source sous le nom cible sans regarder
/// la cible : une cible existante donnait DEUX entrees du meme nom, un dossier
/// pouvait devenir son propre descendant.
///
/// Limite connue, partagee avec `unlink` : la cible remplacee est liberee tout
/// de suite ; un descripteur encore ouvert sur elle ne la garde pas en vie.
pub fn sys_renameat2(olddirfd: i32, from_addr: u64, newdirfd: i32, to_addr: u64, flags: u32) -> i64 {
    use crate::fs::renommage::{self, Action, Demande, Genre, Noeud, Parent};

    let from = match crate::kernel::abi::resolve_user_path(from_addr) {
        Some(path) => path,
        None => return -errno::EFAULT,
    };
    let to = match crate::kernel::abi::resolve_user_path(to_addr) {
        Some(path) => path,
        None => return -errno::EFAULT,
    };
    let from = match absolute_at(olddirfd, from.as_str(), false) {
        Ok(path) => path,
        Err(code) => return code,
    };
    let to = match absolute_at(newdirfd, to.as_str(), false) {
        Ok(path) => path,
        Err(code) => return code,
    };
    for (chemin, genre, operation) in [
        (from.as_str(), crate::kernel::security::filesystem::Mutation::RenameSource, "fs-rename-source-backend"),
        (to.as_str(), crate::kernel::security::filesystem::Mutation::RenameTarget, "fs-rename-target-backend"),
    ] {
        if let Err(code) = security_recheck_mutation(chemin, genre, operation) {
            return code;
        }
    }

    let mut fs = ramfs::fs();
    let source = fs.resolve(&from, 0);
    let (parent, nom) = match fs.resolve_parent_name(&to, 0) {
        Some((parent, nom)) => (Some(parent), nom),
        None => (None, ""),
    };
    let cible = parent.and_then(|p| if fs.nodes[p].kind == NodeKind::Dir { fs.find_child(p, nom) } else { None });
    let decrit = |fs: &ramfs::FileSystem, i: usize| Noeud {
        genre: if fs.nodes[i].kind == NodeKind::Dir { Genre::Dossier } else { Genre::Fichier },
        racine: i == 0,
        disque: backing::est_systeme(i),
        vide: fs.nodes[i].kind != NodeKind::Dir || fs.is_empty_dir(i),
    };
    // `x` est-il `ancetre`, ou l'un de ses descendants ? Borne par la taille de
    // la table : un arbre corrompu ne fait pas boucler le noyau.
    let sous = |fs: &ramfs::FileSystem, mut x: usize, ancetre: usize| {
        for _ in 0..=fs.nodes.len() {
            if x == ancetre {
                return true;
            }
            if x == 0 {
                return false;
            }
            x = fs.nodes[x].parent;
        }
        true
    };
    let demande = Demande {
        drapeaux: flags,
        source: source.map(|s| decrit(&fs, s)),
        parent_cible: match parent {
            None => Parent::Absent,
            Some(p) if fs.nodes[p].kind == NodeKind::Dir => Parent::Dossier,
            Some(_) => Parent::PasUnDossier,
        },
        nom_cible: renommage::classe_nom(nom, ramfs::NAME_LEN),
        cible: cible.map(|c| decrit(&fs, c)),
        meme_noeud: source.is_some() && cible == source,
        cible_sous_la_source: match (source, parent) {
            (Some(s), Some(p)) => sous(&fs, p, s),
            _ => false,
        },
        source_sous_la_cible: match (source, cible) {
            (Some(s), Some(c)) => sous(&fs, fs.nodes[s].parent, c),
            _ => false,
        },
    };
    let action = match renommage::decide(&demande) {
        Ok(action) => action,
        Err(code) => return -code,
    };
    // Toutes les valeurs ci-dessous existent : `decide` ne rend une action
    // qu'avec une source, un parent dossier et un nom valide.
    let (Some(s), Some(p)) = (source, parent) else {
        return -errno::EINVAL;
    };
    match action {
        Action::Rien => 0,
        // La zone de `/persist` ne porterait pas ce fichier.
        Action::Deplacer | Action::Remplacer
            if fs.nodes[s].creux > ramfs::MAX_FILE_SIZE
                && fs.racine_durable(p) == Some(ramfs::Durable::Persist) => -errno::EFBIG,
        Action::Deplacer | Action::Remplacer => {
            if let (Action::Remplacer, Some(c)) = (action, cible) {
                fs.libere_noeud(c);
            }
            // BOUCHAUD_MTIME_STABLE_V1 : les deux repertoires changent.
            let ancien_parent = fs.nodes[s].parent;
            let ancien_nom: Vec<u8> = if crate::fs::inotify::actif() {
                fs.nodes[s].name_str().as_bytes().to_vec()
            } else {
                Vec::new()
            };
            fs.touche(ancien_parent);
            fs.touche(p);
            fs.change_parent(s, p);
            if !fs.nodes[s].set_name(nom) {
                return -errno::ENAMETOOLONG;
            }
            if crate::fs::inotify::actif() {
                crate::fs::inotify::renomme(&fs, s, ancien_parent, &ancien_nom);
            }
            drop(fs);
            crate::kernel::partage::balaie();
            0
        }
        Action::Echanger => {
            let Some(c) = cible else { return -errno::ENOENT };
            let (parent_s, nom_s, long_s) = (fs.nodes[s].parent, fs.nodes[s].name, fs.nodes[s].name_len);
            let parent_c = fs.nodes[c].parent;
            fs.change_parent(s, parent_c);
            fs.nodes[s].name = fs.nodes[c].name;
            fs.nodes[s].name_len = fs.nodes[c].name_len;
            fs.change_parent(c, parent_s);
            fs.nodes[c].name = nom_s;
            fs.nodes[c].name_len = long_s;
            let (pa, pb) = (fs.nodes[s].parent, fs.nodes[c].parent);
            fs.touche(pa);
            fs.touche(pb);
            0
        }
    }
}

/// Linux truncate(2) (syscall 76): reduction/extension via chemin.
/// Le nœud est tenu, donc jamais recycle, entre la resolution et la mutation.
pub fn sys_truncate(path_addr: u64, length: u64) -> i64 {
    let raw = match crate::kernel::abi::resolve_user_path(path_addr) {
        Some(path) => path,
        None => return -errno::EFAULT,
    };
    let path = match absolute_at(AT_FDCWD, raw.as_str(), true) {
        Ok(path) => path,
        Err(code) => return code,
    };
    if length > ramfs::MAX_CREUX as u64 {
        return -errno::EFBIG;
    }
    // Les controles DAC et sandbox doivent porter sur l'ecriture du fichier.
    if let Err(code) = security_recheck_open(path.as_str(), O_WRONLY) {
        return code;
    }
    let resout = || ramfs::fs().resolve(path.as_str(), 0);
    let Some(node) = resout() else {
        return -errno::ENOENT;
    };
    // Tenir le nœud, PUIS verifier qu'il porte toujours ce nom (`sys_openat`).
    let _reference = crate::kernel::partage::reference(node);
    if resout() != Some(node) {
        return -errno::ENOENT;
    }
    let fs = ramfs::fs();
    if fs.nodes[node].kind != NodeKind::File {
        return -errno::EISDIR;
    }
    drop(fs);
    if !crate::fs::atelier::rend_modifiable(node) {
        return -errno::EROFS;
    }
    retaille(node, length as usize)
}

/// `ftruncate`.
pub fn sys_ftruncate(fd: i32, length: usize) -> i64 {
    let process = task::current_process();
    let node = match process.files.lock().get(fd) {
        Some(desc) => match desc.kind {
            FdKind::File(node) if !fichier_en_lecture_seule(desc) => node,
            _ => return -errno::EINVAL,
        },
        None => return -errno::EBADF,
    };
    if !crate::fs::atelier::rend_modifiable(node) {
        return -errno::EROFS;
    }
    retaille(node, length)
}

/// `fallocate` (BOUCHAUD_FALLOCATE_V1), mode ordinaire : la place est prise
/// maintenant, le contenu present n'est pas touche, le fichier ne raccourcit
/// jamais. Un fichier creux ne reserve rien en grandissant : EOPNOTSUPP plutot
/// qu'une promesse fausse, comme pour les autres modes.
pub fn sys_fallocate(fd: i32, mode: u32, debut: i64, longueur: i64) -> i64 {
    let process = task::current_process();
    let (kind, flags) = match process.files.lock().get(fd) {
        Some(desc) => (desc.kind.clone(), desc.flags),
        None => return -errno::EBADF,
    };
    if debut < 0 || longueur <= 0 {
        return -errno::EINVAL;
    }
    if mode != 0 {
        return -errno::ENOTSUP;
    }
    let node = match kind {
        // Le sens d'un tube est dans son type, pas dans ses drapeaux.
        FdKind::Pipe(_, false) => return -errno::ESPIPE,
        FdKind::Pipe(_, true) => return -errno::EBADF,
        _ if flags & 3 == 0 => return -errno::EBADF,
        FdKind::File(node) => node,
        _ => return -errno::ENODEV,
    };
    let Some(fin) = debut.checked_add(longueur) else { return -errno::EFBIG };
    if fin as u64 > ramfs::MAX_CREUX as u64 {
        return -errno::EFBIG;
    }
    let fin = fin as usize;
    if !crate::fs::atelier::rend_modifiable(node) {
        return -errno::EROFS;
    }
    // Meme ordre que `retaille` : ce verrou, puis `fs`. Taille lue et changee
    // sous une seule prise : une ecriture concurrente n'est jamais coupee.
    let _ecriture = ECRITURES_CREUX.lock();
    let mut fs = ramfs::fs();
    if fs.nodes[node].creux != 0 || fin > ramfs::SEUIL_GROS {
        return -errno::ENOTSUP;
    }
    let content = &mut fs.nodes[node].content;
    if content.len() < fin {
        if !agrandit(content, fin) {
            return -errno::ENOSPC;
        }
        fs.touche(node);
    }
    0
}

// --- ioctl -------------------------------------------------------------------

// --- Sortie audio, protocole OSS --------------------------------------------
// Les numeros portent leur taille et leur sens de transfert, comme tout ioctl
// Linux : `0xC0045002` = lecture+ecriture d'un entier de 4 octets, groupe 'P',
// numero 2.
const SNDCTL_DSP_RESET: u64 = 0x0000_5000;
const SNDCTL_DSP_SYNC: u64 = 0x0000_5001;
const SNDCTL_DSP_SPEED: u64 = 0xC004_5002;
const SNDCTL_DSP_STEREO: u64 = 0xC004_5003;
const SNDCTL_DSP_GETBLKSIZE: u64 = 0xC004_5004;
const SNDCTL_DSP_SETFMT: u64 = 0xC004_5005;
const SNDCTL_DSP_CHANNELS: u64 = 0xC004_5006;
const SNDCTL_DSP_POST: u64 = 0x0000_5008;
const SNDCTL_DSP_GETFMTS: u64 = 0x8004_500B;
const SNDCTL_DSP_GETOSPACE: u64 = 0x800C_500C;
const SNDCTL_DSP_GETODELAY: u64 = 0x8004_5017;
/// PCM 8 bits non signe.
const AFMT_U8: u32 = 0x0000_0008;
/// PCM 16 bits signe, petit-boutiste.
const AFMT_S16_LE: u32 = 0x0000_0010;

const TCGETS: u64 = 0x5401;
const TCSETS: u64 = 0x5402;
const TIOCGWINSZ: u64 = 0x5413;
const TIOCGPGRP: u64 = 0x540F;
const FIONREAD: u64 = 0x541B;
const FIONBIO: u64 = 0x5421;

const FBIOGET_VSCREENINFO: u64 = 0x4600;
const FBIOPUT_VSCREENINFO: u64 = 0x4601;
const FBIOGET_FSCREENINFO: u64 = 0x4602;
const FBIOPAN_DISPLAY: u64 = 0x4606;
const FBIOBLANK: u64 = 0x4611;

// Console virtuelle : mode graphique et gestion des VT. Le plugin `linuxfb` de
// Qt ouvre /dev/tty0 et bascule le terminal en KD_GRAPHICS pour que le noyau
// cesse d'ecrire du texte par-dessus le framebuffer.
const KDGETMODE: u64 = 0x4B3B;
const KDSETMODE: u64 = 0x4B3A;
const KDGKBMODE: u64 = 0x4B44;
const KDSKBMODE: u64 = 0x4B45;
const VT_GETMODE: u64 = 0x5601;
const VT_SETMODE: u64 = 0x5602;
const VT_GETSTATE: u64 = 0x5603;
const VT_ACTIVATE: u64 = 0x5606;
const VT_WAITACTIVE: u64 = 0x5607;

/// `ioctl`.
pub fn sys_ioctl(fd: i32, request: u64, arg: u64) -> i64 {
    // Le numero d'ioctl est un `int` cote appelant. Ceux dont le bit de poids
    // fort est mis — c'est-a-dire tous ceux qui transferent des donnees vers
    // l'appelant, dont la famille OSS `SNDCTL_*` — arrivent donc **etendus en
    // signe** sur 64 bits : `0xC0045002` devient `0xFFFFFFFFC0045002`, et
    // aucune comparaison ne correspond plus. On ne garde que les 32 bits utiles.
    let request = request & 0xFFFF_FFFF;
    let process = task::current_process();
    let kind = match process.files.lock().get(fd) {
        Some(desc) => desc.kind.clone(),
        None => return -errno::EBADF,
    };

    match kind {
        FdKind::Pty(p, c) => {
            if request == FIONBIO {
                let Some(v) = user_read(arg, 4) else { return -errno::EFAULT };
                set_nonblocking(fd, v.iter().any(|&b| b != 0));
                return 0;
            }
            super::pty::ioctl(&p, c, request, arg)
        }
        FdKind::GpuRender(session) => super::virtgpu::ioctl(&session, request as u32, arg),
        FdKind::GpuAmd(client) => super::amdgpu::ioctl(&client, request as u32, arg),
        FdKind::GpuTravail(travail) => super::amdgpu::ioctl_travail(travail, request as u32, arg),
        #[cfg(feature = "banc-gpu-venus")]
        FdKind::GpuFence(instant) => super::virtgpu::ioctl_fence(instant, request as u32, arg),
        // --- Sortie audio, protocole OSS -------------------------------------
        //
        // OSS plutot qu'ALSA : quatre ioctls suffisent a regler un flux, alors
        // qu'ALSA demande une machine a etats et une zone de controle partagee.
        // C'est aussi ce que SDL et la plupart des lecteurs essaient en premier
        // quand ils ne trouvent pas mieux.
        FdKind::Audio => {
            if !crate::drivers::ac97::pret() && !crate::drivers::ac97::init() {
                return -errno::ENODEV;
            }
            match request {
                SNDCTL_DSP_RESET => {
                    crate::drivers::ac97::arrete();
                    0
                }
                // Chaque ecriture est soumise au materiel tout de suite : il
                // n'y a pas de fragment partiel a pousser.
                SNDCTL_DSP_POST => 0,
                SNDCTL_DSP_SYNC => {
                    // BOUCHAUD_AC97_HORLOGE_V1 : SYNC rend quand tout ce qui
                    // a ete ecrit est JOUE (il rendait aussitot). La file tient
                    // au plus 31 x 2048 trames (~1,3 s) ; l'echeance de 3 s
                    // n'est atteinte que si le materiel ne consomme plus.
                    let echeance = crate::kernel::timer::ticks()
                        + crate::kernel::timer::ms_to_ticks(3000);
                    while !crate::drivers::ac97::vide() {
                        if crate::kernel::timer::ticks() >= echeance {
                            return -errno::EIO;
                        }
                        task::attends_un_tick();
                    }
                    0
                }
                SNDCTL_DSP_SPEED => {
                    let demande = match super::user_read_u32(arg) {
                        Some(v) => v,
                        None => return -errno::EFAULT,
                    };
                    let (retenue, _, _) = crate::drivers::ac97::configure(Some(demande), None, None);
                    if !user_write(arg, &retenue.to_le_bytes()) {
                        return -errno::EFAULT;
                    }
                    0
                }
                SNDCTL_DSP_CHANNELS => {
                    let demande = match super::user_read_u32(arg) {
                        Some(v) => v,
                        None => return -errno::EFAULT,
                    };
                    let (_, retenues, _) =
                        crate::drivers::ac97::configure(None, Some(demande.min(255) as u8), None);
                    if !user_write(arg, &(retenues as u32).to_le_bytes()) {
                        return -errno::EFAULT;
                    }
                    0
                }
                SNDCTL_DSP_STEREO => {
                    let demande = match super::user_read_u32(arg) {
                        Some(v) => v,
                        None => return -errno::EFAULT,
                    };
                    let voies = if demande != 0 { 2 } else { 1 };
                    let (_, retenues, _) = crate::drivers::ac97::configure(None, Some(voies), None);
                    if !user_write(arg, &(retenues as u32 - 1).to_le_bytes()) {
                        return -errno::EFAULT;
                    }
                    0
                }
                SNDCTL_DSP_SETFMT => {
                    let demande = match super::user_read_u32(arg) {
                        Some(v) => v,
                        None => return -errno::EFAULT,
                    };
                    // On ne sait produire que ces deux-la ; toute autre demande
                    // se voit repondre ce qu'on fera reellement, comme le veut
                    // le protocole.
                    let bits = if demande == AFMT_U8 { 8 } else { 16 };
                    let (_, _, retenus) = crate::drivers::ac97::configure(None, None, Some(bits));
                    let format = if retenus == 8 { AFMT_U8 } else { AFMT_S16_LE };
                    if !user_write(arg, &format.to_le_bytes()) {
                        return -errno::EFAULT;
                    }
                    0
                }
                SNDCTL_DSP_GETFMTS => {
                    if !user_write(arg, &(AFMT_U8 | AFMT_S16_LE).to_le_bytes()) {
                        return -errno::EFAULT;
                    }
                    0
                }
                SNDCTL_DSP_GETBLKSIZE => {
                    let fragment = crate::drivers::ac97::octets_par_fragment() as u32;
                    if !user_write(arg, &fragment.to_le_bytes()) {
                        return -errno::EFAULT;
                    }
                    0
                }
                SNDCTL_DSP_GETOSPACE => {
                    // `struct audio_buf_info` : fragments libres, total, taille,
                    // octets libres.
                    let libres = crate::drivers::ac97::libres() as u32;
                    let octets = crate::drivers::ac97::place_disponible() as u32;
                    let mut buffer = [0u8; 16];
                    buffer[0..4].copy_from_slice(&libres.to_le_bytes());
                    buffer[4..8].copy_from_slice(&32u32.to_le_bytes());
                    let fragment = crate::drivers::ac97::octets_par_fragment() as u32;
                    buffer[8..12].copy_from_slice(&fragment.to_le_bytes());
                    buffer[12..16].copy_from_slice(&octets.to_le_bytes());
                    if !user_write(arg, &buffer) {
                        return -errno::EFAULT;
                    }
                    0
                }
                SNDCTL_DSP_GETODELAY => {
                    // Octets encore en vol : c'est ce qui permet a un lecteur de
                    // savoir de combien l'image est en avance sur le son.
                    let en_vol = crate::drivers::ac97::octets_en_vol() as u32;
                    if !user_write(arg, &en_vol.to_le_bytes()) {
                        return -errno::EFAULT;
                    }
                    0
                }
                _ => -errno::EINVAL,
            }
        }
        FdKind::Console => match request {
            TCGETS => {
                // `struct termios` **version noyau** : quatre drapeaux, `c_line`,
                // puis `c_cc[19]` — soit 36 octets, pas un de plus.
                //
                // Les libc declarent une structure plus grande (60 octets chez
                // glibc comme chez musl, avec `c_cc[32]` et les vitesses) et se
                // chargent de la conversion. Ecrire cette taille-la depuis le
                // noyau deborde le tampon de pile de l'appelant : glibc le
                // detecte par son canari et tue le programme avec
                // « stack smashing detected ».
                let mut buffer = [0u8; 36];
                buffer[0..4].copy_from_slice(&0o002402u32.to_le_bytes()); // ICRNL|IXON|BRKINT
                buffer[4..8].copy_from_slice(&0o000005u32.to_le_bytes()); // OPOST|ONLCR
                buffer[8..12].copy_from_slice(&0o000277u32.to_le_bytes()); // CS8|CREAD|B38400
                buffer[12..16].copy_from_slice(&0o105073u32.to_le_bytes()); // ISIG|ICANON|ECHO
                buffer[17] = 3; // VINTR
                buffer[17 + 2] = 0x7f; // VERASE
                buffer[17 + 6] = 1; // VMIN
                if user_write(arg, &buffer) {
                    0
                } else {
                    -errno::EFAULT
                }
            }
            TCSETS | FIONBIO => 0,
            TIOCGWINSZ => {
                // `struct winsize` : lignes, colonnes, pixels.
                let mut buffer = [0u8; 8];
                buffer[0..2].copy_from_slice(&25u16.to_le_bytes());
                buffer[2..4].copy_from_slice(&80u16.to_le_bytes());
                if user_write(arg, &buffer) {
                    0
                } else {
                    -errno::EFAULT
                }
            }
            TIOCGPGRP => {
                if user_write(arg, &1u32.to_le_bytes()) {
                    0
                } else {
                    -errno::EFAULT
                }
            }
            FIONREAD => {
                if user_write(arg, &0u32.to_le_bytes()) {
                    0
                } else {
                    -errno::EFAULT
                }
            }
            _ => -errno::ENOTTY,
        },
        FdKind::Framebuffer => match request {
            FBIOGET_VSCREENINFO => {
                let buffer = fb_var_screeninfo();
                if user_write(arg, &buffer) {
                    0
                } else {
                    -errno::EFAULT
                }
            }
            FBIOGET_FSCREENINFO => {
                let buffer = fb_fix_screeninfo();
                if user_write(arg, &buffer) {
                    0
                } else {
                    -errno::EFAULT
                }
            }
            // La resolution est imposee par le materiel : on accepte sans rien
            // changer (Qt et SDL reessaient sinon indefiniment).
            FBIOPUT_VSCREENINFO | FBIOPAN_DISPLAY | FBIOBLANK => 0,
            _ => -errno::ENOTTY,
        },
        FdKind::VirtualTerminal => vt_ioctl(request, arg),
        FdKind::InputKeyboard => evdev_ioctl(request, arg, input::Device::Keyboard),
        FdKind::InputMouse => evdev_ioctl(request, arg, input::Device::Mouse),
        FdKind::TimerFd(_) | FdKind::EventFd(_) => match request {
            FIONBIO | FIONREAD => 0,
            _ => -errno::ENOTTY,
        },
        FdKind::Inotify(etat) => match request {
            FIONBIO => 0,
            FIONREAD => {
                let n = etat.lock().instance.octets_disponibles() as u32;
                if user_write(arg, &n.to_le_bytes()) { 0 } else { -errno::EFAULT }
            }
            _ => -errno::ENOTTY,
        },
        // `FIONBIO` bascule un descripteur en mode non bloquant. C'est par la
        // que passe `socket.settimeout()` de Python et le mode asynchrone de
        // toute pile reseau : le refuser avec ENOTTY faisait remonter un
        // « Not a tty » sur une prise parfaitement valide.
        FdKind::Socket(_) | FdKind::SocketPair(_, _) | FdKind::Pipe(_, _) => match request {
            FIONBIO => {
                let actif = match crate::kernel::abi::user_read(arg, 4) {
                    Some(octets) => octets.iter().any(|&o| o != 0),
                    None => return -errno::EFAULT,
                };
                set_nonblocking(fd, actif);
                0
            }
            FIONREAD => {
                let en_attente = pending_bytes(&kind) as u32;
                if user_write(arg, &en_attente.to_le_bytes()) {
                    0
                } else {
                    -errno::EFAULT
                }
            }
            _ => -errno::ENOTTY,
        },
        _ => -errno::ENOTTY,
    }
}

/// Pose ou retire `O_NONBLOCK` sur un descripteur.
fn set_nonblocking(fd: i32, actif: bool) {
    let process = task::current_process();
    let mut borrowed = process.files.lock();
    if let Some(desc) = borrowed.get_mut(fd) {
        if actif {
            desc.flags |= O_NONBLOCK;
        } else {
            desc.flags &= !O_NONBLOCK;
        }
    }
}

/// Octets lisibles immediatement sur un descripteur tamponne (`FIONREAD`).
fn pending_bytes(kind: &FdKind) -> usize {
    match kind {
        FdKind::Pipe(shared, true) => shared.lock().buffer.len(),
        FdKind::SocketPair(inbox, _) => inbox.lock().octets.len(),
        // Une prise inet rendait 0 quoi qu'il arrive, y compris avec un
        // datagramme complet en attente. `net::octets_lisibles` applique la
        // regle de Linux : le tampon de reception sur un flux, la taille du
        // prochain datagramme sur un datagramme.
        FdKind::Socket(state) => crate::kernel::abi::net::octets_lisibles(state),
        _ => 0,
    }
}

/// ioctls de console virtuelle.
///
/// L'ecran appartient deja au framebuffer : basculer en KD_GRAPHICS n'a rien a
/// changer materiellement. Mais ces appels doivent **reussir** — le plugin
/// linuxfb interprete un echec comme « pas de console utilisable » et refuse de
/// demarrer, ou reactive un curseur texte par-dessus le rendu.
fn vt_ioctl(request: u64, arg: u64) -> i64 {
    const KD_TEXT: u32 = 0;
    const KD_GRAPHICS: u32 = 1;
    match request {
        KDGETMODE => {
            let mode = if crate::drivers::gfx::is_active() {
                KD_GRAPHICS
            } else {
                KD_TEXT
            };
            if user_write(arg, &mode.to_le_bytes()) {
                0
            } else {
                -errno::EFAULT
            }
        }
        KDSETMODE => 0,
        KDGKBMODE => {
            // K_XLATE : le mode par defaut d'une console Linux.
            if user_write(arg, &1u32.to_le_bytes()) {
                0
            } else {
                -errno::EFAULT
            }
        }
        KDSKBMODE => 0,
        VT_GETMODE => {
            // `struct vt_mode` : mode, waitv, relsig, acqsig, frsig.
            let buffer = [0u8; 8];
            if user_write(arg, &buffer) {
                0
            } else {
                -errno::EFAULT
            }
        }
        VT_SETMODE | VT_ACTIVATE | VT_WAITACTIVE => 0,
        VT_GETSTATE => {
            // `struct vt_stat` : v_active, v_signal, v_state. Une seule console.
            let mut buffer = [0u8; 6];
            buffer[0..2].copy_from_slice(&1u16.to_le_bytes());
            if user_write(arg, &buffer) {
                0
            } else {
                -errno::EFAULT
            }
        }
        TCGETS | TCSETS | TIOCGWINSZ | FIONBIO => 0,
        _ => -errno::ENOTTY,
    }
}

/// `struct fb_var_screeninfo` (160 octets) decrivant le mode courant.
fn fb_var_screeninfo() -> [u8; 160] {
    let (width, height, _) = geometrie_ecran();
    let mut buffer = [0u8; 160];
    let mut put = |offset: usize, value: u32| {
        buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    };
    put(0, width as u32); // xres
    put(4, height as u32); // yres
    put(8, width as u32); // xres_virtual
    put(12, height as u32); // yres_virtual
    put(24, 32); // bits_per_pixel
                 // Canaux XRGB8888 : rouge en 16, vert en 8, bleu en 0.
    put(32, 16);
    put(36, 8); // red offset/length
    put(44, 8);
    put(48, 8); // green
    put(56, 0);
    put(60, 8); // blue
    put(68, 24);
    put(72, 0); // transp
    put(100, 1_000_000_000 / 60); // pixclock indicatif
    buffer
}

/// `struct fb_fix_screeninfo` (80 octets) : adresse et pas de ligne.
fn fb_fix_screeninfo() -> [u8; 80] {
    let (_width, height, pas) = geometrie_ecran();
    let mut buffer = [0u8; 80];
    let id = b"bouchaudfb";
    buffer[..id.len()].copy_from_slice(id);
    // `smem_start` est l'adresse *physique* du framebuffer. Un client qui a un
    // ecran virtuel n'a rien a faire de celle du materiel : la lui donner
    // reviendrait a lui indiquer ou taper pour contourner le compositeur.
    let phys = match ecran_virtuel() {
        Some(_) => 0,
        None => crate::drivers::gfx::lfb_phys().unwrap_or(0),
    };
    buffer[16..24].copy_from_slice(&phys.to_le_bytes()); // smem_start
    buffer[24..28].copy_from_slice(&((pas * height) as u32).to_le_bytes()); // smem_len
    buffer[28..32].copy_from_slice(&0u32.to_le_bytes()); // FB_TYPE_PACKED_PIXELS
    buffer[36..40].copy_from_slice(&2u32.to_le_bytes()); // FB_VISUAL_TRUECOLOR
    buffer[48..52].copy_from_slice(&(pas as u32).to_le_bytes()); // line_length
    buffer
}

/// L'ecran virtuel du processus courant, s'il en a un.
///
/// Voir `task::Process::ecran` : c'est la redirection qui fait de `/dev/fb0` la
/// surface d'une fenetre plutot que la memoire video.
pub fn ecran_virtuel() -> Option<crate::kernel::task::EcranVirtuel> {
    let process = task::current_process();
    let ecran = process.metadata.lock().ecran;
    ecran
}

/// Geometrie que voit le processus courant : (largeur, hauteur, pas en octets).
fn geometrie_ecran() -> (usize, usize, usize) {
    match ecran_virtuel() {
        Some(ecran) => (
            ecran.largeur as usize,
            ecran.hauteur as usize,
            ecran.pas as usize,
        ),
        None => {
            let (largeur, hauteur) = crate::drivers::gfx::resolution();
            (largeur, hauteur, largeur * 4)
        }
    }
}

/// ioctls evdev.
///
/// Les codes `EVIOC*` encodent la taille du tampon dans les bits de poids fort
/// (`_IOR(type, nr, size)`), et `EVIOCGBIT(ev, len)` encode en plus le type
/// d'evenement dans le numero. On decompose donc la requete au lieu de la
/// comparer a des constantes figees.
fn evdev_ioctl(request: u64, arg: u64, device: input::Device) -> i64 {
    let number = ((request >> 8) & 0xFF) as u8;
    let command = (request & 0xFF) as u8;
    let size = ((request >> 16) & 0x3FFF) as usize;

    if number != b'E' {
        return -errno::ENOTTY;
    }

    match command {
        // EVIOCGVERSION : version du protocole evdev (1.0.1).
        0x01 => {
            if user_write(arg, &0x0001_0001u32.to_le_bytes()) {
                0
            } else {
                -errno::EFAULT
            }
        }
        // EVIOCGID : `struct input_id`.
        0x02 => {
            let id = input::device_id(device);
            if user_write(arg, &id) {
                0
            } else {
                -errno::EFAULT
            }
        }
        // EVIOCGNAME : nom du peripherique.
        0x06 => write_string(arg, input::device_name(device), size),
        // EVIOCGPHYS : emplacement physique.
        0x07 => write_string(arg, input::device_phys(device), size),
        // EVIOCGUNIQ : identifiant unique — aucun, comme la plupart des
        // claviers PS/2. On renvoie une chaine vide, pas une erreur.
        0x08 => write_string(arg, b"\0", size),
        // EVIOCGPROP : proprietes (INPUT_PROP_*). Aucune : souris classique.
        0x09 => {
            let empty = alloc::vec![0u8; size];
            if user_write(arg, &empty) {
                size as i64
            } else {
                -errno::EFAULT
            }
        }
        // EVIOCGKEY / EVIOCGLED / EVIOCGSW : etat courant des touches, des
        // diodes, des interrupteurs. Rien d'enfonce au moment de l'ouverture.
        0x18 | 0x19 | 0x1B => {
            let empty = alloc::vec![0u8; size];
            if user_write(arg, &empty) {
                size as i64
            } else {
                -errno::EFAULT
            }
        }
        // EVIOCGBIT(type, len) : bitmap des codes supportes.
        0x20..=0x3F => {
            let kind = (command - 0x20) as u16;
            let bits = input::capability_bits(device, kind, size);
            if user_write(arg, &bits) {
                bits.len() as i64
            } else {
                -errno::EFAULT
            }
        }
        // EVIOCGABS(axe) : pas d'axe absolu (c'est une souris relative).
        0x40..=0x7F => -errno::EINVAL,
        // EVIOCSCLOCKID : choix de l'horloge des horodatages. On n'en a qu'une.
        0xA0 => 0,
        // EVIOCGRAB : acces exclusif. Il n'y a qu'un client possible ici, donc
        // la demande est toujours satisfaite.
        0x90 => 0,
        // EVIOCREVOKE, EVIOCSMASK... : sans objet, mais un echec ferait
        // renoncer certains clients.
        _ => 0,
    }
}

/// Ecrit une chaine dans un tampon utilisateur borne, renvoie sa longueur.
fn write_string(addr: u64, text: &[u8], max: usize) -> i64 {
    let len = core::cmp::min(text.len(), max.max(1));
    if user_write(addr, &text[..len]) {
        len as i64
    } else {
        -errno::EFAULT
    }
}

// --- Peripheriques d'entree --------------------------------------------------

/// Lecture non bloquante d'un peripherique d'entree.
fn read_input(buffer: u64, count: usize, device: input::Device) -> i64 {
    if count < input::EVENT_SIZE {
        return -errno::EINVAL;
    }
    let events = match device {
        input::Device::Keyboard => input::read_keyboard(count),
        input::Device::Mouse => input::read_mouse(count),
    };
    if events.is_empty() {
        return -errno::EAGAIN;
    }
    if user_write(buffer, &events) {
        events.len() as i64
    } else {
        -errno::EFAULT
    }
}

// --- Attente d'evenements ----------------------------------------------------

const POLLIN: u32 = 0x001;
const POLLERR: u32 = 0x008;
const POLLHUP: u32 = 0x010;
const POLLOUT: u32 = 0x004;
/// Borne de `nfds` pour `select` : Linux borne de meme a sa table.
const SELECT_FD_MAX: i32 = crate::kernel::fd::LIMITE_FD as i32;

/// Ce qu'un canal repond quand on lui propose des octets.
pub enum Capacite {
    /// Octets acceptes -- et deja ecrits (0 = sature, ou pas assez de place
    /// pour une ecriture atomique).
    Place(usize),
    /// Plus personne ne lit : ecrire n'a plus de sens.
    Rompu,
}

/// Delai au-dela duquel une ecriture bloquante renonce, en millisecondes.
///
/// POSIX ferait attendre indefiniment. Ce noyau ne le peut pas honnetement :
/// une ecriture bloquee n'est reveillee par rien d'autre que l'ordonnanceur, et
/// un processus mono-thread qui remplit son propre tube s'y perdrait sans
/// qu'aucun signal ne puisse l'en sortir. On attend donc longtemps — assez pour
/// que tout lecteur normal ait eu la main plusieurs fois — puis on rend
/// `EAGAIN`. C'est une divergence assumee, et elle est visible : le programme
/// recoit une erreur au lieu de se figer.
const ATTENTE_ECRITURE_MS: u64 = 5_000;

/// Attend qu'un canal accepte des octets. `etat` juge la place ET ecrit, sous
/// le meme verrou (BOUCHAUD_TUBE_ATOMIQUE_V1) : `Place(n)` rend les `n`
/// octets ecrits, `Place(0)` fait attendre. Rend le nombre ecrit, ou l'erreur.
fn attends_place<F: Fn() -> Capacite>(etat: F, non_bloquant: bool) -> Result<usize, i64> {
    let echeance = crate::kernel::timer::monotonic_ns()
        .saturating_add(ATTENTE_ECRITURE_MS.saturating_mul(1_000_000));
    loop {
        let ticket = crate::kernel::fd::readiness_ticket();
        match etat() {
            // Ecrire dans un canal que plus personne ne lit n'a pas de sens :
            // Linux leve SIGPIPE et rend EPIPE. Faute de SIGPIPE ici, on rend
            // l'erreur — c'est ce que voit de toute facon un programme qui
            // ignore le signal, comme le font Python et Qt.
            Capacite::Rompu => return Err(-errno::EPIPE),
            Capacite::Place(place) if place > 0 => return Ok(place),
            Capacite::Place(_) => {}
        }
        if non_bloquant {
            return Err(-errno::EAGAIN);
        }
        if crate::kernel::timer::monotonic_ns() >= echeance {
            return Err(-errno::EAGAIN);
        }
        // Ceder la main est ce qui permet au lecteur de vider le canal : c'est
        // tout le mecanisme de contre-pression sur un noyau a un seul cœur.
        // BOUCHAUD_SMP_BLOCKING_IO_FIX_V1: une attente bloquante doit
        // marquer la tache Blocked afin que schedule() libere le BKL global
        // pendant que le producteur/consommateur progresse sur un autre CPU.
        crate::kernel::fd::wait_readiness(ticket, Some(echeance));
    }
}

/// Un descripteur accepte-t-il des octets ? (pour `poll`/`select`)
///
/// La reponse etait « toujours oui », ce qui privait tout protocole de sa
/// contre-pression : un producteur interrogeait `poll`, recevait un feu vert
/// permanent, et remplissait le tampon jusqu'a la memoire. Les canaux bornes
/// repondent maintenant selon leur place reelle.
// BOUCHAUD_P3_POLL_SANS_BKL_V1
//
// POURQUOI `current_process_local` ET NON `current_process`
// ---------------------------------------------------------
// `task::current_process()` commence par `smp_lock::enter()` : elle REPREND le
// gros verrou. Les quatre sondes de readiness ci-dessous l'appelaient chacune,
// une fois par descripteur et par tour de balayage.
//
// Sur le vrai Ladybird cela faisait, pour un `poll(7)` : 7 descripteurs x 4
// sondes = 28 prises par balayage, a ~2500 balayages par seconde. Tant que
// `poll` tenait lui-meme le verrou, elles etaient reentrantes -- donc peu
// couteuses mais invisibles. Des qu'on veut liberer `poll`, elles deviennent
// 70 000 acquisitions par seconde depuis zero, et la liberation coute plus
// qu'elle ne rapporte.
//
// `current_process_local()` rend le meme `Arc<Process>` depuis le bloc par-CPU,
// interruptions coupees, sans toucher `TASKS` ni le gros verrou. C'est la
// primitive qui manquait pour que le domaine de `poll` -- le verrou de la table
// des descripteurs, plus celui de chaque objet -- suffise vraiment.
//
// `None` signifie « pas de processus courant » : un fil noyau. Aucune de ces
// sondes n'a alors de descripteur a examiner.

/// Le processus courant, sans prendre le gros verrou.
/// Le genre du descripteur `fd` du processus courant, sans prendre de part
/// de l'`Arc<Process>` (BOUCHAUD_PROCESSUS_COURANT_SANS_ARC_V1) : `poll` en
/// interroge chaque descripteur quatre fois par passe. `None` : fil noyau,
/// ou descripteur absent.
/// BOUCHAUD_REVEIL_CIBLE_V1 : les objets dont l'etat decide de la
/// disponibilite de `fd`. Un descripteur sans objet nommable s'abonne a tout
/// (`CLE_TOUT`), comme avant ce mecanisme.
fn cles_du_fd(fd: i32, cles: &mut Vec<usize>) {
    use crate::kernel::fd::{cle_de, CLE_TOUT};
    match genre_du_fd(fd) {
        // Ferme ou invalide : `poll` le rend tout de suite (POLLNVAL/EBADF).
        None => {}
        Some(FdKind::Pty(p, _)) => cles.push(cle_de(&p)),
        Some(FdKind::Pipe(etat, _)) => cles.push(cle_de(&etat)),
        // Lisible par le canal entrant, inscriptible par le canal sortant.
        Some(FdKind::SocketPair(entree, sortie)) => {
            cles.push(cle_de(&entree));
            cles.push(cle_de(&sortie));
        }
        Some(FdKind::EventFd(etat)) => cles.push(cle_de(&etat)),
        Some(FdKind::Inotify(etat)) => cles.push(cle_de(&etat)),
        // Le temps decide (echeance de l'attente) ; une cle propre evite
        // l'abonnement universel.
        Some(FdKind::TimerFd(etat)) => cles.push(cle_de(&etat)),
        // Pompe par l'echeance de 2 ms (`readiness_deadline_ns`) : la pile
        // reseau n'avance que lorsqu'on l'interroge. Une cle propre.
        Some(FdKind::Socket(etat)) => cles.push(cle_de(&etat)),
        // Toujours prets.
        Some(FdKind::File(_)) | Some(FdKind::Dir(_)) => {}
        _ => cles.push(CLE_TOUT),
    }
}

fn genre_du_fd(fd: i32) -> Option<FdKind> {
    task::avec_processus_courant(|process| process.files.lock().get(fd).map(|desc| desc.kind.clone())).flatten()
}

fn genre_et_identite(fd: i32) -> Option<(FdKind, crate::kernel::fd::Identite)> {
    task::avec_processus_courant(|process| {
        process.files.lock().get(fd).map(|desc| (desc.kind.clone(), desc.identite()))
    }).flatten()
}

fn writable(fd: i32) -> bool {
    let Some(kind) = genre_du_fd(fd) else { return false };
    match kind {
        // Un tube dont plus personne ne lit est « pret » : l'ecriture doit
        // echouer tout de suite en EPIPE, pas attendre une place qui ne
        // servira jamais.
        //
        // BOUCHAUD_TUBE_ATOMIQUE_V1 : « pret » = une ecriture de PIPE_BUF
        // octets passe (semantique Linux). Une ecriture de n <= PIPE_BUF est
        // tout ou rien : annoncer POLLOUT des qu'il reste UN octet ferait
        // tourner une boucle d'evenements non bloquante entre POLLOUT et
        // EAGAIN, ses messages s'accumulant en memoire.
        FdKind::Pipe(state, false) => {
            let state = state.lock();
            state.readers == 0 || state.place() >= crate::kernel::fd::PIPE_BUF
        }
        FdKind::Pipe(_, true) => false,
        FdKind::Pty(p, c) => p.lock().inscriptible(c),
        FdKind::SocketPair(_, outbox) => {
            let canal = outbox.lock();
            canal.lecteurs == 0 || canal.place() >= crate::kernel::fd::PIPE_BUF
        }
        // BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : la file d'emission TCP est
        // bornee. Annoncer POLLOUT quand elle est pleine ferait tourner une
        // boucle d'evenements entre POLLOUT et EAGAIN.
        FdKind::Socket(state) => crate::kernel::abi::net::socket_inscriptible(&state),
        // Les autres n'ont pas de tampon borne : ils acceptent toujours.
        _ => true,
    }
}

/// Bits que le noyau rend sans qu'on les demande : `POLLHUP`, `POLLERR`.
///
/// La distinction n'est pas decorative. Cote **lecture**, un pair disparu est
/// une fin de fichier ordinaire : `POLLHUP` seul, et le `read` rendra 0. Cote
/// **ecriture**, c'est une erreur : le `write` rendra `EPIPE`, et `POLLERR`
/// l'annonce — sans quoi un producteur verrait `POLLOUT` (la place est libre,
/// puisque personne ne consomme) et croirait pouvoir continuer.
fn etat_pair(fd: i32) -> u32 {
    let Some(kind) = genre_du_fd(fd) else { return 0 };
    match kind {
        FdKind::Pty(p, c) if p.lock().perdu(c) => POLLHUP,
        FdKind::Pipe(state, true) if state.lock().writers == 0 => POLLHUP,
        FdKind::Pipe(state, false) if state.lock().readers == 0 => POLLHUP | POLLERR,
        FdKind::SocketPair(_, outbox) if outbox.lock().lecteurs == 0 => POLLHUP | POLLERR,
        FdKind::Socket(state) if crate::kernel::abi::net::socket_en_erreur(&state) => POLLHUP | POLLERR,
        _ => 0,
    }
}

/// Un descripteur est-il pret en lecture ?
fn readable(fd: i32) -> bool {
    let Some(kind) = genre_du_fd(fd) else { return false };
    match kind {
        FdKind::Pty(p, c) => p.lock().lisible(c),
        FdKind::Console => keyboard::has_pending(),
        FdKind::File(_)
        | FdKind::Dir(_)
        | FdKind::Zero
        | FdKind::Random
        | FdKind::Null
        | FdKind::Instantane(_) => true,
        // Un tube dont l'ecrivain a disparu est « pret » : la lecture rendra 0.
        // Le declarer bloque ferait tourner indefiniment une boucle `poll` qui
        // attend la fin de fichier.
        FdKind::Pipe(shared, true) => {
            let state = shared.lock();
            !state.buffer.is_empty() || state.writers == 0
        }
        // Interroger sans consommer : `poll` ne doit pas voler l'evenement au
        // `read` qui va suivre.
        // BOUCHAUD_C1_ENTREES_SANS_GROS_VERROU_V1
        //
        // Les deux branches d'entree prenaient le gros verrou : leur etat
        // vivait dans des `static mut` que rien d'autre ne protegeait. Il vit
        // maintenant derriere le verrou propre au sous-systeme d'entree, dont
        // la section critique est une traduction de scancode -- pas la machine
        // entiere pendant qu'un client interroge son clavier.
        //
        // `socket_readable` reste la seule branche du balayage a le prendre :
        // l'anneau e1000 est encore un etat global sans verrou.
        FdKind::InputKeyboard => {
            input::keyboard_pending()
        }
        FdKind::InputMouse => {
            input::mouse_pending()
        }
        FdKind::EventFd(state) => state.lock().counter > 0,
        FdKind::Inotify(etat) => etat.lock().instance.lisible(),
        FdKind::GpuTravail(travail) => crate::drivers::amd::clients::fini(travail),
        #[cfg(feature = "banc-gpu-venus")]
        FdKind::GpuFence(_) => true,
        FdKind::TimerFd(state) => {
            let mut state = state.lock();
            refresh_timerfd(&mut state);
            state.expirations > 0
        }
        FdKind::Socket(state) => {
            // Lot B7 : SocketState sous son verrou, dans `socket_readable`.
            crate::kernel::abi::net::socket_readable(&state)
        }
        FdKind::SocketPair(inbox, _) => !inbox.lock().octets.is_empty(),
        _ => false,
    }
}

/// Prochaine echeance a laquelle l'etat d'un objet peut changer sans notifier.
///
/// Les timerfd ont une vraie echeance. Les sockets inet gardent provisoirement
/// un coup de pompe court car le pilote e1000 masque encore ses IRQ RX; les
/// pipes, socketpair, eventfd et GUI restent, eux, purement event-driven.
fn readiness_deadline_ns(fd: i32) -> Option<u64> {
    let kind = genre_du_fd(fd)?;
    match kind {
        FdKind::TimerFd(state) => {
            let (mut deadline, periode) = { let s = state.lock(); (s.deadline, s.interval) };
            if deadline == 0 { return None; }
            let now_ticks = crate::kernel::timer::ticks();
            // Echu et pas lu : seule la periode suivante est un reveil a
            // venir. Rendre l'echeance passee faisait tourner a vide, sans
            // fin, une attente qui ne demande pas la lecture.
            if deadline <= now_ticks {
                if periode == 0 { return None; }
                deadline = deadline.saturating_add(((now_ticks - deadline) / periode + 1).saturating_mul(periode));
            }
            let remaining = deadline.saturating_sub(now_ticks);
            Some(crate::kernel::timer::monotonic_ns().saturating_add(
                remaining.saturating_mul(1_000_000_000 / crate::kernel::timer::TICKS_PER_SECOND),
            ))
        }
        FdKind::Socket(_) => Some(crate::kernel::timer::monotonic_ns().saturating_add(2_000_000)),
        // Le GPU ne previent pas de la fin d'un travail : la relire.
        FdKind::GpuTravail(_) => Some(crate::kernel::timer::monotonic_ns().saturating_add(500_000)),
        _ => None,
    }
}

fn plus_proche(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// `poll` / `ppoll` : `struct pollfd { int fd; short events; short revents; }`.
pub fn sys_poll(fds: u64, count: usize, timeout_ms: i32) -> i64 {
    // Comme Linux : pas plus d'entrees que de descripteurs possibles. Sans
    // borne, un balayage d'un million d'entrees tenait un coeur sans fin.
    if count > crate::kernel::fd::LIMITE_FD {
        return -errno::EINVAL;
    }
    let deadline_ns = if timeout_ms < 0 {
        None
    } else {
        Some(crate::kernel::timer::monotonic_ns()
            .saturating_add((timeout_ms as u64).saturating_mul(1_000_000)))
    };

    task::poll_phase_set(task::POLL_ENTREE, count as u64);
    let _signalable = task::AttenteSignalable::entre();
    let mut apres_reveil = false;
    loop {
        // BOUCHAUD_REVEIL_CIBLE_V1 : s'abonner aux objets surveilles, PUIS
        // prendre le ticket, PUIS balayer : un producteur qui passe entre le
        // balayage et le parking change la generation de NOTRE file.
        let mut cles = Vec::new();
        for index in 0..count {
            if let Some(octets) = user_read(fds.wrapping_add((index * 8) as u64), 4) {
                cles_du_fd(i32::from_le_bytes([octets[0], octets[1], octets[2], octets[3]]), &mut cles);
            }
        }
        let abonnement = crate::kernel::fd::Abonnement::new(cles);
        let ticket = abonnement.ticket();
        let mut attente_ns = deadline_ns;
        let mut ready = 0i64;
        for index in 0..count {
            // Le detail porte l'etape, le rang et le descripteur : « balayage »
            // sans eux ne dit ni LEQUEL bloque, ni a QUELLE instruction. Un
            // rang zero et un descripteur zero encodaient la meme valeur, et
            // c'est precisement celle qu'un gel de cent sept secondes a rendue.
            let etape = |etape: u32, fd: u32| {
                task::poll_phase_set(task::POLL_BALAYAGE, task::poll_detail(etape, index, fd));
            };
            etape(task::ETAPE_LIT_FD, task::FD_INCONNU);
            let base = fds.wrapping_add((index * 8) as u64);
            let fd = match user_read(base, 4) {
                Some(bytes) => i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                None => { task::poll_phase_set(task::POLL_HORS, 0); return -errno::EFAULT; }
            };
            etape(task::ETAPE_LIT_EVENTS, fd as u32);
            let events = match user_read(base.wrapping_add(4), 2) {
                Some(bytes) => u16::from_le_bytes([bytes[0], bytes[1]]) as u32,
                None => { task::poll_phase_set(task::POLL_HORS, 0); return -errno::EFAULT; }
            };
            let mut revents = 0u32;
            if fd >= 0 {
                attente_ns = plus_proche(attente_ns, readiness_deadline_ns(fd));
                etape(task::ETAPE_LISIBLE, fd as u32);
                if events & POLLIN != 0 && readable(fd) {
                    revents |= POLLIN;
                }
                etape(task::ETAPE_INSCRIPTIBLE, fd as u32);
                if events & POLLOUT != 0 && writable(fd) {
                    revents |= POLLOUT;
                }
                // `POLLHUP` et `POLLERR` ne se demandent pas : le noyau les
                // rend toujours. Un ecrivain dont le lecteur a ferme doit
                // l'apprendre de son `poll`, meme s'il n'a demande que
                // `POLLOUT` — sinon il boucle sur un canal mort.
                etape(task::ETAPE_ETAT_PAIR, fd as u32);
                revents |= etat_pair(fd);
            }
            if revents != 0 {
                ready += 1;
            }
            etape(task::ETAPE_REND_REVENTS, fd as u32);
            if !user_write(base.wrapping_add(6), &(revents as u16).to_le_bytes()) {
                task::poll_phase_set(task::POLL_HORS, 0);
                return -errno::EFAULT;
            }
        }
        if ready > 0 || deadline_ns.map_or(false, |d| crate::kernel::timer::monotonic_ns() >= d) {
            task::poll_phase_set(task::POLL_RETOUR, ready as u64);
            task::poll_phase_set(task::POLL_HORS, 0);
            return ready;
        }
        if apres_reveil {
            crate::kernel::fd::Abonnement::reveil_a_vide();
        }
        // BOUCHAUD_SIGNAL_INTERROMPT_POLL_V1 : rien de pret, un signal a
        // livrer -> EINTR, et `deliver_pending` lancera son gestionnaire au
        // retour. Sans cela, une boucle d'evenements au repos en `poll(-1)`
        // (LibCore) n'executait JAMAIS son gestionnaire de SIGCHLD.
        if task::signal_interrompt_attente() {
            task::poll_phase_set(task::POLL_RETOUR, 0);
            task::poll_phase_set(task::POLL_HORS, 0);
            return -errno::EINTR;
        }
        task::poll_phase_set(task::POLL_ATTENTE, 0);
        abonnement.attends(ticket, attente_ns);
        apres_reveil = true;
        task::poll_phase_set(task::POLL_REVEIL, 0);
    }
}

/// `select` / `pselect6` (BOUCHAUD_SELECT_TROIS_ENSEMBLES_V1).
///
/// L'ensemble d'ecriture etait ignore : qui attendait de pouvoir ecrire
/// recevait 0 a l'echeance, jamais « pret ». `unite_ns` est celle du second
/// champ du delai : microsecondes pour `select`, nanosecondes pour `pselect6`
/// (lues comme des microsecondes, 100 ms y duraient 100 s).
pub fn sys_select(
    nfds: i32,
    read_set: u64,
    write_set: u64,
    except_set: u64,
    timeout: u64,
    unite_ns: u64,
) -> i64 {
    if nfds < 0 {
        return -errno::EINVAL;
    }
    let deadline_ns = if timeout == 0 {
        None
    } else {
        let (Some(secondes), Some(fraction)) = (user_read_u64(timeout), user_read_u64(timeout.wrapping_add(8))) else {
            return -errno::EFAULT;
        };
        if secondes > i64::MAX as u64 || fraction > i64::MAX as u64 {
            return -errno::EINVAL;
        }
        let duree = secondes.saturating_mul(1_000_000_000).saturating_add(fraction.saturating_mul(unite_ns));
        Some(crate::kernel::timer::monotonic_ns().saturating_add(duree))
    };

    let _signalable = task::AttenteSignalable::entre();
    // Les ensembles DEMANDES, lus une fois : lecture, ecriture, exception.
    // Ils ne sont reecrits qu'au retour, jamais entre deux attentes.
    let nfds = nfds.min(SELECT_FD_MAX);
    let mots = (nfds as usize).div_ceil(64);
    let adresses = [read_set, write_set, except_set];
    let mut demandes = [alloc::vec![0u64; mots], alloc::vec![0u64; mots], alloc::vec![0u64; mots]];
    for (ensemble, adresse) in demandes.iter_mut().zip(adresses) {
        if adresse == 0 { continue; }
        for (mot, bits) in ensemble.iter_mut().enumerate() {
            match user_read_u64(adresse.wrapping_add((mot * 8) as u64)) {
                Some(valeur) => *bits = valeur,
                None => return -errno::EFAULT,
            }
        }
    }
    let demande = |ensemble: usize, fd: i32| demandes[ensemble][fd as usize / 64] & (1 << (fd % 64)) != 0;
    let surveilles: Vec<i32> = (0..nfds).filter(|fd| (0..3).any(|e| demande(e, *fd))).collect();
    loop {
        let mut cles = Vec::new();
        for fd in &surveilles {
            cles_du_fd(*fd, &mut cles);
        }
        let abonnement = crate::kernel::fd::Abonnement::new(cles);
        let ticket = abonnement.ticket();
        let mut attente_ns = deadline_ns;
        let mut ready = 0i64;
        let mut resultats = [alloc::vec![0u64; mots], alloc::vec![0u64; mots], alloc::vec![0u64; mots]];
        for &fd in &surveilles {
            if genre_du_fd(fd).is_none() {
                return -errno::EBADF;
            }
            attente_ns = plus_proche(attente_ns, readiness_deadline_ns(fd));
            // Comme Linux : un pair disparu rend lisible, une erreur rend
            // aussi inscriptible. Aucune donnee urgente n'existe ici :
            // l'ensemble d'exception revient vide.
            let pair = etat_pair(fd);
            let prets = [
                demande(0, fd) && (readable(fd) || pair & (POLLHUP | POLLERR) != 0),
                demande(1, fd) && (writable(fd) || pair & POLLERR != 0),
            ];
            for (ensemble, pret) in prets.into_iter().enumerate() {
                if pret {
                    resultats[ensemble][fd as usize / 64] |= 1 << (fd % 64);
                    ready += 1;
                }
            }
        }
        if ready > 0 || deadline_ns.map_or(false, |d| crate::kernel::timer::monotonic_ns() >= d) {
            for (ensemble, adresse) in resultats.iter().zip(adresses) {
                if adresse == 0 { continue; }
                for (mot, bits) in ensemble.iter().enumerate() {
                    user_write(adresse.wrapping_add((mot * 8) as u64), &bits.to_le_bytes());
                }
            }
            return ready;
        }
        // BOUCHAUD_SIGNAL_INTERROMPT_POLL_V1 (voir `sys_poll`).
        if task::signal_interrompt_attente() {
            return -errno::EINTR;
        }
        abonnement.attends(ticket, attente_ns);
    }
}

/// Ce qui distingue, pour EPOLLET, « encore pret » de « pret de nouveau ».
/// Se lit AVANT l'etat.
fn empreinte(kind: &FdKind) -> crate::kernel::fd::epoll_core::Empreinte {
    use crate::kernel::fd::{cle_de, epoll_core::Empreinte, generation, CLE_TOUT};
    let commune = |g: u64| Empreinte { entree: g, sortie: g };
    match kind {
        FdKind::Pty(p, _) => commune(generation(cle_de(p))),
        FdKind::Pipe(etat, _) => commune(generation(cle_de(etat))),
        FdKind::SocketPair(entree, sortie) => {
            // Le canal compte aussi : un `connect` local vient de le poser.
            let canal = |c| generation(cle_de(c)).wrapping_add((cle_de(c) as u64) << 20);
            Empreinte { entree: canal(entree), sortie: canal(sortie) }
        }
        FdKind::EventFd(etat) => commune(generation(cle_de(etat))),
        FdKind::Inotify(etat) => commune(generation(cle_de(etat))),
        // Linux ne rearme un timerfd qu'a sa relecture ou a `settime`.
        FdKind::TimerFd(etat) => commune(generation(cle_de(etat))),
        FdKind::Socket(etat) => crate::kernel::abi::net::socket_empreinte(etat),
        _ => commune(generation(CLE_TOUT)),
    }
}

/// `epoll_create` / `epoll_create1`.
pub fn sys_epoll_create(flags: u32) -> i64 {
    const EPOLL_CLOEXEC: u32 = 0o2000000;
    if flags & !EPOLL_CLOEXEC != 0 {
        return -errno::EINVAL;
    }
    let process = task::current_process();
    let mut desc = FileDesc::new(FdKind::Epoll(alloc::sync::Arc::new(
        crate::kernel::sync::SpinLock::new(crate::kernel::fd::epoll_core::Liste::new()),
    )));
    desc.cloexec = flags & EPOLL_CLOEXEC != 0;
    let fd = process.files.installe(desc);
    fd as i64
}

/// `epoll_ctl`.
pub fn sys_epoll_ctl(epfd: i32, operation: u32, fd: i32, event: u64) -> i64 {
    const EPOLL_CTL_ADD: u32 = 1;
    const EPOLL_CTL_DEL: u32 = 2;
    const EPOLL_CTL_MOD: u32 = 3;

    let (list, kind, identite) = match (genre_du_fd(epfd), genre_et_identite(fd)) {
        (Some(FdKind::Epoll(list)), Some((kind, identite))) if epfd != fd => (list, kind, identite),
        (Some(_), Some(_)) => return -errno::EINVAL,
        _ => return -errno::EBADF,
    };
    // Un fichier ordinaire n'a pas d'attente : Linux le refuse, et les
    // boucles d'evenements s'en servent pour le lire sans epoll.
    if matches!(kind, FdKind::File(_) | FdKind::Dir(_) | FdKind::DossierMonte(_) | FdKind::Instantane(_)) {
        return -errno::EPERM;
    }

    let (events, data) = if matches!(operation, EPOLL_CTL_ADD | EPOLL_CTL_MOD) {
        // `struct epoll_event` est *packed* sur x86-64 : events (4) puis
        // data (8) sans remplissage.
        match (user_read(event, 4), user_read_u64(event.wrapping_add(4))) {
            (Some(b), Some(data)) => (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), data),
            _ => return -errno::EFAULT,
        }
    } else {
        (0, 0)
    };
    let fait = match operation {
        EPOLL_CTL_ADD => list.lock().ajoute(fd, events, data, identite),
        EPOLL_CTL_MOD => list.lock().modifie(fd, events, data, identite),
        EPOLL_CTL_DEL => list.lock().retire(fd, &identite),
        _ => return -errno::EINVAL,
    };
    match fait {
        Ok(()) => {
            crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&list));
            0
        }
        Err(crate::kernel::fd::epoll_core::Refus::Existe) => -errno::EEXIST,
        Err(crate::kernel::fd::epoll_core::Refus::Absent) => -errno::ENOENT,
    }
}

/// `epoll_wait` / `epoll_pwait`.
pub fn sys_epoll_wait(epfd: i32, events: u64, max: i32, timeout_ms: i32) -> i64 {
    let list = match genre_du_fd(epfd) {
        Some(FdKind::Epoll(list)) => list,
        Some(_) => return -errno::EINVAL,
        None => return -errno::EBADF,
    };
    if max <= 0 {
        return -errno::EINVAL;
    }

    let deadline_ns = if timeout_ms < 0 {
        None
    } else {
        Some(crate::kernel::timer::monotonic_ns()
            .saturating_add((timeout_ms as u64).saturating_mul(1_000_000)))
    };

    let _signalable = task::AttenteSignalable::entre();
    loop {
        // La liste elle-meme est un objet : `epoll_ctl` la notifie, pour
        // qu'un descripteur ajoute pendant l'attente soit vu.
        //
        // BOUCHAUD_EPOLL_SANS_VERROU_TENU_V1 : la liste est COPIEE, puis le
        // verrou rendu, avant d'evaluer. `readable` peut prendre le verrou
        // d'un objet -- et, pour un socket, se garer -- et `user_write` peut
        // faire une faute de page : ni l'un ni l'autre sous un SpinLock.
        //
        // Revue #344 : la copie qui fixe l'abonnement est celle qu'on
        // balaie. Un `epoll_ctl` passe entre la copie et l'inscription ne
        // trouvait aucun abonne, et le descripteur ajoute n'etait pas dans
        // l'abonnement : relire APRES l'inscription, et recommencer si la
        // liste a change. Apres l'inscription, tout `epoll_ctl` nous reveille.
        let (abonnement, ticket, veilles) = loop {
            let (copie, version) = {
                let liste = list.lock();
                (liste.copie(), liste.version())
            };
            let mut cles = alloc::vec![crate::kernel::fd::cle_de(&list)];
            for v in copie.iter().filter(|v| v.armee()) {
                cles_du_fd(v.fd, &mut cles);
            }
            let abonnement = crate::kernel::fd::Abonnement::new(cles);
            let ticket = abonnement.ticket();
            if list.lock().version() == version {
                break (abonnement, ticket, copie);
            }
        };
        let mut attente_ns = deadline_ns;
        let mut written = 0usize;
        // Une inscription EPOLLONESHOT deja livree dort jusqu'a son MOD.
        for v in veilles.iter().filter(|v| v.armee()) {
            if written >= max as usize {
                break;
            }
            // Ferme, ou numero repris par un autre objet : plus surveille.
            let Some((kind, _)) = genre_et_identite(v.fd).filter(|(_, i)| *i == v.identite) else { continue };
            attente_ns = plus_proche(attente_ns, readiness_deadline_ns(v.fd));
            let empreinte = empreinte(&kind);
            let mut prets = etat_pair(v.fd);
            if v.voulu & POLLIN != 0 && readable(v.fd) {
                prets |= POLLIN;
            }
            if v.voulu & POLLOUT != 0 && writable(v.fd) {
                prets |= POLLOUT;
            }
            if v.voulu & crate::kernel::fd::epoll_core::EPOLLRDHUP != 0 && flux_termine(&kind) {
                prets |= crate::kernel::fd::epoll_core::EPOLLRDHUP;
            }
            let prets = list.lock().livre(v.fd, &v.identite, prets, empreinte);
            if prets != 0 {
                let base = events.wrapping_add((written * 12) as u64);
                user_write(base, &prets.to_le_bytes());
                user_write(base.wrapping_add(4), &v.donnee.to_le_bytes());
                written += 1;
            }
        }
        if written > 0 || deadline_ns.map_or(false, |d| crate::kernel::timer::monotonic_ns() >= d) {
            return written as i64;
        }
        // BOUCHAUD_SIGNAL_INTERROMPT_POLL_V1 (voir `sys_poll`).
        if task::signal_interrompt_attente() {
            return -errno::EINTR;
        }
        abonnement.attends(ticket, attente_ns);
    }
}

/// Le pair n'enverra plus rien (`EPOLLRDHUP`).
fn flux_termine(kind: &FdKind) -> bool {
    match kind {
        FdKind::Socket(etat) => crate::kernel::abi::net::socket_flux_termine(etat),
        FdKind::SocketPair(entree, _) => entree.lock().ecrivains == 0,
        _ => false,
    }
}

/// `eventfd2` : compteur de reveils partage entre threads.
pub fn sys_eventfd(initial: u32, flags: u32) -> i64 {
    use alloc::sync::Arc;
    use crate::kernel::sync::SpinLock;
    const EFD_SEMAPHORE: u32 = 1;
    const EFD_CLOEXEC: u32 = 0o2000000;
    let state = Arc::new(SpinLock::new(crate::kernel::fd::EventFdState {
        counter: initial as u64,
        semaphore: flags & EFD_SEMAPHORE != 0,
    }));
    let mut desc = FileDesc::new(FdKind::EventFd(state));
    desc.cloexec = flags & EFD_CLOEXEC != 0;
    let process = task::current_process();
    let fd = process.files.installe(desc);
    fd as i64
}

/// `inotify_init1` (BOUCHAUD_INOTIFY_V1).
pub fn sys_inotify_init(flags: u32) -> i64 {
    const IN_NONBLOCK: u32 = 0o4000;
    const IN_CLOEXEC: u32 = 0o2000000;
    if flags & !(IN_NONBLOCK | IN_CLOEXEC) != 0 {
        return -errno::EINVAL;
    }
    let Some(etat) = crate::fs::inotify::cree() else { return -errno::EMFILE };
    let mut desc = FileDesc::new(FdKind::Inotify(etat));
    desc.cloexec = flags & IN_CLOEXEC != 0;
    if flags & IN_NONBLOCK != 0 {
        desc.flags |= O_NONBLOCK;
    }
    let process = task::current_process();
    let fd = process.files.installe(desc);
    fd as i64
}

fn etat_inotify(fd: i32) -> Result<alloc::sync::Arc<crate::kernel::sync::SpinLock<crate::fs::inotify::Etat>>, i64> {
    match genre_du_fd(fd) {
        Some(FdKind::Inotify(e)) => Ok(e),
        Some(_) => Err(-errno::EINVAL),
        None => Err(-errno::EBADF),
    }
}

/// `inotify_add_watch`. La montre est posee SOUS le verrou VFS : le noeud ne
/// peut pas etre supprime puis recycle entre la resolution et la pose.
pub fn sys_inotify_add_watch(fd: i32, path_addr: u64, mask: u32) -> i64 {
    use crate::fs::inotify_core::IN_ONLYDIR;
    let etat = match etat_inotify(fd) {
        Ok(e) => e,
        Err(code) => return code,
    };
    let raw = match crate::kernel::abi::resolve_user_path(path_addr) {
        Some(path) => path,
        None => return -errno::EFAULT,
    };
    let path = match absolute_at(AT_FDCWD, raw.as_str(), true) {
        Ok(path) => path,
        Err(code) => return code,
    };
    // Le bac a sable juge la LECTURE du chemin, comme pour `open`.
    if let Err(code) = security_recheck_open(path.as_str(), 0) {
        return code;
    }
    let fs = ramfs::fs();
    let Some(node) = fs.resolve(path.as_str(), 0) else { return -errno::ENOENT };
    if node >= fs.nodes.len() || !fs.nodes[node].used {
        return -errno::ENOENT;
    }
    if mask & IN_ONLYDIR != 0 && fs.nodes[node].kind != NodeKind::Dir {
        return -errno::ENOTDIR;
    }
    if !fs.can(node, ramfs::PERM_R) {
        return -errno::EACCES;
    }
    let resultat = etat.lock().instance.ajoute(node, mask);
    match resultat {
        Ok(wd) => wd as i64,
        Err(code) => code,
    }
}

/// `inotify_rm_watch`.
pub fn sys_inotify_rm_watch(fd: i32, wd: i32) -> i64 {
    let etat = match etat_inotify(fd) {
        Ok(e) => e,
        Err(code) => return code,
    };
    let retiree = etat.lock().instance.retire(wd);
    if retiree { 0 } else { -errno::EINVAL }
}

/// `timerfd_create`.
pub fn sys_timerfd_create(flags: u32) -> i64 {
    use alloc::sync::Arc;
    use crate::kernel::sync::SpinLock;
    const TFD_CLOEXEC: u32 = 0o2000000;
    let state = Arc::new(SpinLock::new(crate::kernel::fd::TimerFdState {
        deadline: 0,
        interval: 0,
        expirations: 0,
    }));
    let mut desc = FileDesc::new(FdKind::TimerFd(state));
    desc.cloexec = flags & TFD_CLOEXEC != 0;
    let process = task::current_process();
    let fd = process.files.installe(desc);
    fd as i64
}

/// `timerfd_settime` : `struct itimerspec` = periode puis premiere echeance.
pub fn sys_timerfd_settime(fd: i32, flags: u32, new_value: u64, old_value: u64) -> i64 {
    const TFD_TIMER_ABSTIME: u32 = 1;
    let process = task::current_process();
    let state = match process.files.lock().get(fd) {
        Some(desc) => match &desc.kind {
            FdKind::TimerFd(state) => state.clone(),
            _ => return -errno::EINVAL,
        },
        None => return -errno::EBADF,
    };

    if old_value != 0 {
        let previous = state.lock();
        let remaining = previous
            .deadline
            .saturating_sub(crate::kernel::timer::ticks());
        write_itimerspec(old_value, previous.interval, remaining);
    }

    let interval_ns = match read_timespec_ns(new_value) {
        Some(value) => value,
        None => return -errno::EFAULT,
    };
    let value_ns = match read_timespec_ns(new_value + 16) {
        Some(value) => value,
        None => return -errno::EFAULT,
    };

    let cle = crate::kernel::fd::cle_de(&state);
    let mut state = state.lock();
    state.interval = crate::kernel::timer::ms_to_ticks(interval_ns / 1_000_000);
    state.expirations = 0;
    state.deadline = if value_ns == 0 {
        0 // desarmement
    } else if flags & TFD_TIMER_ABSTIME != 0 {
        // Echeance absolue sur l'horloge monotone.
        let target_ms = value_ns / 1_000_000;
        let now_ms = crate::kernel::timer::monotonic_ms();
        crate::kernel::timer::ticks()
            + crate::kernel::timer::ms_to_ticks(target_ms.saturating_sub(now_ms))
    } else {
        crate::kernel::timer::ticks()
            + crate::kernel::timer::ms_to_ticks(value_ns / 1_000_000).max(1)
    };
    drop(state);
    // Une attente deja endormie doit recalculer son echeance.
    crate::kernel::fd::notifie_cle(cle);
    0
}

/// `timerfd_gettime`.
pub fn sys_timerfd_gettime(fd: i32, out: u64) -> i64 {
    let process = task::current_process();
    let state = match process.files.lock().get(fd) {
        Some(desc) => match &desc.kind {
            FdKind::TimerFd(state) => state.clone(),
            _ => return -errno::EINVAL,
        },
        None => return -errno::EBADF,
    };
    let state = state.lock();
    let remaining = state.deadline.saturating_sub(crate::kernel::timer::ticks());
    write_itimerspec(out, state.interval, remaining);
    0
}

/// Lit un `struct timespec` et le convertit en nanosecondes.
fn read_timespec_ns(addr: u64) -> Option<u64> {
    let seconds = crate::kernel::abi::user_read_u64(addr)?;
    let nanos = crate::kernel::abi::user_read_u64(addr.wrapping_add(8))?;
    Some(seconds.saturating_mul(1_000_000_000).saturating_add(nanos))
}

/// Ecrit un `struct itimerspec` a partir de durees en ticks.
fn write_itimerspec(addr: u64, interval_ticks: u64, value_ticks: u64) {
    let per_second = crate::kernel::timer::TICKS_PER_SECOND;
    for (offset, ticks) in [(0u64, interval_ticks), (16, value_ticks)] {
        let seconds = ticks / per_second;
        let nanos = (ticks % per_second) * (1_000_000_000 / per_second);
        user_write(addr.wrapping_add(offset), &seconds.to_le_bytes());
        user_write(addr.wrapping_add(offset).wrapping_add(8), &nanos.to_le_bytes());
    }
}

// --- Statistiques de systeme de fichiers -------------------------------------

/// `statfs` / `fstatfs` : `struct statfs` de 120 octets (x86_64).
///
/// ## Pourquoi ce n'est pas un bouchon
///
/// Ladybird interroge l'espace disque par `statvfs`, et la glibc sert
/// `statvfs`/`fstatvfs` a partir de `statfs`/`fstatfs`. Le seul appelant du
/// portage est `LibHTTP/Cache/CacheIndex.cpp`, qui dimensionne le cache HTTP
/// sur l'espace **libre** :
///
///     auto disk_space = TRY(FileSystem::compute_disk_space(cache_directory));
///     auto maximum = compute_maximum_disk_cache_size(disk_space.free_bytes);
///
/// Rendre `0` ferait donc un cache de taille nulle, et rendre `ENOSYS` fait
/// echouer l'initialisation du cache. Les deux sont des reponses fausses, pas
/// une absence de reponse.
///
/// Sur Bouchaud le systeme de fichiers est en memoire vive : son espace libre
/// **est** la memoire libre. C'est ce que rend cette implementation, avec le
/// nombre reel de frames disponibles et le nombre reel de nœuds RAMFS encore
/// alloues. Aucune de ces valeurs n'est inventee.
///
/// ## Sous `/persist`, la borne est la ZONE
///
/// BOUCHAUD_PERSIST_CACHE_JETABLE_V1. Un chemin persistant n'a pas la memoire
/// vive pour limite : ce qui ne tient pas dans la zone du disque n'y sera
/// jamais ecrit. Annoncer la memoire libre (des gigaoctets) pour
/// `/persist/ladybird/cache` faisait dimensionner le cache HTTP a plusieurs
/// centaines de mebioctets, pour une zone qui en porte 64. `zone` porte donc
/// `(secteurs_utilises, secteurs_max, fichiers, fichiers_max)` quand une zone
/// existe : la taille et l'espace libre sont ceux de la zone, bornes par la
/// memoire libre (le contenu vit aussi en RAM), et les inodes sont les
/// entrees de sa table.
fn statfs_bytes(zone: Option<(u64, u64, usize, usize)>) -> [u8; 120] {
    const BLOC: u64 = 4096;
    let (_, frames_libres, frames_totales) = crate::kernel::vmm::frame_stats();
    let (mut frames_totales, mut frames_libres) = (frames_totales as u64, frames_libres as u64);
    let fs = crate::fs::ramfs::fs();
    let mut nœuds_utilises = fs.used_nodes() as u64;
    let mut nœuds_totaux = crate::fs::ramfs::MAX_NODES as u64;
    drop(fs);
    if let Some((utilises, max, fichiers, fichiers_max)) = zone {
        const SECTEUR: u64 = 512;
        let blocs_zone = max * SECTEUR / BLOC;
        let libres_zone = max.saturating_sub(utilises) * SECTEUR / BLOC;
        frames_totales = blocs_zone;
        frames_libres = libres_zone.min(frames_libres);
        nœuds_totaux = fichiers_max as u64;
        nœuds_utilises = (fichiers as u64).min(nœuds_totaux);
    }

    let mut buffer = [0u8; 120];
    // f_type : `RAMFS_MAGIC`, la valeur que Linux rend pour un tmpfs/ramfs.
    // Certains programmes s'en servent pour savoir qu'un chemin est volatil.
    buffer[0..8].copy_from_slice(&0x8584_58f6u64.to_le_bytes()); // f_type
    buffer[8..16].copy_from_slice(&BLOC.to_le_bytes()); // f_bsize
    buffer[16..24].copy_from_slice(&frames_totales.to_le_bytes()); // f_blocks
    buffer[24..32].copy_from_slice(&frames_libres.to_le_bytes()); // f_bfree
    buffer[32..40].copy_from_slice(&frames_libres.to_le_bytes()); // f_bavail
    buffer[40..48].copy_from_slice(&nœuds_totaux.to_le_bytes()); // f_files
    buffer[48..56].copy_from_slice(&(nœuds_totaux - nœuds_utilises).to_le_bytes()); // f_ffree
    // `f_fsid` ne fait que **huit** octets (deux entiers 32 bits), pas seize :
    // les champs suivants commencent donc a 64 et 72, et non a 72 et 80.
    // Decales, ils laissaient `f_namelen` a zero et faisaient passer 255 pour
    // `f_frsize` — or `compute_disk_space` calcule `f_bavail * f_frsize`, donc
    // l'espace libre etait annonce seize fois trop petit.
    // f_fsid (56..64) laisse a zero : un seul systeme de fichiers.
    buffer[64..72].copy_from_slice(&255u64.to_le_bytes()); // f_namelen
    buffer[72..80].copy_from_slice(&BLOC.to_le_bytes()); // f_frsize
    // f_flags (80..88) laisse a zero : aucun ST_RDONLY, ST_NOSUID ni ST_NOEXEC
    // n'est vrai ici, et 4096 s'y retrouvait par le meme decalage.
    buffer
}

/// `statfs(chemin, buf)`.
pub fn sys_statfs(path_addr: u64, out: u64) -> i64 {
    let path = match crate::kernel::abi::resolve_user_path(path_addr).map(|p| absolute(p, true)) {
        Some(Ok(path)) => path,
        Some(Err(code)) => return code,
        None => return -errno::EFAULT,
    };
    // Le chemin doit exister : c'est la seule difference observable avec
    // `fstatfs`, et un appelant qui teste un repertoire de cache absent doit
    // recevoir `ENOENT` plutot qu'une taille.
    if resolve(&path).is_none() && device_for_path(&path).is_none() {
        return -errno::ENOENT;
    }
    let zone = if sous_persist(&path) { crate::fs::persistance::occupation() } else { None };
    if user_write(out, &statfs_bytes(zone)) { 0 } else { -errno::EFAULT }
}

/// `/persist` lui-meme, ou un chemin dessous.
fn sous_persist(path: &str) -> bool {
    let racine = crate::fs::persistance::RACINE;
    path == racine || (path.starts_with(racine) && path.as_bytes().get(racine.len()) == Some(&b'/'))
}

/// `fstatfs(fd, buf)`.
pub fn sys_fstatfs(fd: i32, out: u64) -> i64 {
    let process = task::current_process();
    if process.files.lock().get(fd).is_none() {
        return -errno::EBADF;
    }
    // Le chemin d'un descripteur n'est pas suivi ici : la memoire vive est la
    // reponse vraie pour tout ce qui n'est pas sous `/persist`, et Ladybird
    // n'interroge l'espace libre que par chemin (`statvfs`).
    if user_write(out, &statfs_bytes(None)) { 0 } else { -errno::EFAULT }
}
