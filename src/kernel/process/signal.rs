//! Signaux POSIX : gestionnaires en ring 3, masques, actions par defaut.
//!
//! Livrer un signal, c'est detourner un programme *entre deux instructions*
//! vers une fonction qu'il a lui-meme installee, puis le remettre exactement
//! ou il en etait. Le noyau n'a aucun moyen d'appeler du code ring 3 : il
//! **fabrique un appel de fonction** en ecrivant sur la pile utilisateur une
//! trame contenant tout l'etat sauvegarde, puis fait repartir la tache sur le
//! gestionnaire. Quand celui-ci retourne, il tombe sur une adresse de retour
//! placee par le noyau (`sa_restorer`), qui appelle `rt_sigreturn` ; le noyau
//! relit alors la trame et restaure l'etat.
//!
//! ## Disposition de la trame
//!
//! La disposition est imposee par l'ABI Linux, pas choisie : le gestionnaire
//! recoit `&ucontext` en troisieme argument et une libc y lit le contexte a des
//! offsets figes.
//!
//! ```text
//!   rsp ->  pretcode   (adresse de retour = sa_restorer)
//!   +8      ucontext   (dont uc_mcontext : les registres sauvegardes)
//!   +312    siginfo
//!   puis    etat x87/SSE/AVX aligne sur 64 octets
//! ```
//!
//! Elle s'ecrit sous la zone rouge de la pile courante, ou au sommet de la
//! pile alternative du fil (`sigaltstack`) si l'action la demande.
//!
//! ## Ou la livraison a lieu
//!
//! Juste avant de rendre la main au ring 3, quand la [`TrapFrame`] est
//! accessible et modifiable : au retour d'un appel systeme, et au retour d'une
//! interruption d'horloge ou de replanification qui a coupe du code
//! utilisateur (`idt/signaux.rs`). Un calcul sans appel systeme recoit donc ses
//! signaux au tic suivant : `pthread_cancel` d'un fil qui boucle, `SIGTERM`
//! d'un programme fige et l'echantillonnage d'un ramasse-miettes en dependent.

use alloc::vec::Vec;

use crate::arch::x86_64::{etat_vectoriel, usermode::{self, TrapFrame}};
use crate::kernel::abi::{errno, user_read, user_write};

// --- Numeros de signaux ------------------------------------------------------

pub const SIGHUP: u32 = 1;
pub const SIGINT: u32 = 2;
pub const SIGQUIT: u32 = 3;
pub const SIGILL: u32 = 4;
pub const SIGABRT: u32 = 6;
pub const SIGBUS: u32 = 7;
pub const SIGFPE: u32 = 8;
pub const SIGKILL: u32 = 9;
pub const SIGSEGV: u32 = 11;
pub const SIGPIPE: u32 = 13;
pub const SIGALRM: u32 = 14;
pub const SIGTERM: u32 = 15;
pub const SIGCHLD: u32 = 17;
pub const SIGCONT: u32 = 18;
pub const SIGSTOP: u32 = 19;
pub const SIGTSTP: u32 = 20;
pub const SIGURG: u32 = 23;
pub const SIGWINCH: u32 = 28;

/// Nombre de signaux geres (1..64).
pub const NSIG: usize = 64;

/// `SIG_DFL` : action par defaut.
pub const SIG_DFL: u64 = 0;
/// `SIG_IGN` : signal ignore.
pub const SIG_IGN: u64 = 1;

/// `sa_flags`
pub const SA_SIGINFO: u64 = 0x0000_0004;
pub const SA_RESTORER: u64 = 0x0400_0000;
pub const SA_ONSTACK: u64 = 0x0800_0000;
pub const SA_RESTART: u64 = 0x1000_0000;
pub const SA_NODEFER: u64 = 0x4000_0000;
pub const SA_RESETHAND: u64 = 0x8000_0000;

/// `how` de `rt_sigprocmask`
pub const SIG_BLOCK: i32 = 0;
pub const SIG_UNBLOCK: i32 = 1;
pub const SIG_SETMASK: i32 = 2;

/// Action associee a un signal, telle que `rt_sigaction` l'installe.
#[derive(Clone, Copy, Default)]
pub struct SigAction {
    /// Adresse du gestionnaire, ou `SIG_DFL` / `SIG_IGN`.
    pub handler: u64,
    pub flags: u64,
    /// Trampoline de retour fourni par la libc (`SA_RESTORER`).
    pub restorer: u64,
    /// Signaux bloques pendant l'execution du gestionnaire.
    pub mask: u64,
}

