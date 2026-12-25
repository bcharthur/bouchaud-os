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
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

// --- Une commande du shell ------------------------------------------------------

struct Demande { numero: u64, ligne: String, cwd: usize }

pub(crate) struct Resultat { numero: u64, pub(crate) sortie: String, pub(crate) cwd: usize, pub(crate) code: i32 }

static DEMANDE: SpinLock<Option<Demande>> = SpinLock::new(None);
static RESULTATS: SpinLock<Vec<Resultat>> = SpinLock::new(Vec::new());
/// Le shell n'a qu'une sortie capturee : une commande a la fois.
static OCCUPE: AtomicBool = AtomicBool::new(false);
static NUMERO: AtomicU64 = AtomicU64::new(1);

/// Lance `ligne` sur un fil noyau ; `None` si une autre fenetre en execute une.
pub(crate) fn lance_shell(ligne: &str, cwd: usize) -> Option<u64> {
    if OCCUPE.swap(true, Ordering::AcqRel) { return None }
    let numero = NUMERO.fetch_add(1, Ordering::Relaxed);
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
            let sortie = crate::shell::run_capture(&d.ligne, &mut cwd);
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

// --- Un programme ----------------------------------------------------------------

pub(crate) struct Commande {
    pub(crate) pid: u32,
    lecteur: FileDesc,
    ecrivain: Option<FileDesc>,
}

impl Commande {
    /// `parle` : le programme lit ses questions sur son entree. Sinon elle est
    /// vide ; aucun caractere du clavier global n'est herite.
    pub(crate) fn lance(args: &[String], cwd: usize, parle: bool) -> Result<Self, String> {
        let tube = fd::new_pipe();
        let lecteur = FileDesc::new(FdKind::Pipe(tube.clone(), true));
        let entree = parle.then(fd::new_pipe);
        let ecrivain = entree.as_ref().map(|t| {
            let mut e = FileDesc::new(FdKind::Pipe(t.clone(), false));
            e.flags = 1; // O_WRONLY
            e
        });
        let mut prepare = |p: &task::Process| {
            let mut sortie = FileDesc::new(FdKind::Pipe(tube.clone(), false));
            sortie.flags = 1; // O_WRONLY
            let source = match &entree {
                Some(t) => FileDesc::new(FdKind::Pipe(t.clone(), true)),
                None => FileDesc::new(FdKind::Null),
            };
            let anciens = {
                let mut table = p.files.lock();
                [table.set(0, source), table.set(1, sortie.clone()), table.set(2, sortie)]
            };
            fd::ferme_hors_verrou(anciens.into_iter().flatten());
            Vec::new()
        };
        let chemin = args.first().ok_or_else(|| String::from("aucun programme"))?;
        let pid = exec::lance_detache(chemin, args, &exec::shell_environment(), cwd, &mut prepare)?;
        Ok(Self { pid, lecteur, ecrivain })
    }

    /// Ecrit sur l'entree du programme.
    pub(crate) fn dit(&self, texte: &str) -> bool {
        let Some(FdKind::Pipe(tube, _)) = self.ecrivain.as_ref().map(|e| &e.kind) else { return false };
        tube.lock().buffer.extend_from_slice(texte.as_bytes());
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
