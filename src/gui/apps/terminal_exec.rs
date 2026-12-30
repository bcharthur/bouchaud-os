//! Ce que Bouchaud Commande fait tourner sans arreter le bureau : un programme
//! de l'anneau 3, relie par des tubes, ou une commande du shell sur un fil a
//! elle. Le compositeur ne peut pas appeler `task::run`, et un `ping` execute
//! dans son tour figeait l'ecran jusqu'a la reponse.
use crate::kernel::{
    exec,
    fd::{self, FdKind, FileDesc},
    sync::SpinLock,
    task,
};
use alloc::{string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

// --- Une commande du shell ------------------------------------------------------

struct Demande { numero: u64, ligne: String, cwd: usize }

pub(crate) struct Resultat { numero: u64, pub(crate) sortie: String, pub(crate) cwd: usize, pub(crate) code: i32 }

static DEMANDE: SpinLock<Option<Demande>> = SpinLock::new(None);
static RESULTATS: SpinLock<Vec<Resultat>> = SpinLock::new(Vec::new());
/// Le shell n'a qu'une sortie capturee : une commande a la fois.
static OCCUPE: AtomicBool = AtomicBool::new(false);
static NUMERO: AtomicU64 = AtomicU64::new(1);
/// Le fil qui execute la ligne (0 : aucun) ; lui seul a le droit d'attendre.
static FIL: AtomicU32 = AtomicU32::new(0);
/// Ctrl+C, ou la fenetre fermee : le programme meurt, la suite de la ligne aussi.
static ARRET: AtomicBool = AtomicBool::new(false);
/// Une sortie plus longue n'est plus gardee : la fenetre n'en montre que la fin
/// d'une page, et la garder entiere viderait le tas du noyau.
const SORTIE_MAX: usize = 1 << 20;
/// Vers un tube ou un fichier, tout compte : au-dela, la ligne echoue.
pub(crate) const TRANSMIS_MAX: usize = 8 << 20;

/// Lance `ligne` sur un fil noyau ; `None` si une autre fenetre en execute une.
pub(crate) fn lance_shell(ligne: &str, cwd: usize) -> Option<u64> {
    if OCCUPE.swap(true, Ordering::AcqRel) { return None }
    let numero = NUMERO.fetch_add(1, Ordering::Relaxed);
    ARRET.store(false, Ordering::Release);
    *DEMANDE.lock() = Some(Demande { numero, ligne: String::from(ligne), cwd });
    if !task::spawn_noyau_volume(fil, "commande") {
        *DEMANDE.lock() = None;
        OCCUPE.store(false, Ordering::Release);
        return None;
    }
    Some(numero)
}

fn fil() -> ! {
    {
        let demande = DEMANDE.lock().take();
        if let Some(d) = demande {
            let mut cwd = d.cwd;
            FIL.store(task::current().tid, Ordering::Release);
            let sortie = crate::shell::run_capture(&d.ligne, &mut cwd);
            FIL.store(0, Ordering::Release);
            let r = Resultat { numero: d.numero, sortie, cwd, code: crate::shell::last_status() };
            let mut v = RESULTATS.lock();
            // Une fenetre fermee ne vient jamais chercher le sien.
            if v.len() >= 4 { v.remove(0); }
            v.push(r);
        }
    }
    OCCUPE.store(false, Ordering::Release);
    crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
    task::exit_current(0)
}

pub(crate) fn resultat(numero: u64) -> Option<Resultat> {
    let mut v = RESULTATS.lock();
    let i = v.iter().position(|r| r.numero == numero)?;
    Some(v.remove(i))
}

/// Le code appelant tourne-t-il sur le fil de commande ?
pub(crate) fn sur_son_fil() -> bool {
    let fil = FIL.load(Ordering::Acquire);
    fil != 0 && task::try_current().is_some_and(|t| t.tid == fil)
}

pub(crate) fn interromps() { ARRET.store(true, Ordering::Release) }

pub(crate) fn ligne_interrompue() -> bool { ARRET.load(Ordering::Acquire) && sur_son_fil() }

/// Un programme au milieu d'une ligne (`cd x ; make`, `ls | sort`) : sa sortie
/// rejoint celle de la ligne, `entree` est ce que l'etage d'avant a ecrit.
pub(crate) fn execute(args: &[String], cwd: usize, entree: Option<Vec<u8>>) -> Result<i32, String> {
    if crate::users::session().uid() != 0 {
        return Err(String::from("seul root lance un programme depuis cette fenêtre"));
    }
    let mut c = Commande::lance_separe(args, cwd, entree.is_some(), crate::shell::erreurs_a_part())?;
    if let Some(e) = entree { c.dit(&e); }
    c.ecrivain = None; // fin de l'entree
    let transmet = crate::shell::transmet();
    let (mut reste, mut total) = (Vec::new(), 0usize);
    let code = loop {
        if ARRET.load(Ordering::Acquire) { break 130 }
        let (octets, code) = c.releve();
        let erreurs = c.erreurs();
        let recu = !octets.is_empty() || !erreurs.is_empty();
        crate::shell::note_erreurs(&erreurs);
        if transmet {
            total += octets.len();
            if total > TRANSMIS_MAX { crate::shell::deborde(); break 1 }
            crate::drivers::vga::capture_octets(&octets);
        } else if total < SORTIE_MAX {
            reste.extend_from_slice(&octets);
            total += octets.len();
            // Par lignes entieres : un caractere n'est jamais coupe en deux.
            let fin = if total >= SORTIE_MAX { reste.len() } else { reste.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1) };
            if fin > 0 {
                crate::print!("{}", String::from_utf8_lossy(&reste[..fin]));
                reste.drain(..fin);
            }
            if total >= SORTIE_MAX { crate::println!("\n(sortie coupée à 1 Mio)"); }
        }
        if let Some(code) = code { break code }
        if !recu { task::sleep_ticks(1) }
    };
    if !reste.is_empty() { crate::println!("{}", String::from_utf8_lossy(&reste)) }
    Ok(code)
}