/// `si_code` : qui a envoye le signal.
pub const SI_USER: i32 = 0;
pub const SI_KERNEL: i32 = 0x80;
pub const SI_TKILL: i32 = -6;
/// `si_code` de SIGCHLD.
pub const CLD_EXITED: i32 = 1;
pub const CLD_KILLED: i32 = 2;

/// Ce que `siginfo_t` dit d'un signal, au-dela de son numero.
///
/// La glibc n'annule un fil que si `si_code == SI_TKILL` et `si_pid` est le
/// sien : un `siginfo` vide lui faisait ignorer `pthread_cancel`.
#[derive(Clone, Copy, Default)]
pub struct InfoSignal {
    pub signal: u32,
    pub code: i32,
    /// Les octets 16 a 40 de `siginfo_t` : `si_pid`/`si_uid`, `si_addr` ou
    /// `si_status`/`si_value`, selon `code`.
    pub champs: [u64; 3],
}

impl InfoSignal {
    pub fn noyau(signal: u32) -> Self {
        InfoSignal { signal, code: SI_KERNEL, champs: [0; 3] }
    }
    pub fn emetteur(signal: u32, code: i32, pid: u32, uid: u32) -> Self {
        InfoSignal { signal, code, champs: [pid as u64 | (uid as u64) << 32, 0, 0] }
    }
    pub fn faute(signal: u32, code: i32, adresse: u64) -> Self {
        InfoSignal { signal, code, champs: [adresse, 0, 0] }
    }
    /// Mort du fils `pid`, `statut` valant son code de sortie, ou
    /// `128 + signal` s'il a ete tue.
    pub fn fils(pid: u32, uid: u32, statut: i32, par_signal: bool) -> Self {
        let (code, statut) = if par_signal { (CLD_KILLED, statut & 0x7F) } else { (CLD_EXITED, statut & 0xFF) };
        InfoSignal { signal: SIGCHLD, code, champs: [pid as u64 | (uid as u64) << 32, statut as u64, 0] }
    }
    /// La `siginfo_t` remise au programme.
    pub fn octets(&self) -> [u8; 128] {
        let mut o = [0u8; 128];
        o[0..4].copy_from_slice(&self.signal.to_le_bytes());
        o[8..12].copy_from_slice(&self.code.to_le_bytes());
        for (i, champ) in self.champs.iter().enumerate() {
            o[16 + 8 * i..24 + 8 * i].copy_from_slice(&champ.to_le_bytes());
        }
        o
    }
    /// Lit une `siginfo_t` fournie par le programme (`rt_sigqueueinfo`).
    pub fn lit(signal: u32, adresse: u64) -> Option<Self> {
        let o = user_read(adresse, 40)?;
        let mot = |i: usize| u64::from_le_bytes(o[i..i + 8].try_into().unwrap());
        Some(InfoSignal { signal, code: mot(8) as i32, champs: [mot(16), mot(24), mot(32)] })
    }
}

/// Premier signal temps reel du noyau (la libc s'en reserve quelques-uns).
pub const SIGRTMIN: u32 = 32;
/// Signaux temps reel en file, au plus, par processus et par fil.
const FILE_MAX: usize = 1024;

/// Les signaux leves et pas encore livres, avec ce qu'ils disent.
///
/// POSIX : un signal ordinaire leve deux fois avant sa livraison n'est livre
/// qu'une fois ; un signal temps reel l'est autant de fois qu'il a ete leve,
/// dans l'ordre. Un simple champ de bits perdait les seconds.
#[derive(Clone)]
pub struct FileSignaux {
    ordinaires: [InfoSignal; SIGRTMIN as usize - 1],
    temps_reel: Vec<InfoSignal>,
}

