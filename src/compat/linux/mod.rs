//! ABI POSIX/Linux x86-64 : le contrat que voit une libc.
//!
//! Les numeros, les structures et les codes d'erreur sont **ceux de Linux
//! x86-64**, sans adaptation : c'est la condition pour executer un `musl`
//! statique non modifie, puis `ld.so`, puis une pile Qt. Un binaire compile
//! avec `musl-gcc` sur une machine Linux doit tourner ici sans recompilation.
//!
//! Le dispatch est appele par le stub d'entree (`arch::x86_64::usermode`) avec
//! la [`TrapFrame`] de la tache : `rax` porte le numero, `rdi/rsi/rdx/r10/r8/r9`
//! les arguments, et la valeur de retour repart dans `rax` — negative pour une
//! erreur (`-ENOENT`, ...), exactement comme Linux.
//!
//! Ce module est decoupe en trois : les numeros et constantes ([`nr`], [`errno`]),
//! les entrees/sorties sur descripteurs ([`file`]), et la memoire du processus
//! ([`mem`]).
//!
//! Process ownership is SMP-safe independently of the BKL: memory, descriptor,
//! signal, metadata and lifecycle state have distinct synchronization domains.
//! No domain guard may cross a blocking or scheduling boundary.

mod amdgpu;
pub mod errno;
pub mod file;
mod futex_op;
pub mod mem;
pub mod net;
mod publicites;
pub mod nr;
pub mod proc;
pub mod profil;
pub mod pty;
pub mod robuste;
pub mod shm;
pub mod verrous;
mod virtgpu;

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};

use crate::arch::x86_64::usermode::{self, TrapFrame};
use crate::kernel::task;

/// Compteur d'appels systeme, pour le diagnostic.
static SYSCALL_COUNT: AtomicU64 = AtomicU64::new(0);
/// Compteur PAR appel systeme.
///
/// Sortir un appel du gros verrou coute une preuve ; la depenser sur un appel
/// que personne n'emet ne fait rien gagner. Le premier lot A1 l'a montre en
/// chiffres : vingt-trois appels liberes, aucun gain mesurable, parce qu'ils
/// etaient rares. Choisir les suivants demande de savoir lesquels sont chauds,
/// et le savoir demande de compter.
///
/// Un `fetch_add` relaxe sur un tableau indexe par le numero : pas de verrou,
/// pas d'allocation, rien qui se voie dans une mesure. Les numeros Linux
/// x86-64 utilises par ce noyau vont jusqu'a 334 (`rseq`) ; au-dela, l'appel
/// est compte dans la derniere case, qui vaut « hors table ».
const SYSCALL_HITS_LEN: usize = 336;
static SYSCALL_HITS: [AtomicU32; SYSCALL_HITS_LEN] =
    [const { AtomicU32::new(0) }; SYSCALL_HITS_LEN];
/// Dernier appel systeme inconnu rencontre (numero), 0 si aucun.
static LAST_UNKNOWN: AtomicU64 = AtomicU64::new(0);
/// Ce que la trace des appels systeme laisse passer (commande `strace`).
///
/// `Echecs` existe parce que `Tous` est inutilisable sur un vrai programme :
/// un navigateur emet des millions d'appels, la sortie serie devient le facteur
/// limitant et le journal noie ce qu'on cherche. Or ce qu'on cherche est
/// presque toujours un appel qui a ECHOUE -- c'est ainsi qu'on relie un
/// « disk I/O error » cote application a la primitive OS qui manque.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Trace {
    Aucune,
    /// Seuls les appels qui rendent une erreur, hors attente ordinaire.
    Echecs,
    Tous,
}

static TRACE: AtomicU8 = AtomicU8::new(0);

/// Regle la trace des appels systeme.
pub fn set_trace_mode(mode: Trace) {
    TRACE.store(mode as u8, Ordering::Release);
}

/// Active ou desactive la trace complete.
pub fn set_trace(on: bool) {
    set_trace_mode(if on { Trace::Tous } else { Trace::Aucune });
}

/// Mode de trace courant.
pub fn trace_mode() -> Trace {
    match TRACE.load(Ordering::Acquire) {
        1 => Trace::Echecs,
        2 => Trace::Tous,
        _ => Trace::Aucune,
    }
}

/// La trace est-elle active, sous une forme ou une autre ?
pub fn trace_enabled() -> bool {
    trace_mode() != Trace::Aucune
}

/// Ce retour merite-t-il d'etre trace en mode `Echecs` ?
///
/// `EAGAIN` et `EINTR` ne sont pas des defaillances : ce sont les reponses
/// ordinaires d'une entree/sortie non bloquante et d'un appel interrompu par un
/// signal. Un navigateur en produit des milliers par seconde ; les tracer
/// reviendrait a retrouver le probleme du mode `Tous`.
fn echec_notable(resultat: i64) -> bool {
    resultat < 0 && resultat != -errno::EAGAIN && resultat != -errno::EINTR
}

/// Nombre d'appels systeme traites depuis le boot.
pub fn syscall_count() -> u64 {
    SYSCALL_COUNT.load(Ordering::Relaxed)
}

/// Compte cumule d'un numero d'appel systeme depuis le demarrage.
///
/// Le dernier index vaut « hors table » : tout numero au-dela de la table y
/// est compte, plutot que d'etre perdu.
pub fn appels_du_numero(numero: usize) -> u32 {
    SYSCALL_HITS[numero.min(SYSCALL_HITS_LEN - 1)].load(Ordering::Relaxed)
}

/// Les appels systeme les plus emis depuis le dernier releve.
///
/// # Pourquoi cette ligne existe
///
/// `[PROC-SAMPLE] name=WebContent cpu_pct=76 ctx_delta=4` dit qu'un processus
/// brule les trois quarts d'un coeur sans jamais changer de contexte. Il ne
/// dit pas A QUOI. Le noyau comptait deja chaque appel par numero, mais ce
/// compte n'etait lisible que par la commande interactive `syscalls` -- c'est
/// a dire au clavier, sur une machine dont le clavier ne repond pas.
///
/// Le releve ci-dessous porte des DELTAS : le cumul depuis le demarrage est
/// domine par le demarrage, et un navigateur qui se met a tourner en rond au
/// bout de deux minutes n'y deplace pas le classement.
pub fn log_profil_appels(maintenant_ns: u64) {
    let mut chauds = [profil::Chaud { numero: 0, appels: 0, eagain: 0 }; 12];
    let (poses, total) = profil::plus_chauds(&mut chauds, appels_du_numero);
    let fenetre_ns = profil::ferme_fenetre(maintenant_ns);
    if poses == 0 {
        return;
    }
    let mut ligne = alloc::string::String::from("[SYSCALL-TOP]");
    let _ = core::fmt::Write::write_fmt(
        &mut ligne,
        format_args!(
            " window_ns={} appels={} distincts={} cumul={}",
            fenetre_ns, total, poses, syscall_count(),
        ),
    );
    for chaud in &chauds[..poses] {
        let _ = core::fmt::Write::write_fmt(
            &mut ligne,
            format_args!(
                " {}={}/eagain={}",
                nr::name(chaud.numero), chaud.appels, chaud.eagain,
            ),
        );
    }
    crate::kernel::dmesg::log_fmt(format_args!("{}", ligne));
}

/// Dernier numero d'appel systeme non implemente (0 si aucun).
pub fn last_unknown() -> u64 {
    LAST_UNKNOWN.load(Ordering::Relaxed)
}

/// Point d'entree du dispatch : lit la trame, execute, ecrit le retour.
pub fn handle(frame: &mut TrapFrame) {
    SYSCALL_COUNT.fetch_add(1, Ordering::Relaxed);
    let (number, args) = frame.syscall_args();
    SYSCALL_HITS[(number as usize).min(SYSCALL_HITS_LEN - 1)].fetch_add(1, Ordering::Relaxed);
    // BOUCHAUD_COUT_APPELS_V1 : duree TSC, hors appels commutes (voir profil).
    let tache = task::current();
    let commutations = tache.context_switches.charge();
    let debut = crate::arch::x86_64::cpu::rdtsc();
    let result = dispatch(number, args, frame);
    profil::note_duree(
        number,
        crate::arch::x86_64::cpu::rdtsc().wrapping_sub(debut),
        tache.context_switches.charge() != commutations,
    );
    // UNE BOUCLE D'ATTENTE ACTIVE SE RECONNAIT A SA REPONSE, PAS A SON APPEL.
    //
    // `lire` emis un million de fois ne dit pas s'il y a du travail. `lire`
    // emis un million de fois dont 999 998 `EAGAIN` le dit : le processus
    // interroge un descripteur qui n'a rien, et recommence.
    if result == -errno::EAGAIN {
        profil::note_eagain(number);
    }
    match trace_mode() {
        Trace::Aucune => {}
        Trace::Tous => {
            crate::serial_println!(
                "[syscall] {} ({}) ({:#x}, {:#x}, {:#x}) = {}",
                number,
                nr::name(number),
                args[0],
                args[1],
                args[2],
                result
            );
        }
        Trace::Echecs => {
            if echec_notable(result) {
                crate::serial_println!(
                    "[syscall-echec] {} ({}) ({:#x}, {:#x}, {:#x}) = {} ({})",
                    number,
                    nr::name(number),
                    args[0],
                    args[1],
                    args[2],
                    result,
                    errno::name(-result)
                );
            }
        }
    }
    // `rt_sigreturn` a deja reecrit toute la trame : y remettre une valeur de
    // retour ecraserait le rax restaure.
    // sigsuspend a déjà construit la trame du gestionnaire en y sauvant
    // -EINTR. Garder son rax et ne pas empiler un second signal ici.
    let suspendu = matches!(number, nr::RT_SIGSUSPEND | nr::PAUSE) && result == -errno::EINTR;
    if number != nr::RT_SIGRETURN && !suspendu {
        frame.rax = result as u64;
    }

    // Preemption differee : le timer a pu marquer un besoin de commutation
    // pendant l'appel, ou l'appel a pu reveiller une tache plus prioritaire.
    // P13_ACTIVATION_MINIMALE_V1 : servie selon la regle de cession.
    task::sert_demande_differee();

    // Dernier moment ou la trame ring 3 est modifiable : c'est ici que se
    // livrent les signaux en attente.
    if !suspendu {
        proc::deliver_pending(frame);
    }
}

/// `rt_sigsuspend` / `pause` : attend qu'un signal arrive.
fn sys_sigsuspend(frame: &mut TrapFrame, set: Option<u64>) -> i64 {
    // BOUCHAUD_SIGMASQUE_PAR_FIL_V1 : masque du fil appelant.
    let fil = task::current();
    let saved = fil.masque_signaux.charge();
    if let Some(set) = set {
        let Some(mask) = user_read_u64(set) else { return -errno::EFAULT };
        fil.masque_signaux.range(crate::kernel::signal::SignalState::masque_permis(mask));
    }
    frame.rax = (-errno::EINTR) as u64;
    // BOUCHAUD_SIGSUSPEND_CONDAMNE_V1 : une tache condamnee (exit_group d'un
    // frere, kill du processus) reste PRETE ici -- elle cede et attend, elle
    // ne se bloque pas -- et le tueur la laisse donc mourir « a la frontiere »
    // (`action_tueur` : Pret -> Frontiere). Cette boucle ne rendait jamais la
    // main sans signal : la frontiere n'arrivait pas, et `exit_group` attendait
    // ce fil indefiniment (faute-multifil-probe : faute d'un frere, fil
    // principal en pause(), processus vivant 30 s jusqu'au SIGKILL du banc).
    // Condamnee, elle sort : la sortie d'appel systeme la retire.
    while !task::condamnee_courante() {
        if task::signal_pending() && proc::deliver_with_mask(frame, Some(saved)) {
            // Le retour de signal restaurera le masque initial. Le restaurer
            // ici rebloquait SIGCHLD avant sa livraison au shell.
            return -errno::EINTR;
        }
        task::yield_now();
        task::attends_interruption();
    }
    fil.masque_signaux.range(saved);
    -errno::EINTR
}