// --- Un programme ----------------------------------------------------------------

pub(crate) struct Commande {
    pub(crate) pid: u32,
    lecteur: FileDesc,
    /// Ses erreurs, quand elles ont leur propre tube.
    erreurs: Option<FileDesc>,
    ecrivain: Option<FileDesc>,
}

impl Commande {
    /// `parle` : le programme lit ses questions sur son entree. Sinon elle est
    /// vide ; aucun caractere du clavier global n'est herite.
    pub(crate) fn lance(args: &[String], cwd: usize, parle: bool) -> Result<Self, String> {
        Self::lance_separe(args, cwd, parle, false)
    }

    fn lance_separe(args: &[String], cwd: usize, parle: bool, separe: bool) -> Result<Self, String> {
        let tube = fd::new_pipe();
        let tube_erreurs = if separe { fd::new_pipe() } else { tube.clone() };
        let lecteur = FileDesc::new(FdKind::Pipe(tube.clone(), true));
        let entree = parle.then(fd::new_pipe);
        let ecrivain = entree.as_ref().map(|t| {
            let mut e = FileDesc::new(FdKind::Pipe(t.clone(), false));
            e.flags = 1; // O_WRONLY
            e
        });
        let mut prepare = |p: &task::Process| {
            let ecrit = |t: &Arc<SpinLock<fd::PipeState>>| {
                let mut d = FileDesc::new(FdKind::Pipe(t.clone(), false));
                d.flags = 1; // O_WRONLY
                d
            };
            // Melees, les deux sorties partagent un seul descripteur, donc un seul ordre.
            let sortie = ecrit(&tube);
            let erreurs = if separe { ecrit(&tube_erreurs) } else { sortie.clone() };
            let source = match &entree {
                Some(t) => FileDesc::new(FdKind::Pipe(t.clone(), true)),
                None => FileDesc::new(FdKind::Null),
            };
            let anciens = {
                let mut table = p.files.lock();
                [table.set(0, source), table.set(1, sortie), table.set(2, erreurs)]
            };
            fd::ferme_hors_verrou(anciens.into_iter().flatten());
            Vec::new()
        };
        let chemin = args.first().ok_or_else(|| String::from("aucun programme"))?;
        let pid = exec::lance_detache(chemin, args, &exec::shell_environment(), cwd, &mut prepare)?;
        let erreurs = separe.then(|| FileDesc::new(FdKind::Pipe(tube_erreurs, true)));
        Ok(Self { pid, lecteur, erreurs, ecrivain })
    }

    /// Tout ce qu'il a dit de travers depuis la derniere fois.
    fn erreurs(&self) -> Vec<u8> {
        let Some(FdKind::Pipe(tube, _)) = self.erreurs.as_ref().map(|e| &e.kind) else { return Vec::new() };
        let octets = core::mem::take(&mut tube.lock().buffer).into_iter().collect::<Vec<u8>>();
        if !octets.is_empty() { fd::notifie_cle(fd::cle_de(tube)) }
        octets
    }

    /// Ecrit sur l'entree du programme.
    pub(crate) fn dit(&self, octets: &[u8]) -> bool {
        let Some(FdKind::Pipe(tube, _)) = self.ecrivain.as_ref().map(|e| &e.kind) else { return false };
        tube.lock().buffer.extend_from_slice(octets);
        fd::notifie_cle(fd::cle_de(tube));
        task::code_de_sortie(self.pid).is_none()
    }

    /// Les octets recus, quatre kilo-octets au plus par tour : un gros flot de
    /// sortie ne monopolise pas le gestionnaire de fenetres. Puis le code, une
    /// fois le programme fini ET son dernier octet lu.
    pub(crate) fn releve(&self) -> (Vec<u8>, Option<i32>) {
        let code = task::code_de_sortie(self.pid);
        let FdKind::Pipe(tube, _) = &self.lecteur.kind else { unreachable!() };
        let (donnees, vide) = prends(tube);
        if !donnees.is_empty() { fd::notifie_cle(fd::cle_de(tube)) }
        if let Some(code) = code.filter(|_| vide) {
            crate::kernel::blackbox::terminal_resultat("gui", code);
            crate::serial_println!("TERMINAL_EXEC_FIN pid={} code={}", self.pid, code);
            return (donnees, Some(code));
        }
        (donnees, None)
    }
}

fn prends(tube: &Arc<SpinLock<fd::PipeState>>) -> (Vec<u8>, bool) {
    let mut t = tube.lock();
    let n = t.buffer.len().min(4096);
    let donnees: Vec<_> = t.buffer.drain(..n).collect();
    let vide = t.buffer.is_empty();
    (donnees, vide)
}

impl Drop for Commande {
    fn drop(&mut self) {
        // Même durée de vie que la fenêtre, comme les clients du bureau.
        let arbre = task::arbre_de(self.pid);
        for &pid in &arbre {
            if task::processus_actif(pid) {
                task::tue_processus(pid, 0);
            }
        }
        task::nettoie_zombies();
        for pid in arbre {
            task::collect_child(pid);
        }
    }
}