impl FileSignaux {
    pub const fn neuve() -> Self {
        const VIDE: InfoSignal = InfoSignal { signal: 0, code: 0, champs: [0; 3] };
        FileSignaux { ordinaires: [VIDE; SIGRTMIN as usize - 1], temps_reel: Vec::new() }
    }
    /// Range `info`. Faux : la file temps reel est pleine, rien n'est leve.
    pub fn ajoute(&mut self, info: InfoSignal, deja_leve: bool) -> bool {
        if info.signal >= SIGRTMIN {
            if self.temps_reel.len() >= FILE_MAX || self.temps_reel.try_reserve(1).is_err() {
                return false;
            }
            self.temps_reel.push(info);
        } else if !deja_leve {
            self.ordinaires[info.signal as usize - 1] = info;
        }
        true
    }
    /// Retire le plus ancien `signal` ; vrai s'il en reste un autre.
    pub fn retire(&mut self, signal: u32) -> (InfoSignal, bool) {
        if signal < SIGRTMIN {
            return (InfoSignal { signal, ..self.ordinaires[signal as usize - 1] }, false);
        }
        let info = match self.temps_reel.iter().position(|i| i.signal == signal) {
            Some(rang) => self.temps_reel.remove(rang),
            None => InfoSignal::noyau(signal),
        };
        (info, self.temps_reel.iter().any(|i| i.signal == signal))
    }
    pub fn vide(&mut self) {
        self.temps_reel = Vec::new();
    }
}

/// Etat des signaux d'un processus.
#[derive(Clone)]
pub struct SignalState {
    pub actions: [SigAction; NSIG],
    /// Signaux en attente de livraison (bit n-1 pour le signal n).
    pub pending: u64,
    /// BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2 : instant (horloge monotone de
    /// l'invite) de la derniere levee. Borne le temps pendant lequel un
    /// signal reste reserve a un fil principal qui calcule en mode
    /// utilisateur.
    pub leve_ns: u64,
    file: FileSignaux,
    // Le masque n'est PAS ici : il appartient au fil (`Task::masque_signaux`,
    // BOUCHAUD_SIGMASQUE_PAR_FIL_V1).
}

impl Default for SignalState {
    fn default() -> Self {
        SignalState { actions: [SigAction::default(); NSIG], pending: 0, leve_ns: 0, file: FileSignaux::neuve() }
    }
}

impl SignalState {
    /// Remet toutes les actions a leur valeur par defaut, en conservant les
    /// signaux ignores — c'est le comportement d'`execve`.
    pub fn reset_for_exec(&mut self) {
        for action in self.actions.iter_mut() {
            if action.handler != SIG_IGN {
                *action = SigAction::default();
            } else {
                action.flags = 0;
                action.restorer = 0;
                action.mask = 0;
            }
        }
        self.oublie_en_attente();
    }

    /// Plus aucun signal en attente (`execve`, fils d'un `fork`).
    pub fn oublie_en_attente(&mut self) {
        self.pending = 0;
        self.leve_ns = 0;
        self.file.vide();
    }

    /// Marque en attente un signal que le noyau envoie.
    pub fn raise(&mut self, signal: u32) {
        self.leve(InfoSignal::noyau(signal));
    }

    /// Marque un signal en attente. Faux : file temps reel pleine.
    pub fn leve(&mut self, info: InfoSignal) -> bool {
        let signal = info.signal;
        if signal >= 1 && (signal as usize) <= NSIG {
            if !self.file.ajoute(info, self.pending & 1 << (signal - 1) != 0) {
                return false;
            }
            // L'age du PLUS ANCIEN signal en attente : une levee repetee ne
            // repousse pas la reservation (revue de #319).
            if self.pending == 0 {
                self.leve_ns = crate::kernel::timer::monotonic_ns();
            }
            self.pending |= 1 << (signal - 1);
        }
        true
    }

    /// Premier signal livrable par un fil dont le masque est `bloques`.
    pub fn next_deliverable(&self, bloques: u64) -> Option<u32> {
        let ready = self.pending & !bloques;
        if ready == 0 {
            return None;
        }
        // SIGKILL et SIGSTOP ne sont jamais bloquables : ils sortent en tete.
        for signal in [SIGKILL, SIGSTOP] {
            if ready & (1 << (signal - 1)) != 0 {
                return Some(signal);
            }
        }
        Some(ready.trailing_zeros() + 1)
    }

    /// Masque tel que `rt_sigprocmask` le pose : SIGKILL et SIGSTOP ne se
    /// bloquent jamais.
    pub fn masque_permis(masque: u64) -> u64 {
        masque & !(1 << (SIGKILL - 1)) & !(1 << (SIGSTOP - 1))
    }