/// `setitimer` / `getitimer` : `struct itimerval` = periode puis echeance,
/// chacune en `struct timeval` (secondes puis microsecondes).
///
/// C'est par la que passe `alarm()` de musl — pas par l'appel `alarm`, qui
/// n'est donc jamais emis en pratique.
fn sys_setitimer(which: u32, new_value: u64, old_value: u64) -> i64 {
    const ITIMER_REAL: u32 = 0;
    if which != ITIMER_REAL {
        // Les minuteurs de temps CPU demanderaient une comptabilite par
        // processus que l'ordonnanceur ne tient pas.
        return -errno::ENOSYS;
    }
    if old_value != 0 {
        sys_getitimer(which, old_value);
    }
    if new_value == 0 {
        return 0;
    }
    let seconds = user_read_u64(new_value.wrapping_add(16)).unwrap_or(0);
    let micros = user_read_u64(new_value.wrapping_add(24)).unwrap_or(0);
    let deadline = if seconds == 0 && micros == 0 {
        0 // desarmement
    } else {
        crate::kernel::timer::ticks()
            .saturating_add(crate::kernel::timer::ms_to_ticks(seconds.saturating_mul(1000).saturating_add(micros / 1000)).max(1))
    };
    task::set_alarm(deadline);
    0
}

fn sys_getitimer(which: u32, out: u64) -> i64 {
    const ITIMER_REAL: u32 = 0;
    if which != ITIMER_REAL || out == 0 {
        return -errno::EINVAL;
    }
    let deadline = task::peek_alarm();
    let remaining_ticks = deadline.saturating_sub(crate::kernel::timer::ticks());
    let per_second = crate::kernel::timer::TICKS_PER_SECOND;
    // it_interval reste nul : les alarmes ne se repetent pas.
    user_write(out, &0u64.to_le_bytes());
    user_write(out.wrapping_add(8), &0u64.to_le_bytes());
    user_write(out.wrapping_add(16), &(remaining_ticks / per_second).to_le_bytes());
    user_write(out.wrapping_add(24), &((remaining_ticks % per_second) * (1_000_000 / per_second)).to_le_bytes());
    0
}

/// `alarm` : programme un `SIGALRM`.
fn sys_alarm(seconds: u32) -> i64 {
    let previous = task::set_alarm(if seconds == 0 {
        0
    } else {
        crate::kernel::timer::ticks() + seconds as u64 * crate::kernel::timer::TICKS_PER_SECOND
    });
    if previous == 0 {
        0
    } else {
        let now = crate::kernel::timer::ticks();
        (previous.saturating_sub(now) / crate::kernel::timer::TICKS_PER_SECOND) as i64
    }
}

/// Rend residente une plage utilisateur avant une copie noyau <-> userland.
///
/// Un page fault materiel n'a lieu que lorsque le CPU dereference directement
/// l'adresse virtuelle. `AddressSpace::read/write`, eux, traduisent les pages
/// manuellement : une page seulement promisee leur apparaissait donc absente et
/// les syscalls rendaient EFAULT. Copyin/copyout doit resoudre le meme backing
/// paresseux que le gestionnaire #PF.
///
/// `write=true` impose en plus PTE_WRITE : le noyau ne doit pas permettre a un
/// syscall d'ecrire dans une page que le processus lui-meme voit read-only.
/// Le processus courant, sans le gros verrou quand c'est possible.
///
/// `task::current_process()` passe par `task::current()`, donc par la table des
/// taches (il prenait le gros verrou, aujourd'hui supprime). Le domaine CPU-local
/// (`task::current_process_local`) rend le meme `Arc` sans rien verrouiller ;
/// il ne rend `None` que pour un fil noyau, cas ou l'on retombe sur le chemin
/// historique. Aucun comportement ne change : c'est le meme processus.
pub(crate) fn processus_courant() -> alloc::sync::Arc<task::Process> {
    match task::current_process_local() {
        Some(process) => process,
        None => task::current_process(),
    }
}

/// Le processus courant, PRETE pour la duree de `f` -- sans verrou ni part
/// d'`Arc` (BOUCHAUD_PROCESSUS_COURANT_SANS_ARC_V1, voir
/// `task::avec_processus_courant`). Meme processus que [`processus_courant`]
/// dans tous les cas, fil noyau compris : c'est celui de `current()`.
#[inline]
pub(crate) fn avec_processus<R>(f: impl FnOnce(&task::Process) -> R) -> R {
    f(&task::current().process)
}

fn fault_in_user_range(addr: u64, len: usize, write: bool) -> bool {
    if len == 0 {
        return true;
    }

    let last = match addr.checked_add(len as u64 - 1) {
        Some(last) => last,
        None => return false,
    };

    if !crate::kernel::vmm::is_user_range(addr, len as u64) {
        return false;
    }

    let page_size = crate::kernel::vmm::PAGE_SIZE;
    let mut page = addr & !(page_size - 1);
    let last_page = last & !(page_size - 1);

    loop {
        // Une seule prise de `mm` pour les deux questions, et aucune part
        // d'`Arc` (BOUCHAUD_PROCESSUS_COURANT_SANS_ARC_V1).
        let (present, writable) = avec_processus(|process| {
            let mut mm = process.mm.lock();
            (mm.space.translate(page).is_some(), mm.space.writable(page))
        });

        if !present {
            // BOUCHAUD_PAGE_ZERO_V1 : une lecture du noyau ne materialise pas
            // de frame privee ; une ecriture, si (puis casse la COW).
            let issue = if write {
                task::peuple_a_la_demande(page, false)
            } else {
                task::peuple_en_lecture(page)
            };
            if issue != task::FaultOutcome::Resolved {
                return false;
            }
            // La page vient d'etre peuplee : son droit d'ecriture se lit
            // maintenant, pas avant.
            if write && !avec_processus(|process| process.mm.lock().space.writable(page))
                && task::casse_cow_courant(page) != task::IssueCow::Resolue
            {
                return false;
            }
        } else if write && !writable {
            // BOUCHAUD_COW_V1 : une page partagee par `fork` est en lecture
            // seule tant qu'on n'y ecrit pas. Le noyau qui ecrit pour le
            // compte du processus casse la copie comme le ferait sa propre
            // ecriture -- jamais dans la frame de l'autre proprietaire.
            if task::casse_cow_courant(page) != task::IssueCow::Resolue {
                return false;
            }
        }

        if page == last_page {
            break;
        }
        page += page_size;
    }

    true
}

/// Copie une chaine C depuis l'espace utilisateur.
///
/// On avance page par page : demander arbitrairement 4096 octets d'avance
/// rejetterait une chaine parfaitement valide terminee juste avant une page
/// non mappee.
pub(crate) fn user_string(addr: u64) -> Option<String> {
    user_string_limitee(addr, 4096).ok()
}

// Les chemins gardent leur limite. execve transporte aussi des arguments
// longs, notamment le classpath développé par le lanceur Java.
fn user_string_limitee(addr: u64, limite: usize) -> Result<String, i64> {
    if addr == 0 {
        return Err(-errno::EFAULT);
    }

    let page_size = crate::kernel::vmm::PAGE_SIZE as usize;
    let mut bytes = Vec::new();
    let mut cursor = addr;

    while bytes.len() < limite {
        let in_page = (cursor as usize) & (page_size - 1);
        let room = page_size - in_page;
        let wanted = core::cmp::min(room, limite - bytes.len());

        let chunk = user_read(cursor, wanted).ok_or(-errno::EFAULT)?;
        if let Some(end) = chunk.iter().position(|&byte| byte == 0) {
            bytes.try_reserve(end).map_err(|_| -errno::ENOMEM)?;
            bytes.extend_from_slice(&chunk[..end]);
            return Ok(String::from_utf8(bytes).unwrap_or_else(|e| {
                String::from_utf8_lossy(e.as_bytes()).into_owned()
            }));
        }

        bytes.try_reserve(wanted).map_err(|_| -errno::ENOMEM)?;
        bytes.extend_from_slice(&chunk);
        cursor = cursor.checked_add(wanted as u64).ok_or(-errno::EFAULT)?;
    }

    Err(-errno::E2BIG)
}

/// Copie un tampon depuis l'espace utilisateur.
pub fn user_read(addr: u64, len: usize) -> Option<Vec<u8>> {
    if !fault_in_user_range(addr, len, false) {
        return None;
    }

    // BOUCHAUD_COPIE_BORNEE_V1 : la longueur vient de l'utilisateur ; une
    // allocation infaillible de `len` octets faisait paniquer le noyau quand
    // le tas n'avait pas de bloc contigu assez grand. Echec = `None`.
    let mut buffer = Vec::new();
    if buffer.try_reserve_exact(len).is_err() {
        return None;
    }
    buffer.resize(len, 0u8);
    if avec_processus(|process| process.mm.lock().space.read(addr, &mut buffer)) {
        Some(buffer)
    } else {
        None
    }
}

/// Copie un tampon vers l'espace utilisateur.
pub fn user_write(addr: u64, data: &[u8]) -> bool {
    if !fault_in_user_range(addr, data.len(), true) {
        return false;
    }

    avec_processus(|process| process.mm.lock().space.write_utilisateur(addr, data))
}

/// Ecrit une valeur 64 bits dans l'espace utilisateur.
pub fn user_write_u64(addr: u64, value: u64) -> bool {
    user_write(addr, &value.to_le_bytes())
}

/// Ecrit une valeur 32 bits dans l'espace utilisateur.
pub fn user_write_u32(addr: u64, value: u32) -> bool {
    user_write(addr, &value.to_le_bytes())
}

/// Lit une valeur 32 bits depuis l'espace utilisateur.
///
/// Symetrique de [`user_write_u32`] : les ioctls qui echangent un entier — le
/// reglage d'un flux audio, par exemple — lisent la demande puis reecrivent au
/// meme endroit ce que le pilote a reellement retenu.
pub fn user_read_u32(addr: u64) -> Option<u32> {
    let bytes = user_read(addr, 4)?;
    let mut value = [0u8; 4];
    value.copy_from_slice(&bytes);
    Some(u32::from_le_bytes(value))
}

/// Lit une valeur 64 bits depuis l'espace utilisateur.
pub fn user_read_u64(addr: u64) -> Option<u64> {
    let bytes = user_read(addr, 8)?;
    let mut value = [0u8; 8];
    value.copy_from_slice(&bytes);
    Some(u64::from_le_bytes(value))
}

/// Un argument `pid_t` (un `int` C), comme Linux le lit : les 32 bits du bas,
/// signes.
///
/// BOUCHAUD_ABI_PID_INT_V1. La glibc x86_64 range un argument `int` dans son
/// registre par un `mov` 32 bits (`TYPEFY`/`ARGIFY`, sysdep.h), qui met a ZERO
/// les 32 bits du haut : `waitpid(-1, ..)` arrive en `rdi = 0x00000000ffffffff`.
/// Linux tronque a `int` et lit -1 ; Bouchaud lisait `args[0] as i64`, soit
/// 4294967295, cherchait ce fils-la, ne le trouvait pas, et rendait 0 sous
/// WNOHANG. C'est ainsi que Ladybird (glibc) recevait bien SIGCHLD -- `[LB]
/// SIGCHLD_RECU waitpid=0`, run 37618172578 -- sans jamais recolter un rendu
/// mort, donc sans jamais le remplacer. musl etend le signe (`long`) : les
/// sondes musl ne pouvaient pas le voir.
#[inline]
fn arg_pid(valeur: u64) -> i64 {
    valeur as u32 as i32 as i64
}