    /// Retire de la file d'attente le plus ancien `signal`.
    pub fn retire(&mut self, signal: u32) -> InfoSignal {
        let (info, reste) = self.file.retire(signal);
        if !reste {
            self.pending &= !(1 << (signal - 1));
        }
        if self.pending == 0 {
            self.leve_ns = 0;
        }
        info
    }
}

/// Que faire d'un signal sans gestionnaire installe.
pub enum DefaultAction {
    /// Termine le processus.
    Terminate,
    /// N'a aucun effet.
    Ignore,
}

/// Action par defaut d'un signal.
pub fn default_action(signal: u32) -> DefaultAction {
    match signal {
        SIGCHLD | SIGURG | SIGWINCH | SIGCONT => DefaultAction::Ignore,
        // Les signaux d'arret n'ont pas de sens sans controle de tache : on les
        // ignore plutot que de geler un processus que rien ne relancerait.
        SIGSTOP | SIGTSTP => DefaultAction::Ignore,
        _ => DefaultAction::Terminate,
    }
}

/// Nom court d'un signal (diagnostic).
pub fn name(signal: u32) -> &'static str {
    match signal {
        SIGHUP => "SIGHUP",
        SIGINT => "SIGINT",
        SIGQUIT => "SIGQUIT",
        SIGILL => "SIGILL",
        SIGABRT => "SIGABRT",
        SIGBUS => "SIGBUS",
        SIGFPE => "SIGFPE",
        SIGKILL => "SIGKILL",
        SIGSEGV => "SIGSEGV",
        SIGPIPE => "SIGPIPE",
        SIGALRM => "SIGALRM",
        SIGTERM => "SIGTERM",
        SIGCHLD => "SIGCHLD",
        SIGCONT => "SIGCONT",
        SIGSTOP => "SIGSTOP",
        SIGWINCH => "SIGWINCH",
        _ => "SIG?",
    }
}

// --- Disposition binaire de la trame ----------------------------------------

/// Taille de l'`ucontext` du noyau Linux. Celui des libc est plus grand : elles
/// y logent des registres flottants que le noyau range, lui, la ou pointe
/// `uc_mcontext.fpregs`. L'ecrire en entier prenait la moitie d'une pile
/// alternative de `MINSIGSTKSZ` octets.
const UCONTEXT_SIZE: u64 = UC_SIGMASK + 8;
/// Decalage de `uc_stack` dans `ucontext_t`.
const UC_STACK: u64 = 16;
/// Decalage de `uc_mcontext` dans `ucontext_t`.
const UC_MCONTEXT: u64 = 40;
/// Decalage de `uc_sigmask` dans `ucontext_t`.
const UC_SIGMASK: u64 = UC_MCONTEXT + 256;
/// Taille de la trame complete : pretcode + ucontext + siginfo.
const SIGFRAME_SIZE: u64 = 8 + UCONTEXT_SIZE + 128;

/// Champs de `struct sigcontext`, en octets depuis son debut.
const SC_R8: u64 = 0;
const SC_R9: u64 = 8;
const SC_R10: u64 = 16;
const SC_R11: u64 = 24;
const SC_R12: u64 = 32;
const SC_R13: u64 = 40;
const SC_R14: u64 = 48;
const SC_R15: u64 = 56;
const SC_RDI: u64 = 64;
const SC_RSI: u64 = 72;
const SC_RBP: u64 = 80;
const SC_RBX: u64 = 88;
const SC_RDX: u64 = 96;
const SC_RAX: u64 = 104;
const SC_RCX: u64 = 112;
const SC_RSP: u64 = 120;
const SC_RIP: u64 = 128;
const SC_EFLAGS: u64 = 136;
const SC_CS: u64 = 144;
const SC_FPSTATE: u64 = 184;

#[repr(align(64))]
struct Vecteurs([u8; etat_vectoriel::OCTETS]);

impl Vecteurs {
    fn capture() -> Self {
        let mut v = Self([0; etat_vectoriel::OCTETS]);
        // SAFETY : tampon noyau entier, aligne, entete XSAVE initialement nul.
        unsafe { usermode::sauve_vecteurs(v.0.as_mut_ptr()) };
        v
    }

    fn restaure(adresse: u64) -> Option<()> {
        // Ne jamais passer une adresse utilisateur ni un en-tete non valide
        // a XRSTOR. Le masque MXCSR vient du CPU, pas de la trame modifiable.
        let mut v = Self::capture();
        let masque = u32::from_le_bytes(v.0[28..32].try_into().ok()?);
        v.0.copy_from_slice(&user_read(adresse, etat_vectoriel::OCTETS)?);
        if !etat_vectoriel::trame_valide(&v.0, masque) {
            return None;
        }
        // SAFETY : copie privee, alignee et validee, sans course avec le fil.
        unsafe { usermode::restaure_vecteurs(v.0.as_ptr()) };
        Some(())
    }
}

/// Drapeaux de `stack_t`.
const SS_ONSTACK: u32 = 1;
const SS_DISABLE: u32 = 2;
const SS_AUTODISARM: u32 = 1 << 31;
/// Plus petite pile alternative admise (`MINSIGSTKSZ`).
const PILE_MIN: u64 = 2048;

/// Pile de signal alternative d'un fil (`sigaltstack`).
///
/// Elle seule permet de traiter un debordement de pile : la pile courante est
/// justement celle ou l'on ne peut plus ecrire.
#[derive(Clone, Copy)]
pub struct PileSignaux {
    base: u64,
    taille: u64,
    drapeaux: u32,
}

impl PileSignaux {
    pub const AUCUNE: Self = PileSignaux { base: 0, taille: 0, drapeaux: SS_DISABLE };

    fn porte(&self, rsp: u64) -> bool {
        self.drapeaux & SS_AUTODISARM == 0 && rsp > self.base && rsp - self.base <= self.taille
    }
    /// Sommet ou ecrire la trame, si l'action demande cette pile et que le
    /// programme n'y est pas deja.
    fn sommet(&self, rsp: u64, action: &SigAction) -> Option<u64> {
        (action.flags & SA_ONSTACK != 0 && self.drapeaux & SS_DISABLE == 0 && !self.porte(rsp))
            .then(|| self.base + self.taille)
    }
    fn octets(&self, rsp: u64) -> [u8; 24] {
        let etat = if self.drapeaux & SS_DISABLE != 0 { SS_DISABLE } else if self.porte(rsp) { SS_ONSTACK } else { 0 };
        let mut o = [0u8; 24];
        o[0..8].copy_from_slice(&self.base.to_le_bytes());
        o[8..12].copy_from_slice(&(etat | self.drapeaux & SS_AUTODISARM).to_le_bytes());
        o[16..24].copy_from_slice(&self.taille.to_le_bytes());
        o
    }
    fn lit(adresse: u64) -> Option<Self> {
        let o = user_read(adresse, 24)?;
        Some(PileSignaux {
            base: u64::from_le_bytes(o[0..8].try_into().ok()?),
            drapeaux: u32::from_le_bytes(o[8..12].try_into().ok()?),
            taille: u64::from_le_bytes(o[16..24].try_into().ok()?),
        })
    }
    /// Remplace la pile par `neuve` ; `Err` porte l'errno.
    fn pose(&mut self, neuve: Self, rsp: u64) -> Result<(), i64> {
        if self.porte(rsp) {
            return Err(errno::EPERM);
        }
        let mode = neuve.drapeaux & !SS_AUTODISARM;
        if mode != 0 && mode != SS_ONSTACK && mode != SS_DISABLE {
            return Err(errno::EINVAL);
        }
        *self = if mode == SS_DISABLE {
            Self::AUCUNE
        } else if neuve.taille < PILE_MIN {
            return Err(errno::ENOMEM);
        } else if neuve.base.checked_add(neuve.taille).map_or(true, |fin| fin >= 1 << 47) {
            return Err(errno::EFAULT);
        } else {
            PileSignaux { drapeaux: neuve.drapeaux & SS_AUTODISARM, ..neuve }
        };
        Ok(())
    }
}

/// `sigaltstack(neuve, ancienne)`.
pub fn sys_sigaltstack(pile: &mut PileSignaux, rsp: u64, neuve: u64, ancienne: u64) -> i64 {
    let avant = pile.octets(rsp);
    if neuve != 0 {
        let Some(demande) = PileSignaux::lit(neuve) else { return -errno::EFAULT };
        if let Err(e) = pile.pose(demande, rsp) {
            return -e;
        }
    }
    if ancienne != 0 && !user_write(ancienne, &avant) {
        return -errno::EFAULT;
    }
    0
}