/// Aiguillage principal.
fn dispatch(number: u64, args: [u64; 6], frame: &mut TrapFrame) -> i64 {
    use nr::*;
    // Avant de rien creer : `open` refuse ne laisse pas de fichier, `accept`
    // refuse laisse la connexion en file.
    if matches!(number, OPEN | OPENAT | ACCEPT | ACCEPT4)
        && avec_processus(|process| process.files.lock().plein())
    {
        return -errno::EMFILE;
    }
    match number {
        #[cfg(volume_rr_rust)]
        0x424f01 => crate::gui::connexion::demande(args[0], args[1] as usize),
        // --- Entrees / sorties ---
        READ => file::sys_read(args[0] as i32, args[1], args[2] as usize),
        WRITE => file::sys_write(args[0] as i32, args[1], args[2] as usize),
        OPEN => file::sys_openat(file::AT_FDCWD, args[0], args[1] as u32, args[2] as u32),
        OPENAT => file::sys_openat(args[0] as i32, args[1], args[2] as u32, args[3] as u32),
        CLOSE => file::sys_close(args[0] as i32),
        LSEEK => file::sys_lseek(args[0] as i32, args[1] as i64, args[2] as u32),
        READV => file::sys_readv(args[0] as i32, args[1], args[2] as usize),
        WRITEV => file::sys_writev(args[0] as i32, args[1], args[2] as usize),
        PREAD64 => file::sys_pread(args[0] as i32, args[1], args[2] as usize, args[3] as i64),
        PWRITE64 => file::sys_pwrite(args[0] as i32, args[1], args[2] as usize, args[3] as i64),
        SENDFILE => file::sys_sendfile(args[0] as i32, args[1] as i32, args[2], args[3] as usize),
        COPY_FILE_RANGE => file::sys_copy_file_range(
            args[0] as i32, args[1], args[2] as i32, args[3], args[4] as usize, args[5]),
        STAT => file::sys_stat_path(args[0], args[1], false),
        LSTAT => file::sys_stat_path(args[0], args[1], true),
        FSTAT => file::sys_fstat(args[0] as i32, args[1]),
        NEWFSTATAT => file::sys_newfstatat(args[0] as i32, args[1], args[2], args[3] as u32),
        STATX => file::sys_statx(args[0] as i32, args[1], args[2] as u32, args[3] as u32, args[4]),
        ACCESS => file::sys_faccessat(file::AT_FDCWD, args[0], args[1] as u32),
        FACCESSAT => file::sys_faccessat(args[0] as i32, args[1], args[2] as u32),
        READLINK => file::sys_readlinkat(file::AT_FDCWD, args[0], args[1], args[2] as usize),
        READLINKAT => file::sys_readlinkat(args[0] as i32, args[1], args[2], args[3] as usize),
        SYMLINK => file::sys_symlinkat(args[0], file::AT_FDCWD, args[1]),
        SYMLINKAT => file::sys_symlinkat(args[0], args[1] as i32, args[2]),
        GETDENTS64 => file::sys_getdents64(args[0] as i32, args[1], args[2] as usize),
        GETCWD => file::sys_getcwd(args[0], args[1] as usize),
        CHDIR => file::sys_chdir(args[0]),
        FCHDIR => file::sys_fchdir(args[0] as i32),
        FLOCK => file::sys_flock(args[0] as i32, args[1] as u32),
        MKDIR => file::sys_mkdir(args[0], args[1] as u32),
        MKDIRAT => file::sys_mkdirat(args[0] as i32, args[1], args[2] as u32),
        UNLINK => file::sys_unlink(args[0]),
        RMDIR => file::sys_rmdir(args[0]),
        UNLINKAT => file::sys_unlinkat(args[0] as i32, args[1], args[2] as u32),
        RENAME => file::sys_rename(args[0], args[1]),
        RENAMEAT => file::sys_renameat2(args[0] as i32, args[1], args[2] as i32, args[3], 0),
        RENAMEAT2 => file::sys_renameat2(args[0] as i32, args[1], args[2] as i32, args[3], args[4] as u32),
        // Le RAMFS actuel fusionne entree de repertoire et inode : il ne peut
        // pas representer deux noms pointant vers le meme inode sans refonte
        // de son modele. Retourner succes ou copier le contenu serait un faux
        // hardlink et casserait les garanties POSIX.
        LINK => -errno::ENOTSUP,
        // BOUCHAUD_XATTR_NON_PORTES_V1 : le RAMFS ne porte pas d'attributs
        // etendus. ENOTSUP est la reponse d'un tel systeme de fichiers, que
        // `cp -a` et `shutil.copy2` tolerent ; ENOSYS les faisait echouer.
        SETXATTR..=FREMOVEXATTR => -errno::ENOTSUP,
        // BOUCHAUD_INOTIFY_V1 : surveillance de fichiers (fs/inotify.rs).
        INOTIFY_INIT1 => file::sys_inotify_init(args[0] as u32),
        INOTIFY_INIT => file::sys_inotify_init(0),
        INOTIFY_ADD_WATCH => file::sys_inotify_add_watch(args[0] as i32, args[1], args[2] as u32),
        INOTIFY_RM_WATCH => file::sys_inotify_rm_watch(args[0] as i32, args[1] as i32),
        STATFS => file::sys_statfs(args[0], args[1]),
        FSTATFS => file::sys_fstatfs(args[0] as i32, args[1]),
        TRUNCATE => file::sys_truncate(args[0], args[1]),
        FTRUNCATE => file::sys_ftruncate(args[0] as i32, args[1] as usize),
        FALLOCATE => file::sys_fallocate(args[0] as i32, args[1] as u32, args[2] as i64, args[3] as i64),
        DUP => file::sys_dup(args[0] as i32),
        DUP2 => file::sys_dup2(args[0] as i32, args[1] as i32),
        // P17_POSIX_DUP3_FLAGS
        DUP3 => file::sys_dup3(args[0] as i32, args[1] as i32, args[2] as u32),
        PIPE => file::sys_pipe(args[0], 0),
        PIPE2 => file::sys_pipe(args[0], args[1] as u32),
        FCNTL => file::sys_fcntl(args[0] as i32, args[1] as u32, args[2]),
        IOCTL => file::sys_ioctl(args[0] as i32, args[1] as u64, args[2]),
        POLL => file::sys_poll(args[0], args[1] as usize, args[2] as i32),
        // `ppoll(fds, n, tmo_p, sigmask, sigsetsize)` : le delai est un
        // **pointeur sur timespec**, pas un nombre de millisecondes. Le prendre
        // pour une duree faisait attendre indefiniment toute boucle
        // d'evenements qui passe par `ppoll` — c'est le cas de Qt via la glibc,
        // et ses minuteries ne se declenchaient jamais.
        PPOLL => {
            let timeout = if args[2] == 0 {
                -1 // pointeur nul : attente sans limite
            } else {
                match timespec_ms(args[2]) {
                    Some(ms) => ms.min(i32::MAX as u64) as i32,
                    None => return -errno::EFAULT,
                }
            };
            file::sys_poll(args[0], args[1] as usize, timeout)
        }
        SELECT => file::sys_select(args[0] as i32, args[1], args[2], args[3], args[4], 1_000),
        PSELECT6 => file::sys_select(args[0] as i32, args[1], args[2], args[3], args[4], 1),
        EPOLL_CREATE => file::sys_epoll_create(0),
        EPOLL_CREATE1 => file::sys_epoll_create(args[0] as u32),
        EPOLL_CTL => file::sys_epoll_ctl(args[0] as i32, args[1] as u32, args[2] as i32, args[3]),
        EPOLL_WAIT | EPOLL_PWAIT => {
            file::sys_epoll_wait(args[0] as i32, args[1], args[2] as i32, args[3] as i32)
        }
        EVENTFD => file::sys_eventfd(args[0] as u32, 0),
        EVENTFD2 => file::sys_eventfd(args[0] as u32, args[1] as u32),
        TIMERFD_CREATE => file::sys_timerfd_create(args[1] as u32),
        TIMERFD_SETTIME => file::sys_timerfd_settime(args[0] as i32, args[1] as u32, args[2], args[3]),
        TIMERFD_GETTIME => file::sys_timerfd_gettime(args[0] as i32, args[1]),
        // `fsync` sur un fichier persistant ecrit reellement la zone du
        // disque ; ailleurs il ne coute rien, car un programme en emet sans
        // compter et le RAMFS n'a rien a vider.
        MEMFD_CREATE => file::sys_memfd_create(args[0], args[1] as u32),
        SHMGET => shm::sys_shmget(args[0] as i32, args[1], args[2] as u32),
        SHMAT => shm::sys_shmat(args[0] as i32, args[1], args[2] as u32),
        SHMCTL => shm::sys_shmctl(args[0] as i32, args[1] as u32, args[2]),
        SHMDT => shm::sys_shmdt(args[0]),
        // BOUCHAUD_PERSIST_COUPURE_V1 : un REPERTOIRE persistant aussi. Le
        // `fsync(repertoire)` qui suit un `rename` est ce qui rend le nouveau
        // nom durable (POSIX). Il rendait 0 sans rien ecrire : le banc de
        // coupure (tools/ci/run_coupure_persistance.sh) relisait, apres un
        // cycle ecrire/fsync/rename/fsync(dir) ACQUITTE, la version
        // precedente -- 3 coupures sur 6.
        FSYNC | FDATASYNC => {
            let noeud = match crate::kernel::task::current_process()
                .files.lock()
                .get(args[0] as i32)
                .map(|desc| desc.kind.clone())
            {
                Some(crate::kernel::fd::FdKind::File(idx))
                | Some(crate::kernel::fd::FdKind::Dir(idx)) => Some(idx),
                _ => None,
            };
            match noeud {
                Some(idx) if crate::fs::persistance::sous_racine(idx) => {
                    crate::kernel::partage::coherence_avant_lecture(idx);
                    if crate::fs::persistance::synchronise().is_err() { -5 } else { 0 }
                }
                Some(idx) if crate::fs::atelier::sous_racine(idx) => {
                    crate::kernel::partage::coherence_avant_lecture(idx);
                    if crate::fs::atelier::synchronise().is_err() { -5 } else { 0 }
                }
                _ => 0,
            }
        }
        // `sync` ecrit tout ce qui doit survivre a l'extinction.
        SYNC => {
            let atelier_ok = !crate::fs::durabilite::perte(&crate::fs::atelier::synchronise());
            if crate::fs::persistance::synchronise().is_err() || !atelier_ok { -5 } else { 0 }
        }
        UMASK => {
            let process = task::current_process();
            let mut metadata = process.metadata.lock();
            core::mem::replace(&mut metadata.umask, args[0] as u16 & 0o777) as i64
        }
        CHMOD => file::sys_chmod(args[0], args[1] as u32),
        UTIMENSAT => file::sys_utimensat(args[0] as i32, args[1], args[2], args[3] as u32),
        FCHMOD => file::sys_fchmod(args[0] as i32, args[1] as u32),
        FCHMODAT => file::sys_fchmodat(args[0] as i32, args[1], args[2] as u32, 0),
        FCHMODAT2 => file::sys_fchmodat(args[0] as i32, args[1], args[2] as u32, args[3] as u32),
        FCHOWN | CHOWN | LCHOWN => 0,
        FCHOWNAT => file::sys_fchownat(args[0] as i32, args[1], args[4] as u32),
        // capget / capset : aucune capacite Linux n'est modelisee ; Node et libuv
        // les interrogent au demarrage. On repond « aucune » plutot que ENOSYS.
        125 => { if args[1] != 0 { crate::kernel::abi::user_write(args[1], &[0u8; 24]); } 0 }
        126 => 0,

        // --- Memoire ---
        BRK => mem::sys_brk(args[0]),
        MMAP => mem::sys_mmap(args[0], args[1], args[2] as u32, args[3] as u32, args[4] as i32, args[5], None),
        MUNMAP => mem::sys_munmap(args[0], args[1]),
        MPROTECT => mem::sys_mprotect(args[0], args[1], args[2] as u32),
        MREMAP => mem::sys_mremap(args[0], args[1], args[2], args[3] as u32),
        MSYNC => mem::sys_msync(args[0], args[1], args[2] as u32),
        MADVISE => mem::sys_madvise(args[0], args[1], args[2] as i32),
        MLOCK | MUNLOCK | MLOCKALL | MUNLOCKALL => 0,

        // --- Processus, threads, ordonnancement ---
        // --- Identite : servie par le domaine CPU-local, sans le gros verrou --
        //
        // `task::identite_courante()` rend une COPIE (un entier, une part
        // d'`Arc`) lue dans le bloc par-CPU adresse par `GS` et dans
        // `CURRENT_PROCESS[cpu]`, tous deux publies par `install` sous le gros
        // verrou. La table des taches n'est pas touchee. Voir la preuve de
        // duree de vie sur `identite_courante`.
        //
        // Le repli sur `task::current()` couvre le fil noyau, qui n'a pas
        // d'identite utilisateur publiee ; aucun appel systeme ne vient de la,
        // mais rendre une valeur fausse serait pire que de reprendre le verrou.
        GETPID => match task::identite_courante() {
            Some(identite) => identite.process.pid as i64,
            None => task::current_process().pid as i64,
        },
        // BOUCHAUD_GETPPID_V1 : rendait 1 pour TOUS les processus. Un pere
        // vivant est rendu ; un pere mort ou deja recolte rend 1, comme apres
        // le rattachement d'un orphelin a init sous Linux.
        GETPPID => task::ppid_visible(task::current_process().parent) as i64,
        GETTID => match task::identite_courante() {
            Some(identite) => identite.tid as i64,
            None => task::current().tid as i64,
        },
        SET_TID_ADDRESS => {
            task::current_exclusif().clear_child_tid = args[0];
            task::current().tid as i64
        }
        SET_ROBUST_LIST => robuste::sys_set_robust_list(args[0], args[1]),
        GET_ROBUST_LIST => robuste::sys_get_robust_list(args[0] as i32, args[1], args[2]),
        // `rseq`, lui, doit etre **refuse**.
        //
        // Repondre « reussi » a ce qu'on n'implemente pas est pire que de
        // l'avouer : la glibc en conclut que sa zone est enregistree, pose son
        // `__rseq_size`, et lit ensuite un `cpu_id` que le noyau ne tient pas a
        // jour. Le chargeur dynamique s'y figeait sans un mot — c'est
        // exactement la ou s'arretait tout binaire glibc du monde reel, apres
        // avoir pourtant mappe la libc, monte le TLS et fait son RELRO.
        //
        // `ENOSYS` la fait retomber proprement sur son chemin sans rseq.
        RSEQ => -errno::ENOSYS,
        CLONE => proc_clone(args, frame),
        CLONE3 => proc_clone3(args, frame),
        FORK => proc::sys_fork(frame),
        // BOUCHAUD_VFORK_REEL_V1 : le fils partage la memoire ET la pile du
        // pere, suspendu jusqu'a l'`execve` ou la sortie du fils.
        VFORK => proc::sys_vfork(frame, proc::DemandeClone {
            flags: proc::CLONE_VM | proc::CLONE_VFORK,
            ..Default::default()
        }),
        EXECVE => proc::sys_execve(args[0], args[1], args[2]),
        EXIT => task::exit_current(args[0] as i32),
        EXIT_GROUP => task::exit_group(args[0] as i32),
        WAIT4 => proc::sys_wait4(arg_pid(args[0]), args[1], args[2] as u32, args[3]),
        SCHED_YIELD => {
            task::yield_now();
            0
        }
        FUTEX => sys_futex(args),
        NANOSLEEP => sys_nanosleep(args[0], args[1]),
        CLOCK_NANOSLEEP => sys_clock_nanosleep(args[0] as i32, args[1], args[2], args[3]),
        // `metadata` est un verrou a lui, sur le `Process` : son domaine ne
        // depend pas de la table des taches. L'`Arc` rendu par
        // `identite_courante` garantit que le `Process` vit encore.
        GETUID | GETEUID => match task::identite_courante() {
            Some(identite) => identite.process.metadata.lock().uid as i64,
            None => task::current_process().metadata.lock().uid as i64,
        },
        GETGID | GETEGID => match task::identite_courante() {
            Some(identite) => identite.process.metadata.lock().gid as i64,
            None => task::current_process().metadata.lock().gid as i64,
        },
        // Reel, effectif et sauve sont toujours egaux ici.
        GETRESUID | GETRESGID => {
            let id = avec_processus(|p| {
                let m = p.metadata.lock();
                if number == GETRESUID { m.uid } else { m.gid }
            });
            if args[..3].iter().all(|&a| user_write_u32(a, id)) { 0 } else { -errno::EFAULT }
        }
        // Conseil de lecture : rien a promettre, rien a refuser.
        FADVISE64 => 0,
        SETUID | SETGID => 0,
        // BOUCHAUD_GROUPES_PROCESSUS_V1 : vrais groupes et sessions.
        SETPGID => proc::sys_setpgid(arg_pid(args[0]), arg_pid(args[1])),
        SETSID => proc::sys_setsid(),
        GETPGRP => proc::sys_getpgid(0),
        GETPGID => proc::sys_getpgid(arg_pid(args[0])),
        GETSID => proc::sys_getsid(arg_pid(args[0])),
        SCHED_GETAFFINITY => {
            // BOUCHAUD_AFFINITE_VISIBLE_V1 : le vrai masque de la tache, borne
            // aux coeurs en ligne. Rendait 1 en dur : musl en deduisait UN
            // coeur, et dimensionnait chaque pool de fils a un fil.
            //
            // Linux rend la taille ecrite (un mot de 64 bits ici, MAX_CPUS
            // <= 64) et refuse un tampon trop petit pour la contenir.
            if (args[1] as usize) < 8 {
                return -errno::EINVAL;
            }
            let Some(masque) = task::masque_affinite_visible(args[0] as u32) else {
                return -errno::ESRCH;
            };
            if args[2] != 0 && !user_write(args[2], &masque.to_le_bytes()) {
                return -errno::EFAULT;
            }
            8
        }
        SCHED_SETAFFINITY | SCHED_SETSCHEDULER | SCHED_SETPARAM => 0,
        // `getcpu(cpu, node, tcache)` : le coeur ou tourne l'appelant, et son
        // noeud NUMA (un seul ici). Absent, la glibc rendait -1 a
        // `sched_getcpu()`, et HotSpot se repliait alors sur la page vsyscall
        // historique de Linux (0xffffffffff600800) -- qui n'existe pas ici :
        // faute de page au demarrage de toute JVM.
        GETCPU => {
            let coeur = crate::arch::x86_64::smp::cpu_index() as u32;
            if args[0] != 0 && !user_write(args[0], &coeur.to_le_bytes()) {
                return -errno::EFAULT;
            }
            if args[1] != 0 && !user_write(args[1], &0u32.to_le_bytes()) {
                return -errno::EFAULT;
            }
            0
        }
        // `setpriority(which, who, nice)` : le seul moyen pour un programme de
        // se declarer interactif. Le noyau n'a que deux classes, mais le signe
        // de `nice` suffit a les distinguer — et un programme portable n'a rien
        // de special a faire, `nice(-5)` marche ici comme ailleurs.
        //
        // Seule la valeur compte, pas la cible : `which`/`who` designent
        // toujours le processus courant faute de groupes de processus reels.
        SETPRIORITY => {
            let gentillesse = args[2] as i32;
            let voulue = if gentillesse < 0 {
                task::Priorite::Interactive
            } else {
                task::Priorite::Normale
            };
            task::pose_priorite(voulue);
            task::pose_gentillesse(gentillesse.clamp(-20, 19) as i8);
            0
        }
        GETPRIORITY => {
            // Linux decale la valeur rendue de 20 pour distinguer une erreur ;
            // musl la remet en place. On rend donc `20 - nice`.
            20 - task::gentillesse_courante() as i64
        }
        SCHED_GETPARAM => {
            if args[1] == 0 {
                return -errno::EINVAL;
            }
            if !user_write(args[1], &0u32.to_le_bytes()) {
                return -errno::EFAULT;
            }
            0
        }
        SCHED_GETSCHEDULER => 0,
        SCHED_GET_PRIORITY_MAX | SCHED_GET_PRIORITY_MIN => 0,
        PRCTL => 0,
        ARCH_PRCTL => sys_arch_prctl(args[0] as i32, args[1]),
        // Une seule personnalite : PER_LINUX (0). `0xffffffff` la lit.
        PERSONALITY => if matches!(args[0] as u32, 0 | u32::MAX) { 0 } else { -errno::EINVAL },
        CLOSE_RANGE => file::sys_close_range(args[0] as u32, args[1] as u32, args[2] as u32),
        // Le numero de signal n'est pas au meme rang selon l'appel :
        // kill(pid, sig), tkill(tid, sig), mais tgkill(tgid, tid, sig).
        KILL => proc::sys_kill(arg_pid(args[0]), args[1] as u32),
        TKILL => proc::sys_tkill(args[0] as u32, args[1] as u32),
        TGKILL => proc::sys_tgkill(args[0] as i32, args[1] as i32, args[2] as u32),

        // --- Signaux ---
        RT_SIGACTION => proc::sys_rt_sigaction(args[0] as u32, args[1], args[2]),
        RT_SIGPROCMASK => proc::sys_rt_sigprocmask(args[0] as i32, args[1], args[2]),
        RT_SIGRETURN => proc::sys_rt_sigreturn(frame),
        RT_SIGSUSPEND if args[1] != 8 => -errno::EINVAL,
        RT_SIGSUSPEND => sys_sigsuspend(frame, Some(args[0])),
        SIGALTSTACK => crate::kernel::signal::sys_sigaltstack(
            &mut task::current_exclusif().pile_signaux, frame.rsp, args[0], args[1],
        ),
        RT_SIGTIMEDWAIT if args[3] != 8 => -errno::EINVAL,
        RT_SIGTIMEDWAIT => proc::sys_sigtimedwait(args[0], args[1], args[2]),
        RT_SIGQUEUEINFO => proc::sys_sigqueueinfo(args[0] as i32, None, args[1] as u32, args[2]),
        RT_TGSIGQUEUEINFO => proc::sys_sigqueueinfo(args[0] as i32, Some(args[1] as i32), args[2] as u32, args[3]),
        RT_SIGPENDING => {
            let pending = task::current_process().signals.lock().pending
                | task::current().signaux_fil.load(Ordering::SeqCst);
            if args[0] != 0 && !user_write(args[0], &pending.to_le_bytes()) {
                -errno::EFAULT
            } else {
                0
            }
        }
        PAUSE => sys_sigsuspend(frame, None),
        ALARM => sys_alarm(args[0] as u32),
        SETITIMER => sys_setitimer(args[0] as u32, args[1], args[2]),
        GETITIMER => sys_getitimer(args[0] as u32, args[1]),

        // --- Sockets ---
        SOCKET => net::sys_socket(args[0] as u32, args[1] as u32, args[2] as u32),
        CONNECT => net::sys_connect(args[0] as i32, args[1], args[2] as usize),
        BIND => net::sys_bind(args[0] as i32, args[1], args[2] as usize),
        LISTEN => net::sys_listen(args[0] as i32, args[1] as i32),
        ACCEPT => net::sys_accept(args[0] as i32, args[1], args[2], 0),
        ACCEPT4 => net::sys_accept(args[0] as i32, args[1], args[2], args[3] as u32),
        SENDTO => net::sys_sendto(args[0] as i32, args[1], args[2] as usize, args[3] as u32, args[4], args[5] as usize),
        RECVFROM => net::sys_recvfrom(args[0] as i32, args[1], args[2] as usize, args[3] as u32, args[4], args[5]),
        SHUTDOWN => net::sys_shutdown(args[0] as i32, args[1] as u32),
        GETSOCKNAME => net::sys_getsockname(args[0] as i32, args[1], args[2], false),
        GETPEERNAME => net::sys_getsockname(args[0] as i32, args[1], args[2], true),
        SETSOCKOPT => net::sys_setsockopt(args[0] as i32, args[1] as u32, args[2] as u32, args[3], args[4] as usize),
        GETSOCKOPT => net::sys_getsockopt(args[0] as i32, args[1] as u32, args[2] as u32, args[3], args[4]),
        SOCKETPAIR => net::sys_socketpair(args[0] as u32, args[1] as u32, args[2] as u32, args[3]),
        SENDMSG => net::sys_sendmsg(args[0] as i32, args[1], args[2] as u32),
        RECVMSG => net::sys_recvmsg(args[0] as i32, args[1], args[2] as u32),
        SENDMMSG => net::sys_sendmmsg(args[0] as i32, args[1], args[2] as u32, args[3] as u32),
        RECVMMSG => net::sys_recvmmsg(args[0] as i32, args[1], args[2] as u32, args[3] as u32, args[4]),

        // --- Temps ---
        CLOCK_GETTIME => sys_clock_gettime(args[0] as i32, args[1]),
        CLOCK_GETRES => {
            // Resolution = un tick du PIT.
            let ns = 1_000_000_000 / crate::kernel::timer::TICKS_PER_SECOND;
            if args[1] != 0 {
                user_write(args[1], &0u64.to_le_bytes());
                user_write(args[1].wrapping_add(8), &ns.to_le_bytes());
            }
            0
        }
        GETTIMEOFDAY => {
            // BOUCHAUD_VDSO_V1 : a la microseconde, comme le vDSO. La
            // milliseconde tronquee mettait `gettimeofday` jusqu'a 1 ms en
            // retard sur `clock_gettime(CLOCK_REALTIME)` (appels-probe :
            // -145 a -167 us).
            let ns = realtime_ns();
            if args[0] != 0 {
                user_write(args[0], &(ns / 1_000_000_000).to_le_bytes());
                user_write(args[0].wrapping_add(8), &((ns % 1_000_000_000) / 1000).to_le_bytes());
            }
            0
        }
        TIME => {
            let seconds = unix_time();
            if args[0] != 0 {
                user_write(args[0], &seconds.to_le_bytes());
            }
            seconds as i64
        }
        TIMES => 0,
        GETRUSAGE => sys_getrusage(args[0] as i32, args[1]),

        // --- Informations systeme ---
        UNAME => sys_uname(args[0]),
        SYSINFO => sys_sysinfo(args[0]),
        GETRLIMIT => sys_prlimit(0, args[0], 0, args[1]),
        PRLIMIT64 => sys_prlimit(args[0] as u32, args[1], args[2], args[3]),
        // `setrlimit(resource, new)` : meme traitement que `prlimit64`, avec les
        // arguments decales d'un cran et pas d'ancienne valeur a rendre.
        SETRLIMIT => sys_prlimit(0, args[0], args[1], 0),
        GETRANDOM => sys_getrandom(args[0], args[1] as usize),
        SYSLOG => 0,
        MEMBARRIER => 0,

        _ => {
            LAST_UNKNOWN.store(number, Ordering::Relaxed);
            // Le numero seul ne dit pas *qui* appelle, et c'est la seule chose
            // qui permette de decider entre implementer la vraie semantique et
            // documenter pourquoi l'appel est facultatif. `frame.rip` est
            // l'adresse de retour ring 3 sauvegardee par `syscall` ; les
            // binaires Ladybird sont des PIE statiques charges a
            // `user_load_base()`, donc la difference est directement un
            // deplacement dans le fichier :
            //
            //     addr2line -f -C -e WebContent <offset>
            //
            // Un programme peut insister des milliers de fois par seconde :
            // les premiers, puis chaque puissance de deux.
            // (La derniere case est commune aux grands numeros : jamais tus.)
            let fois = SYSCALL_HITS.get(number as usize).map_or(0, |n| n.load(Ordering::Relaxed));
            if (number as usize) < SYSCALL_HITS_LEN - 1 && fois > 16 && !fois.is_power_of_two() {
                return -errno::ENOSYS;
            }
            let base = crate::kernel::vmm::user_load_base();
            let offset = frame.rip.wrapping_sub(base);
            crate::serial_println!(
                "[syscall] non implemente : {} ({}) fois={} appelant={} rip={:#x} offset={:#x}",
                number,
                nr::name(number),
                fois,
                task::current_process().metadata.lock().name,
                frame.rip,
                offset
            );
            -errno::ENOSYS
        }
    }
}