/// Ecrit la trame de signal sur la pile utilisateur et detourne la tache vers
/// son gestionnaire.
///
/// Renvoie `false` si la pile utilisateur n'est pas accessible en ecriture —
/// auquel cas le processus est irrecuperable et doit etre tue.
pub fn deliver(
    frame: &mut TrapFrame,
    info: &InfoSignal,
    action: &SigAction,
    old_mask: u64,
    pile: &mut PileSignaux,
) -> bool {
    // Zone rouge de l'ABI System V : 128 octets sous rsp qu'une fonction feuille
    // peut utiliser sans les reserver. Les ecraser corromprait le programme.
    let alternative = pile.sommet(frame.rsp, action);
    let sur_alternative = alternative.is_some() || pile.porte(frame.rsp);
    let sommet = match alternative {
        Some(sommet) => sommet,
        None => match frame.rsp.checked_sub(128) {
            Some(sommet) => sommet,
            None => return false,
        },
    };
    let Some(base) = sommet.checked_sub(etat_vectoriel::OCTETS as u64) else {
        return false;
    };
    let fp = base & !(etat_vectoriel::ALIGNEMENT as u64 - 1);
    let Some(mut sp) = fp.checked_sub(SIGFRAME_SIZE + 8) else { return false };
    // A l'entree d'une fonction, rsp+8 doit etre aligne sur 16. Le noyau simule
    // un `call` en deposant l'adresse de retour : rsp doit donc valoir 8 modulo
    // 16, exactement comme apres un vrai `call`.
    sp = ((sp + 8) & !0xF) - 8;
    // Deborder de la pile alternative ecraserait la memoire du programme.
    if sur_alternative && sp <= pile.base {
        return false;
    }

    let uc = sp + 8;
    let mcontext = uc + UC_MCONTEXT;
    let siginfo = uc + UCONTEXT_SIZE;

    // Remise a zero : le gestionnaire peut lire des champs qu'on ne renseigne
    // pas (uc_link, pile alternative), ils doivent etre nuls et non aleatoires.
    let zeros = alloc::vec![0u8; SIGFRAME_SIZE as usize];
    if !user_write(sp, &zeros) {
        return false;
    }

    let put = |offset: u64, value: u64| user_write(offset, &value.to_le_bytes());

    // Adresse de retour : le trampoline de la libc, qui appellera rt_sigreturn.
    let mut ok = put(sp, action.restorer);

    // uc_mcontext : l'integralite de l'etat interrompu.
    ok &= put(mcontext + SC_R8, frame.r8);
    ok &= put(mcontext + SC_R9, frame.r9);
    ok &= put(mcontext + SC_R10, frame.r10);
    ok &= put(mcontext + SC_R11, frame.r11);
    ok &= put(mcontext + SC_R12, frame.r12);
    ok &= put(mcontext + SC_R13, frame.r13);
    ok &= put(mcontext + SC_R14, frame.r14);
    ok &= put(mcontext + SC_R15, frame.r15);
    ok &= put(mcontext + SC_RDI, frame.rdi);
    ok &= put(mcontext + SC_RSI, frame.rsi);
    ok &= put(mcontext + SC_RBP, frame.rbp);
    ok &= put(mcontext + SC_RBX, frame.rbx);
    ok &= put(mcontext + SC_RDX, frame.rdx);
    ok &= put(mcontext + SC_RAX, frame.rax);
    ok &= put(mcontext + SC_RCX, frame.rcx);
    ok &= put(mcontext + SC_RSP, frame.rsp);
    ok &= put(mcontext + SC_RIP, frame.rip);
    ok &= put(mcontext + SC_EFLAGS, frame.rflags);
    ok &= put(mcontext + SC_CS, frame.cs);
    ok &= put(mcontext + SC_FPSTATE, fp);
    ok &= user_write(fp, &Vecteurs::capture().0);

    // uc_stack : la pile alternative telle qu'elle etait, a retablir au retour.
    ok &= user_write(uc + UC_STACK, &pile.octets(frame.rsp));

    // uc_sigmask : le masque a restaurer au retour du gestionnaire.
    ok &= put(uc + UC_SIGMASK, old_mask);

    ok &= user_write(siginfo, &info.octets());

    if !ok {
        return false;
    }

    if pile.drapeaux & SS_AUTODISARM != 0 {
        *pile = PileSignaux::AUCUNE;
    }

    // Detournement : le gestionnaire recoit (signum, &siginfo, &ucontext).
    frame.rsp = sp;
    frame.rip = action.handler;
    frame.rdi = info.signal as u64;
    frame.rsi = siginfo;
    frame.rdx = uc;
    // L'ABI n'exige pas de valeur particuliere pour rax, mais une libc peut
    // supposer que les registres variadiques sont coherents : 0 = pas de
    // registre vectoriel utilise.
    frame.rax = 0;
    true
}