/// Ancrage de l'horloge murale : (secondes Unix, ticks) releves au premier
/// appel. Voir [`realtime_ms`].
/// Ancre de l'horloge murale : la seconde RTC lue une fois, et le tick auquel
/// elle a ete lue.
///
/// C'etait un `static mut Option<(u64, u64)>` initialise paresseusement. Tant
/// que `clock_gettime` s'executait sous le gros verrou, un seul CPU pouvait y
/// etre a la fois. Le liberer expose la course : deux CPU lisent `None`,
/// appellent tous deux la RTC, et se marchent dessus sur une paire de 128 bits
/// qui n'a rien d'atomique. Un `Option` a moitie ecrit lu par un troisieme CPU
/// n'est pas une valeur approximative, c'est un comportement indefini.
///
/// Deux atomiques et un drapeau : le premier qui pose l'ancre gagne, les autres
/// jettent la leur et lisent la sienne. Tout le monde voit donc la MEME ancre,
/// ce qui est la vraie exigence -- une horloge murale qui differe d'un CPU a
/// l'autre reculerait a chaque migration.
static EPOCH_SECONDS: AtomicU64 = AtomicU64::new(0);
// L'ANCRE NANOSECONDE, POSEE AU MEME INSTANT QUE LA SECONDE RTC.
//
// Les deux horloges du noyau ne sont pas la meme : `ticks()` compte les IRQ0
// du PIT, `monotonic_ns()` lit le TSC. Sous charge, le PIT prend du retard --
// c'est precisement pour cela que l'horloge monotone ne s'appuie pas sur lui.
// Convertir l'ancre en ticks vers des nanosecondes ferait donc AVANCER
// l'horloge murale de tout le retard accumule par le PIT.
static EPOCH_MONO_NS: AtomicU64 = AtomicU64::new(0);
static EPOCH_POSEE: AtomicU8 = AtomicU8::new(0);