/// `rt_sigreturn` : restaure l'etat sauvegarde par [`deliver`].
///
/// Renvoie le masque de signaux a retablir, ou `None` si la trame est
/// illisible.
pub fn restore(frame: &mut TrapFrame, pile: &mut PileSignaux) -> Option<u64> {
    // Le trampoline a depile l'adresse de retour : rsp designe `ucontext`.
    let uc = frame.rsp;
    if uc >= 1 << 47 { return None; }
    let mcontext = uc + UC_MCONTEXT;

    let read = |offset: u64| -> Option<u64> {
        let bytes = user_read(offset, 8)?;
        let mut value = [0u8; 8];
        value.copy_from_slice(&bytes);
        Some(u64::from_le_bytes(value))
    };

    frame.r8 = read(mcontext + SC_R8)?;
    frame.r9 = read(mcontext + SC_R9)?;
    frame.r10 = read(mcontext + SC_R10)?;
    frame.r11 = read(mcontext + SC_R11)?;
    frame.r12 = read(mcontext + SC_R12)?;
    frame.r13 = read(mcontext + SC_R13)?;
    frame.r14 = read(mcontext + SC_R14)?;
    frame.r15 = read(mcontext + SC_R15)?;
    frame.rdi = read(mcontext + SC_RDI)?;
    frame.rsi = read(mcontext + SC_RSI)?;
    frame.rbp = read(mcontext + SC_RBP)?;
    frame.rbx = read(mcontext + SC_RBX)?;
    frame.rdx = read(mcontext + SC_RDX)?;
    frame.rax = read(mcontext + SC_RAX)?;
    frame.rcx = read(mcontext + SC_RCX)?;
    frame.rsp = read(mcontext + SC_RSP)?;
    frame.rip = read(mcontext + SC_RIP)?;
    // On ne restaure que les drapeaux modifiables depuis le ring 3, et on
    // impose IF : un gestionnaire ne doit pas pouvoir revenir avec les
    // interruptions masquees.
    let flags = read(mcontext + SC_EFLAGS)?;
    frame.rflags = (flags & 0x0000_08D5) | 0x202;

    if frame.rip >= 1 << 47 || frame.rsp >= 1 << 47 {
        return None;
    }
    let mask = read(uc + UC_SIGMASK)?;
    let fp = read(mcontext + SC_FPSTATE)?;
    if fp != 0 {
        Vecteurs::restaure(fp)?;
    }
    // Comme Linux : une pile refusee (le programme y est encore, ou a ecrit
    // n'importe quoi) laisse la pile en place.
    let _ = pile.pose(PileSignaux::lit(uc + UC_STACK)?, frame.rsp);
    Some(mask)
}

/// Lit une `struct sigaction` (disposition noyau) depuis l'espace utilisateur.
pub fn read_sigaction(addr: u64) -> Option<SigAction> {
    let bytes = user_read(addr, 32)?;
    let word = |i: usize| {
        let mut value = [0u8; 8];
        value.copy_from_slice(&bytes[i * 8..i * 8 + 8]);
        u64::from_le_bytes(value)
    };
    Some(SigAction { handler: word(0), flags: word(1), restorer: word(2), mask: word(3) })
}

/// Ecrit une `struct sigaction` vers l'espace utilisateur.
pub fn write_sigaction(addr: u64, action: &SigAction) -> bool {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(&action.handler.to_le_bytes());
    bytes.extend_from_slice(&action.flags.to_le_bytes());
    bytes.extend_from_slice(&action.restorer.to_le_bytes());
    bytes.extend_from_slice(&action.mask.to_le_bytes());
    user_write(addr, &bytes)
}