/// Lit la RTC et la convertit en secondes depuis l'epoch Unix.
fn rtc_seconds() -> u64 {
    let now = crate::arch::x86_64::rtc::now_utc();
    days_from_civil(now.year as i64, now.month as i64, now.day as i64) as u64 * 86400
        + now.hour as u64 * 3600
        + now.minute as u64 * 60
        + now.second as u64
}

/// Horloge murale en millisecondes depuis l'epoch Unix.
///
/// La RTC ne donne que des secondes entieres. S'en contenter rendrait toute
/// echeance sub-seconde inexploitable : un programme qui lit l'heure, y ajoute
/// 200 ms et attend jusque-la verrait une horloge figee pendant une seconde
/// entiere, puis un saut. On ancre donc la seconde RTC une fois pour toutes, et
/// on y ajoute le temps ecoule mesure par le timer — ce qui donne la
/// milliseconde et, accessoirement, une horloge qui ne recule jamais.
pub fn realtime_ms() -> u64 {
    // BOUCHAUD_HORLOGE_MURALE_UNIQUE_V1 : UNE horloge murale, celle de
    // `realtime_ns` (ancree sur l'horloge monotone). Celle-ci comptait les
    // ticks du PIT pendant que `clock_gettime(CLOCK_REALTIME)` et
    // `nanosleep` lisaient le TSC : les dates de fichier (`unix_time`) et le
    // temps des programmes divergeaient. Run 37654178128 (os-primitives sous
    // KVM) : apres sleep(1), ecrire dans un fichier ne faisait pas avancer sa
    // st_mtime (1791391630 -> 1791391630, MTIME_STABLE_ECHEC).
    realtime_ns() / 1_000_000
}

/// Pose l'ancre de l'horloge murale (seconde RTC, ticks et horloge monotone
/// au meme instant), une fois.
fn pose_ancre_murale() {
    if EPOCH_POSEE.load(Ordering::Acquire) == 0 {
        let seconds = rtc_seconds();
        // Les deux valeurs sont publiees AVANT le drapeau ; le drapeau est lu
        // en `Acquire` : personne ne peut voir le drapeau leve sur une ancre
        // incomplete. Le perdant du `compare_exchange` jette simplement sa
        // lecture RTC.
        if EPOCH_POSEE
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            EPOCH_SECONDS.store(seconds, Ordering::Relaxed);
            EPOCH_MONO_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Relaxed);
            EPOCH_POSEE.store(2, Ordering::Release);
            // BOUCHAUD_VDSO_V1 : l'horloge murale du vDSO suit l'ancre.
            crate::kernel::vdso::publie();
        }
        while EPOCH_POSEE.load(Ordering::Acquire) != 2 {
            core::hint::spin_loop();
        }
    }
}

/// Horloge murale en NANOSECONDES depuis l'epoch Unix.
///
/// La seconde RTC ancree sur l'horloge monotone nanoseconde, qui est lue au
/// TSC. C'est ce qu'attend `clock_gettime` : un `timespec` dont le champ des
/// nanosecondes veut dire quelque chose ; `realtime_ms` et `unix_time` en
/// derivent.
pub fn realtime_ns() -> u64 {
    pose_ancre_murale();
    let base_seconds = EPOCH_SECONDS.load(Ordering::Relaxed);
    let base_ns = EPOCH_MONO_NS.load(Ordering::Relaxed);
    let ecoule_ns = crate::kernel::timer::monotonic_ns().saturating_sub(base_ns);
    base_seconds
        .saturating_mul(1_000_000_000)
        .saturating_add(ecoule_ns)
}

/// L'horloge murale SI son ancre est deja posee, sans jamais la poser.
///
/// BOUCHAUD_PREFIXE_SANS_CMOS_V1 : le prefixe de chaque ligne du journal lisait
/// la RTC -- une trentaine d'acces aux ports CMOS 0x70/0x71 (index PUIS donnee,
/// sans verrou), plus l'attente du bit de mise a jour, jusqu'a ~2 ms une fois
/// par seconde. Sous le jeton, ces lectures etaient serialisees ; la console
/// asynchrone construit le prefixe hors du jeton, sur plusieurs coeurs a la
/// fois. Le journal lit donc l'horloge ancree, et la RTC seulement tant que
/// l'ancre n'existe pas (il ne la pose pas : tres tot au demarrage, l'horloge
/// monotone n'est pas encore celle qui doit porter l'heure de toute la session).
pub fn realtime_ns_ancree() -> Option<u64> {
    if EPOCH_POSEE.load(Ordering::Acquire) != 2 {
        return None;
    }
    let base_seconds = EPOCH_SECONDS.load(Ordering::Relaxed);
    let base_ns = EPOCH_MONO_NS.load(Ordering::Relaxed);
    let ecoule_ns = crate::kernel::timer::monotonic_ns().saturating_sub(base_ns);
    Some(base_seconds.saturating_mul(1_000_000_000).saturating_add(ecoule_ns))
}

/// BOUCHAUD_VDSO_V1 : `realtime = monotone + decalage`, si l'ancre est posee.
/// Meme valeur que `realtime_ns` pour toute lecture apres l'ancrage.
pub fn decalage_mural_ns() -> Option<i64> {
    if EPOCH_POSEE.load(Ordering::Acquire) != 2 {
        return None;
    }
    let base_seconds = EPOCH_SECONDS.load(Ordering::Relaxed) as i64;
    let base_ns = EPOCH_MONO_NS.load(Ordering::Relaxed) as i64;
    Some(base_seconds.saturating_mul(1_000_000_000).saturating_sub(base_ns))
}

/// Secondes depuis l'epoch Unix.
pub fn unix_time() -> u64 {
    realtime_ms() / 1000
}

/// Jours ecoules depuis 1970-01-01 (algorithme de Howard Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

/// `clock_gettime` : horloge murale ou monotone.
fn sys_clock_gettime(clock: i32, out: u64) -> i64 {
    const CLOCK_REALTIME: i32 = 0;
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    const CLOCK_REALTIME_COARSE: i32 = 5;
    const CLOCK_REALTIME_ALARM: i32 = 8;

    // Les horloges de temps **processeur** ne sont pas des horloges murales, et
    // les confondre avec le temps monotone — ce que faisait ce code — rend
    // impossible la seule mesure qui distingue une attente qui dort d'une
    // attente qui brule un cœur : les deux durent la meme chose au mur, pas du
    // tout la meme chose en processeur.
    //
    // Le noyau compte deja, par echantillonnage a chaque IRQ0. Il suffisait de
    // le dire a l'espace utilisateur.
    // BOUCHAUD_HORLOGE_NANOSECONDE_V1
    //
    // LA MILLISECONDE ETAIT UN PLANCHER, ET ELLE SE VOYAIT
    //
    // Cet appel calculait un nombre de MILLISECONDES puis le rendait comme un
    // `timespec` : le champ des nanosecondes etait donc toujours un multiple
    // d'un million, et l'horloge avancait par marches d'une milliseconde.
    //
    // Une boucle d'evenements qui mesure une duree ecoulee y lit zero pour
    // tout ce qui dure moins d'une milliseconde -- et une boucle qui attend
    // que le temps avance y tourne a vide pendant toute la marche. Le releve
    // physique du 12 septembre montre exactement cela : `WebContent` a
    // `cpu_pct=21` avec `ctx_delta=3` -- vingt et un pour cent de processeur
    // pour TROIS changements de contexte en trente secondes. Un processus qui
    // travaille change de contexte ; celui-la tournait sur place.
    //
    // L'horloge monotone du noyau est lue au TSC et a toute la resolution
    // qu'il faut. Il suffisait de ne pas la jeter.
    let ns = match clock {
        CLOCK_REALTIME | CLOCK_REALTIME_COARSE | CLOCK_REALTIME_ALARM => realtime_ns(),
        CLOCK_PROCESS_CPUTIME_ID | CLOCK_THREAD_CPUTIME_ID => {
            // Seule branche de cet appel qui parcourt la table des taches.
            // Elle prenait le gros verrou pour cela ; elle n'en a plus besoin :
            // le registre se lit sans verrou, et `ticks_cpu` est atomique comme
            // les autres champs qu'un CPU ecrit et qu'un autre lit.
            let pid = crate::kernel::task::current_process().pid;
            // Le temps PROCESSEUR est compte par echantillonnage a chaque
            // IRQ0 : sa granularite est la milliseconde, et pretendre le
            // contraire serait inventer des chiffres.
            crate::kernel::task::cpu_time_ms(pid).saturating_mul(1_000_000)
        }
        _ => crate::kernel::timer::monotonic_ns(),
    };
    if out == 0 {
        return -errno::EFAULT;
    }
    let seconds = ns / 1_000_000_000;
    let nanos = ns % 1_000_000_000;
    if !user_write(out, &seconds.to_le_bytes()) || !user_write(out.wrapping_add(8), &nanos.to_le_bytes()) {
        return -errno::EFAULT;
    }
    0
}

/// Lit un `struct timespec` utilisateur et le convertit en millisecondes.
///
/// # UNE DUREE DEMANDEE N'EST JAMAIS ARRONDIE A ZERO
///
/// La division tronquait : `nanosleep(500 us)` rendait zero milliseconde,
/// `dors_ms(0)` rendait la main sans dormir, et un programme qui s'endort en
/// boucle pour quelques centaines de microsecondes tournait a plein regime
/// sans jamais changer de contexte. C'est la signature relevee sur la machine
/// le 12 septembre : `WebContent cpu_pct=21 ctx_delta=3`.
///
/// C'est aussi une faute de contrat : POSIX garantit qu'un sommeil dure AU
/// MOINS ce qu'on a demande. Rendre la main immediatement dort moins que
/// demande ; arrondir au tick superieur dort un peu plus, ce qui est permis.
fn timespec_ms(addr: u64) -> Option<u64> {
    if addr == 0 {
        return None;
    }
    let seconds = user_read_u64(addr)?;
    let nanos = user_read_u64(addr.wrapping_add(8))?;
    let total_ns = seconds.saturating_mul(1_000_000_000).saturating_add(nanos);
    if total_ns == 0 {
        return Some(0);
    }
    Some(total_ns.div_ceil(1_000_000).max(1))
}

/// Lit un `struct timespec` utilisateur, en nanosecondes EXACTES.
///
/// BOUCHAUD_SOMMEIL_NS_V1 : les sommeils (`nanosleep`, `clock_nanosleep`)
/// arrondissaient la duree au millieme SUPERIEUR (`timespec_ms`) puis
/// l'echeance n'etait vue qu'au tick : un sommeil de 15,2 ms durait au moins
/// 16 ms, puis jusqu'au tick suivant. Run 38645396730 (KVM, sonde
/// d'ordonnanceur, periode 16 ms) : retard au repos median 1,3 ms, p95
/// 1,9 ms -- plus que sous charge (0,6 / 1,0 ms) ; la sonde concluait
/// « charge sans effet mesurable » a toutes les topologies. Une duree non
/// nulle reste non nulle (POSIX : dormir AU MOINS la duree demandee) ; une
/// duree nulle reste nulle.
fn timespec_ns(addr: u64) -> Option<u64> {
    if addr == 0 {
        return None;
    }
    let seconds = user_read_u64(addr)?;
    let nanos = user_read_u64(addr.wrapping_add(8))?;
    Some(seconds.saturating_mul(1_000_000_000).saturating_add(nanos))
}

/// `nanosleep` : la duree demandee est toujours **relative**.
fn sys_nanosleep(request: u64, remain: u64) -> i64 {
    let reste = dors_ns(timespec_ns(request).unwrap_or(0));
    ecrit_reste(remain, reste)
}

/// Ecrit `remain` (le temps non dormi) et rend EINTR si le sommeil a ete
/// interrompu par un signal, 0 sinon. BOUCHAUD_SOMMEIL_SIGNAL_V1.
fn ecrit_reste(remain: u64, reste_ns: Option<u64>) -> i64 {
    let ns = reste_ns.unwrap_or(0);
    if remain != 0 {
        user_write(remain, &(ns / 1_000_000_000).to_le_bytes());
        user_write(remain.wrapping_add(8), &(ns % 1_000_000_000).to_le_bytes());
    }
    if reste_ns.is_some() { -errno::EINTR } else { 0 }
}

/// `clock_nanosleep(clockid, flags, request, remain)`.
///
/// Meme piege que `FUTEX_WAIT_BITSET` : le drapeau `TIMER_ABSTIME` transforme
/// la duree en **echeance**. C'est cette forme qu'emploie `time.sleep()` de
/// CPython. Prendre l'echeance pour une duree fait dormir aussi longtemps que
/// la machine a deja tourne — un `sleep(0,2 s)` demande apres neuf secondes
/// d'uptime dure alors neuf secondes.
fn sys_clock_nanosleep(clock: i32, flags: u64, request: u64, remain: u64) -> i64 {
    const TIMER_ABSTIME: u64 = 1;
    const CLOCK_REALTIME: i32 = 0;
    const CLOCK_REALTIME_ALARM: i32 = 8;

    // BOUCHAUD_SOMMEIL_NS_V1 : en nanosecondes exactes.
    let demande = match timespec_ns(request) {
        Some(ns) => ns,
        None => return -errno::EFAULT,
    };

    if flags & TIMER_ABSTIME != 0 {
        let maintenant = match clock {
            CLOCK_REALTIME | CLOCK_REALTIME_ALARM => realtime_ns(),
            _ => crate::kernel::timer::monotonic_ns(),
        };
        // Une echeance deja passee rend la main tout de suite. `remain` n'est
        // pas ecrit dans cette forme : Linux ne le remplit que pour un sommeil
        // relatif, l'echeance etant deja connue de l'appelant.
        return match dors_ns(demande.saturating_sub(maintenant)) {
            Some(_) => -errno::EINTR,
            None => 0,
        };
    }

    let reste = dors_ns(demande);
    ecrit_reste(remain, reste)
}

/// Dort `ns` nanosecondes (BOUCHAUD_SOMMEIL_NS_V1) : l'echeance est
/// `maintenant + ns`, sans arrondi. Zero cede le processeur et rend la main.
///
/// Rend le temps non dormi si un signal gere a interrompu le sommeil.
fn dors_ns(ns: u64) -> Option<u64> {
    if ns == 0 {
        task::yield_now();
        None
    } else {
        task::sleep_ns_signalable(ns)
    }
}

/// `futex` : la primitive d'attente sur laquelle reposent tous les mutex et
/// variables de condition de musl (donc de Qt et de Python).
fn sys_futex(args: [u64; 6]) -> i64 {
    const FUTEX_WAIT: u32 = 0;
    const FUTEX_WAKE: u32 = 1;
    const FUTEX_REQUEUE: u32 = 3;
    const FUTEX_CMP_REQUEUE: u32 = 4;
    const FUTEX_WAKE_OP: u32 = 5;
    const FUTEX_LOCK_PI: u32 = 6;
    const FUTEX_UNLOCK_PI: u32 = 7;
    const FUTEX_TRYLOCK_PI: u32 = 8;
    const FUTEX_WAIT_BITSET: u32 = 9;
    const FUTEX_WAKE_BITSET: u32 = 10;
    const FUTEX_LOCK_PI2: u32 = 13;
    const FUTEX_PRIVATE_FLAG: u32 = 128;
    const FUTEX_CLOCK_REALTIME: u32 = 256;

    let uaddr = args[0];
    let raw_operation = args[1] as u32;
    let operation = raw_operation & !(FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME);
    let expected = args[2] as u32;

    match operation {
        FUTEX_WAIT | FUTEX_WAIT_BITSET => {
            // Piege de l'ABI : `FUTEX_WAIT` recoit une duree **relative**,
            // `FUTEX_WAIT_BITSET` une echeance **absolue** — et c'est cette
            // seconde forme qu'emploie `pthread_cond_timedwait`. Traiter une
            // date absolue comme une duree donnerait un delai de plusieurs
            // decennies : l'attente ne rendrait jamais la main.
            let timeout_ms = match timespec_ms(args[3]) {
                None => 0, // sans limite
                Some(ms) if operation == FUTEX_WAIT => ms.max(1),
                Some(deadline_ms) => {
                    let now_ms = if raw_operation & FUTEX_CLOCK_REALTIME != 0 {
                        // BOUCHAUD_FUTEX_MILLISECONDE_V1 : en MILLISECONDES.
                        // La seconde entiere (`unix_time() * 1000`) etait en
                        // retard de 0 a 999 ms sur l'heure, et chaque attente
                        // datee durait d'autant en trop : le fil audio du
                        // navigateur dormait une demi-seconde au lieu de 5 ms,
                        // et la video, calee sur le son, avancait par a-coups.
                        realtime_ms()
                    } else {
                        crate::kernel::timer::monotonic_ms()
                    };
                    deadline_ms.saturating_sub(now_ms).max(1)
                }
            };
            if task::futex_wait(uaddr, expected, timeout_ms) {
                0
            } else {
                -errno::ETIMEDOUT
            }
        }
        // `LOCK_PI` date toujours sur l'heure du jour, `LOCK_PI2` selon le drapeau.
        FUTEX_LOCK_PI | FUTEX_LOCK_PI2 => {
            let murale = operation == FUTEX_LOCK_PI || raw_operation & FUTEX_CLOCK_REALTIME != 0;
            let echeance = timespec_ms(args[3]).map(|ms| if murale {
                crate::kernel::timer::monotonic_ms().saturating_add(ms.saturating_sub(realtime_ms()))
            } else {
                ms
            });
            robuste::prend_pi(uaddr, echeance, false)
        }
        FUTEX_TRYLOCK_PI => robuste::prend_pi(uaddr, None, true),
        FUTEX_UNLOCK_PI => robuste::rend_pi(uaddr),
        FUTEX_WAKE | FUTEX_WAKE_BITSET => task::futex_wake(uaddr, expected) as i64,
        FUTEX_REQUEUE | FUTEX_CMP_REQUEUE => {
            // BOUCHAUD_FUTEX_REQUEUE_REVEILLE_V1
            //
            // `futex(uaddr, REQUEUE, nr_wake, nr_requeue, uaddr2[, val3])` :
            // `nr_requeue` arrive dans l'emplacement du delai (args[3]).
            // L'ancien code ne reveillait que `nr_wake` fils et n'en DEPLACAIT
            // aucun. Or musl (`pthread_cond_*`, `unlock_requeue`) appelle
            // `REQUEUE` avec nr_wake = 0, nr_requeue = 1 : le waiter suivant,
            // endormi SANS delai sur sa barriere, n'etait plus jamais reveille
            // -- reveil perdu definitif du deuxieme waiter d'un broadcast, selon
            // une course (intermittent).
            //
            // Sans file par adresse cible, « deplacer » devient « reveiller
            // maintenant » : un reveil anticipe est admis par le contrat futex
            // (chaque attente revérifie son mot ; musl reprend `lock()` sur la
            // barriere deja rendue, puis le mutex). Correct, au prix d'un
            // troupeau borne par `nr_requeue`.
            // Compatibilite Linux (futex_requeue) :
            //  * nr_wake / nr_requeue negatifs -> EINVAL ;
            //  * CMP_REQUEUE : *uaddr != val3 -> EAGAIN, rien n'est fait.
            //    Linux compare sous le verrou du seau pour qu'aucun attendant
            //    entre avec une valeur perimee pendant l'operation. Ici, un
            //    tel croisement ne peut produire qu'un reveil EN TROP (jamais
            //    un reveil manque) : on reveille au moins tous ceux que Linux
            //    reveillerait ou deplacerait, et tout attendant revérifie son
            //    mot. Les consommateurs reels (musl `unlock_requeue` : REQUEUE
            //    0/1 ; ancienne glibc `pthread_cond_broadcast` : CMP_REQUEUE
            //    1/INT_MAX avec repli FUTEX_WAKE sur EAGAIN) n'exigent pas le
            //    deplacement : il n'evite qu'un troupeau sur le mutex cible.
            //  * valeur rendue : reveilles + deplaces chez Linux ; ici les
            //    reveilles, qui couvrent les deux.
            if (expected as i32) < 0 || (args[3] as u32 as i32) < 0 {
                return -errno::EINVAL;
            }
            if operation == FUTEX_CMP_REQUEUE {
                match crate::kernel::sync::wait_word_value(uaddr) {
                    None => return -errno::EFAULT,
                    Some(valeur) if valeur != args[5] as u32 => return -errno::EAGAIN,
                    Some(_) => {}
                }
            }
            let nr_requeue = (args[3] as u32).min(i32::MAX as u32);
            task::futex_wake(uaddr, expected.min(i32::MAX as u32).saturating_add(nr_requeue)) as i64
        }
        // Qt et la glibc : changer un second mot et reveiller ses attendants
        // dans le meme appel. Sans lui, le fil reveille ne l'etait jamais.
        FUTEX_WAKE_OP => {
            let (second, code) = (args[4], args[5] as u32);
            let Some(operation) = futex_op::decode(code) else { return -errno::ENOSYS };
            if !fault_in_user_range(second, 4, true) {
                return -errno::EFAULT;
            }
            let Some(ancien) = avec_processus(|p| p.mm.lock().space.modifie_u32(second, |v| operation.applique(v))) else {
                return -errno::EFAULT;
            };
            let premiers = task::futex_wake(uaddr, expected);
            let seconds = if operation.compare(ancien) { task::futex_wake(second, args[3] as u32) } else { 0 };
            premiers as i64 + seconds as i64
        }
        _ => -errno::ENOSYS,
    }
}

/// `arch_prctl` : c'est ainsi que la libc installe le TLS (`%fs`).
/// Une base FS ou GS choisie par un programme : zero ou son propre espace. Une
/// adresse non canonique fait fauter l'instruction qui la pose, dans le noyau :
/// un seul appel arretait la machine.
fn base_de_fil_permise(addr: u64) -> bool {
    addr == 0 || crate::kernel::vmm::is_user_range(addr, 1)
}

fn sys_arch_prctl(code: i32, addr: u64) -> i64 {
    const ARCH_SET_GS: i32 = 0x1001;
    const ARCH_SET_FS: i32 = 0x1002;
    const ARCH_GET_FS: i32 = 0x1003;
    const ARCH_GET_GS: i32 = 0x1004;
    match code {
        ARCH_SET_FS => {
            if !base_de_fil_permise(addr) {
                return -errno::EPERM;
            }
            usermode::set_fs_base(addr);
            task::current_exclusif().fs_base = addr;
            0
        }
        ARCH_GET_FS => {
            if user_write_u64(addr, usermode::fs_base()) { 0 } else { -errno::EFAULT }
        }
        ARCH_SET_GS => {
            // Jamais une adresse du noyau : voir `pose_gs_programme`.
            if !base_de_fil_permise(addr) {
                return -errno::EPERM;
            }
            // Le fil d'abord : une commutation entre les deux le repose.
            task::current_exclusif().gs_base = addr;
            x86_64::instructions::interrupts::without_interrupts(|| usermode::pose_gs_programme(addr));
            0
        }
        ARCH_GET_GS => {
            let base = task::current().gs_base;
            if user_write_u64(addr, base) { 0 } else { -errno::EFAULT }
        }
        _ => -errno::EINVAL,
    }
}

/// `clone3` : la forme moderne de `clone`, avec ses arguments en memoire.
///
/// ## Pourquoi il a fallu l'implementer
///
/// Parce que la glibc l'emet **avant** `clone`, et que rendre `ENOSYS` ne
/// suffit pas toujours a la faire reculer. C'est exactement le meme piege que
/// celui deja documente dans `proc_clone` a propos de `fork` : l'appel systeme
/// historique etait implemente et teste, mais les programmes reels emettent
/// l'autre.
///
/// Le symptome, lui, ne parlait pas de `clone3` : le temoin LibJS s'arretait a
/// sa dixieme verification — celle qui met le ramasse-miettes sous pression et
/// fait donc demarrer le fil de collecte de LibGC — par une dereference de
/// pointeur nul a l'adresse 0x120, apres que la memoire de la machine soit
/// montee a 100 %.
///
/// ## La difference qui compte
///
/// `struct clone_args` (`include/uapi/linux/sched.h`) donne la pile par sa
/// **base et sa taille**, la ou `clone` recevait son **sommet**. Sur x86-64 la
/// pile descend : le sommet vaut donc `stack + stack_size`. Confondre les deux
/// donnerait au fil une pile qui croit vers le bas depuis son propre debut,
/// c'est-a-dire hors de sa zone — un defaut qui ne se manifeste qu'au premier
/// appel un peu profond.
fn proc_clone3(args: [u64; 6], frame: &TrapFrame) -> i64 {
    let adresse = args[0];
    let taille = args[1] as usize;
    // La structure a grandi au fil des versions du noyau ; les 64 premiers
    // octets sont figes et portent tout ce dont nous avons besoin.
    if adresse == 0 || taille < 64 {
        return -errno::EINVAL;
    }

    let lire = |decalage: u64| -> Option<u64> { user_read_u64(adresse.wrapping_add(decalage)) };

    let (flags, child_tid, parent_tid, pile, taille_pile, tls) = match (
        lire(0), lire(16), lire(24), lire(40), lire(48), lire(56),
    ) {
        (Some(f), Some(c), Some(p), Some(s), Some(ts), Some(t)) => (f, c, p, s, ts, t),
        _ => return -errno::EFAULT,
    };

    // `clone` attend le sommet de pile ; `clone3` donne la base et la taille.
    let sommet = if pile != 0 { pile.wrapping_add(taille_pile) } else { 0 };

    proc_clone([flags, sommet, parent_tid, child_tid, tls, 0], frame)
}

/// `clone` : creation de thread. Seul `CLONE_THREAD` (pthread) est supporte ;
/// un `fork` complet demanderait la copie paresseuse de l'espace d'adressage.
fn proc_clone(args: [u64; 6], frame: &TrapFrame) -> i64 {
    const CLONE_VM: u64 = 0x100;
    const CLONE_THREAD: u64 = 0x10000;
    const CLONE_SETTLS: u64 = 0x80000;
    const CLONE_PARENT_SETTID: u64 = 0x100000;
    const CLONE_CHILD_CLEARTID: u64 = 0x200000;
    const CLONE_CHILD_SETTID: u64 = 0x1000000;

    let flags = args[0];
    let child_stack = args[1];
    let parent_tid = args[2];
    let child_tid = args[3];
    let tls = args[4];

    if flags & CLONE_SETTLS != 0 && !base_de_fil_permise(tls) {
        return -errno::EPERM;
    }

    if flags & CLONE_THREAD == 0 {
        // Sans `CLONE_THREAD`, ce n'est pas un fil : c'est un nouveau
        // processus.
        //
        // Cette branche rendait `ENOSYS`, et c'est ce qui a empeche le
        // navigateur de creer son processus de rendu sous Bouchaud OS.
        // `fork()` de la glibc n'emet pas l'appel systeme `fork` (57) : depuis
        // longtemps, elle passe par `clone` avec
        // `CLONE_CHILD_SETTID | CLONE_CHILD_CLEARTID | SIGCHLD`. L'appel
        // systeme 57 etait donc implemente, teste, et **jamais atteint** par
        // un programme reel — tandis que celui que les programmes emettent
        // vraiment repondait « non implemente ».
        //
        // BOUCHAUD_VFORK_REEL_V1 : `CLONE_VM|CLONE_VFORK` -- ce qu'emet
        // `posix_spawn` de la glibc et de musl -- partage le `Mm` du pere au
        // lieu de le recopier. `CLONE_VM` SANS `CLONE_VFORK` (deux processus
        // qui partagent durablement leur memoire) reste un `fork` : rien ne
        // l'emet dans le systeme, et le partager sans suspension exigerait
        // que chaque appel `mm` sache qu'un autre processus y ecrit.
        let demande = proc::DemandeClone {
            flags,
            pile: child_stack,
            child_tid,
            tls,
        };
        let resultat = if flags & (proc::CLONE_VM | proc::CLONE_VFORK) == (proc::CLONE_VM | proc::CLONE_VFORK) {
            proc::sys_vfork(frame, demande)
        } else {
            proc::sys_fork_demande(frame, demande)
        };
        if resultat > 0 {
            // `CLONE_PARENT_SETTID` : le pere veut connaitre l'identifiant de
            // son fils a cet emplacement, en plus de la valeur de retour.
            if flags & CLONE_PARENT_SETTID != 0 && parent_tid != 0 {
                user_write_u32(parent_tid, resultat as u32);
            }
            // `CLONE_CHILD_SETTID` est honore dans l'espace DU FILS par
            // `proc::construit_fils` (BOUCHAUD_CLONE_CHILD_SETTID_V1).
        }
        return resultat;
    }
    if child_stack == 0 {
        return -errno::EINVAL;
    }

    // Le thread reprend a l'instruction qui suit le `syscall`, avec sa propre
    // pile et rax = 0 (c'est ainsi que la libc distingue parent et enfant).
    //
    // La pile est reprise **telle quelle**, sans realignement : le trampoline
    // `__clone` de musl a deja aligne puis empile l'argument du thread juste
    // sous le pointeur transmis. Le moindre arrondi ferait depiler la mauvaise
    // valeur, puis appeler une adresse arbitraire.
    let mut child_frame = *frame;
    child_frame.rsp = child_stack;
    child_frame.rax = 0;

    let process = task::current().process.clone();
    process.lifecycle.lock().threads += 1;
    let mut child = task::Task::new(process, child_frame);
    // BOUCHAUD_SIGMASQUE_PAR_FIL_V1 : un fil nait avec le masque de son
    // createur (la glibc y compte : elle cree le fil tout bloque, puis il
    // restaure le masque d'origine du createur).
    // Comme le masque de signaux, l'affinite suit le fil createur.
    child.affinity_mask = task::affinite_heritee();
    child.masque_signaux.range(task::current().masque_signaux.charge());
    if flags & CLONE_SETTLS != 0 {
        child.fs_base = tls;
    }
    child.gs_base = task::current().gs_base;
    if flags & CLONE_CHILD_CLEARTID != 0 {
        child.clear_child_tid = child_tid;
    }
    let tid = child.tid;
    if flags & (CLONE_PARENT_SETTID | CLONE_CHILD_SETTID) != 0 {
        if parent_tid != 0 {
            user_write_u32(parent_tid, tid);
        }
        if child_tid != 0 && flags & CLONE_CHILD_SETTID != 0 {
            user_write_u32(child_tid, tid);
        }
    }
    let process_du_fil = task::current().process.clone();
    let index = task::register(child);
    // BOUCHAUD_GROUPE_RECLAME_V1 : un `exit_group`/`execve` concurrent a pu
    // balayer les fils avant cet enregistrement.
    task::tue_si_groupe_reclame(&process_du_fil, index, tid);
    tid as i64
}

/// `kill` / `tkill` / `tgkill` : modele minimal — seuls les signaux fatals
/// agissent, faute de gestionnaires en ring 3.
///
/// Les traiter reellement importe : `abort()` d'une libc s'envoie `SIGABRT` en
/// boucle jusqu'a mourir. Un noyau qui repondrait « 0, rien fait » laisserait le
/// programme tourner indefiniment au lieu de s'arreter.
fn sys_kill(signal: u64) -> i64 {
    const SIGABRT: u64 = 6;
    const SIGKILL: u64 = 9;
    const SIGSEGV: u64 = 11;
    const SIGTERM: u64 = 15;
    if matches!(signal, SIGABRT | SIGKILL | SIGSEGV | SIGTERM) {
        task::exit_group_par_signal(signal as i32);
    }
    0
}

/// `uname` : `struct utsname`, six champs de 65 octets.
fn sys_uname(addr: u64) -> i64 {
    if addr == 0 {
        return -errno::EFAULT;
    }
    let mut buffer = [0u8; 65 * 6];
    let fields = [
        "Linux",                    // sysname : musl et Qt testent cette valeur
        "bouchaud",                 // nodename
        "6.1.0-bouchaud",           // release : >= 3.2 exige par musl
        crate::VERSION,             // version
        "x86_64",                   // machine
        "(none)",                   // domainname
    ];
    for (index, field) in fields.iter().enumerate() {
        let bytes = field.as_bytes();
        let start = index * 65;
        let len = bytes.len().min(64);
        buffer[start..start + len].copy_from_slice(&bytes[..len]);
    }
    if user_write(addr, &buffer) { 0 } else { -errno::EFAULT }
}

/// `sysinfo` : uptime, memoire totale/libre.
fn sys_sysinfo(addr: u64) -> i64 {
    if addr == 0 {
        return -errno::EFAULT;
    }
    let (_, free_frames, total_frames) = crate::kernel::vmm::frame_stats();
    let mut buffer = [0u8; 112];
    let uptime = crate::kernel::timer::seconds();
    buffer[0..8].copy_from_slice(&uptime.to_le_bytes());
    // loads[3] a l'offset 8..32, laisses a zero.
    buffer[32..40].copy_from_slice(&(total_frames * 4096).to_le_bytes());
    buffer[40..48].copy_from_slice(&(free_frames * 4096).to_le_bytes());
    // mem_unit (offset 104) = 1 octet.
    buffer[104..108].copy_from_slice(&1u32.to_le_bytes());
    if user_write(addr, &buffer) { 0 } else { -errno::EFAULT }
}

/// `getrlimit` / `prlimit64`.
/// `getrlimit` / `setrlimit` / `prlimit64`.
///
/// Deux quotas sont reellement appliques : `RLIMIT_AS` et `RLIMIT_NOFILE`. Un renderer qui fuit sans plafond emporte la machine, et
/// l'isolation des pannes ne vaut plus rien ; avec un plafond, sa `mmap` echoue
/// proprement et le processus meurt seul. Les autres ressources continuent de
/// se declarer illimitees, ce qui est la verite.
fn sys_prlimit(pid: u32, resource: u64, new: u64, old: u64) -> i64 {
    const RLIMIT_STACK: u64 = 3;
    const RLIMIT_NOFILE: u64 = 7;
    const RLIMIT_AS: u64 = 9;
    const RLIM_INFINITY: u64 = u64::MAX;
    // Seulement pour soi : regler les quotas d'un autre n'est pas fourni.
    if pid != 0 && pid != task::current_process().pid {
        return -errno::EPERM;
    }
    // Lues d'abord : `new` et `old` peuvent etre la meme adresse.
    let demande = match new {
        0 => None,
        _ => match (user_read_u64(new), user_read_u64(new + 8)) {
            (Some(soft), Some(hard)) if soft <= hard => Some((soft, hard)),
            (Some(_), Some(_)) => return -errno::EINVAL,
            _ => return -errno::EFAULT,
        },
    };

    // L'ancienne valeur se lit **avant** d'installer la nouvelle : c'est ce que
    // `prlimit` promet, et ce dont depend tout code qui abaisse un quota le
    // temps d'une operation puis le restaure.
    if old != 0 {
        let (soft, hard) = match resource {
            RLIMIT_STACK => (crate::kernel::vmm::USER_STACK_SIZE, crate::kernel::vmm::USER_STACK_SIZE),
            RLIMIT_NOFILE => {
                let (soft, hard) = task::current_process().files.lock().limites();
                (soft as u64, hard as u64)
            }
            RLIMIT_AS => {
                let limite = task::current_process().mm.lock().limite_as;
                let valeur = if limite == 0 { RLIM_INFINITY } else { limite };
                (valeur, RLIM_INFINITY)
            }
            _ => (RLIM_INFINITY, RLIM_INFINITY),
        };
        user_write(old, &soft.to_le_bytes());
        user_write(old.wrapping_add(8), &hard.to_le_bytes());
    }

    let Some((soft, hard)) = demande else { return 0 };
    if resource == RLIMIT_NOFILE
        && !task::current_process().files.lock().change_limites(soft as usize, hard as usize)
    {
        return -errno::EPERM;
    }
    if resource == RLIMIT_AS {
        // 0 en interne veut dire « pas de plafond » ; c'est ce que represente
        // `RLIM_INFINITY` cote utilisateur.
        task::current_process().mm.lock().limite_as =
            if soft == RLIM_INFINITY { 0 } else { soft };
    }
    0
}

/// `getrandom`.
fn sys_getrandom(addr: u64, len: usize) -> i64 {
    if len == 0 {
        return 0;
    }
    let mut buffer = alloc::vec![0u8; len.min(4096)];
    crate::net::security::tls::rng::fill(&mut buffer);
    if user_write(addr, &buffer) {
        buffer.len() as i64
    } else {
        -errno::EFAULT
    }
}

/// Lit un chemin utilisateur. Un lien de `/proc/self` traverse (`/proc/self/fd/
/// 9/fichier`) est suivi ICI : la securite et l'appel systeme, qui passent tous
/// deux par cette porte, jugent ainsi le meme chemin, le vrai.
pub fn resolve_user_path(addr: u64) -> Option<String> {
    let chemin = user_string(addr)?;
    Some(crate::kernel::fd::traverse_lien_proc(&chemin).unwrap_or(chemin))
}

/// Affiche la table des appels systeme implementes (commande `syscalls`).
/// Les appels systeme les plus emis depuis le boot, du plus chaud au moins.
///
/// C'est la donnee sur laquelle se decide quel chemin merite d'etre optimise ;
/// l'audit de verrouillage de chacun est dans docs/AUDIT_VERROUILLAGE_SYSCALLS.md.
pub fn print_frequences(combien: usize) {
    let mut top: Vec<(u64, u32)> = Vec::new();
    for numero in 0..SYSCALL_HITS_LEN {
        let hits = SYSCALL_HITS[numero].load(Ordering::Relaxed);
        if hits != 0 {
            top.push((numero as u64, hits));
        }
    }
    top.sort_unstable_by(|a, b| b.1.cmp(&a.1));
    crate::println!("");
    crate::println!("appels les plus emis (numero, nom, compte) :");
    for (numero, hits) in top.iter().take(combien) {
        crate::println!(
            "  {:>4} {:<20} {:>10}",
            numero,
            nr::name(*numero),
            hits,
        );
    }
    crate::println!("  ({} numeros distincts emis)", top.len());
}

pub fn print_table() {
    crate::println!("ABI Bouchaud OS : appels systeme Linux x86-64");
    crate::println!("(numeros, structures et codes d'erreur identiques a Linux)");
    crate::println!("");
    nr::print_implemented();
    crate::println!("");
    crate::println!("appels traites depuis le boot : {}", syscall_count());
    print_frequences(12);
    let unknown = last_unknown();
    if unknown != 0 {
        crate::println!("dernier appel non implemente : {} ({})", unknown, nr::name(unknown));
    }
    crate::println!("trace serie (`strace on|off`) : {}", if trace_enabled() { "active" } else { "inactive" });
}

/// `getrusage(who, usage)` -- BOUCHAUD_GETRUSAGE_V1.
///
/// Les temps utilisateur et noyau sont ceux que la comptabilite du noyau
/// mesure par tache (resolution : la tranche d'ordonnancement). Les autres
/// champs -- pagination, signaux, changements de contexte -- ne sont pas
/// comptes par processus : ils valent 0, plutot qu'un chiffre invente.
/// `RUSAGE_CHILDREN` vaut 0 pour la meme raison : les fils recoltes ne sont
/// pas cumules.
fn sys_getrusage(who: i32, out: u64) -> i64 {
    const RUSAGE_SELF: i32 = 0;
    const RUSAGE_CHILDREN: i32 = -1;
    const RUSAGE_THREAD: i32 = 1;
    let (utilisateur, noyau) = match who {
        // Le total du PROCESSUS : fils vivants, morts et recycles, tranche en
        // cours comprise -- le meme que /proc/<pid>/stat. Il ne recule jamais.
        RUSAGE_SELF => crate::kernel::task::proc_processus_cumul(
            crate::kernel::task::current_process().pid,
        )
        .map(|cumul| (cumul.user_ns, cumul.system_ns))
        .unwrap_or((0, 0)),
        RUSAGE_THREAD => crate::kernel::task::cpu_ns_tache_courante(),
        RUSAGE_CHILDREN => (0, 0),
        _ => return -errno::EINVAL,
    };
    if out == 0 {
        return -errno::EFAULT;
    }
    // struct rusage : deux timeval (16 octets chacune), puis 14 `long`.
    let mut tampon = [0u8; 144];
    let mut ecrit = |position: usize, valeur: u64| {
        tampon[position..position + 8].copy_from_slice(&valeur.to_le_bytes());
    };
    ecrit(0, utilisateur / 1_000_000_000);
    ecrit(8, (utilisateur % 1_000_000_000) / 1_000);
    ecrit(16, noyau / 1_000_000_000);
    ecrit(24, (noyau % 1_000_000_000) / 1_000);
    if !user_write(out, &tampon) {
        return -errno::EFAULT;
    }
    0
}
