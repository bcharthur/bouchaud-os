//! Fermeture ordonnee des applications hotes.
//!
//! Un IDE n'ecrit ses reglages qu'en se fermant. Couper la machine, ou tuer
//! l'arbre a la fermeture de la fenetre, les perdait : RustRover oubliait au
//! redemarrage le projet ouvert et sa confiance. Un programme qui TRAITE
//! SIGTERM est donc prie de finir, puis arrete de force passe le delai.
use alloc::{sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::AcqRel};
use crate::kernel::{signal, sync::SpinLock, task, timer};

/// Enregistrer un profil prend une a trois secondes ; xbridge s'accorde 10 s.
const DELAI_MS: u64 = 12_000;

fn traite_sigterm(p: &Arc<task::Process>) -> bool {
    let action = p.signals.lock().actions[signal::SIGTERM as usize - 1].handler;
    action != signal::SIG_DFL && action != signal::SIG_IGN
}

fn fini(pid: u32) -> bool {
    task::process_by_pid(pid).is_none() || task::code_de_sortie(pid).is_some()
}

/// Attend la fin de ces processus ; `false` si le delai a expire.
fn attend(pids: &[u32]) -> bool {
    let fin = timer::monotonic_ms().saturating_add(DELAI_MS);
    while !pids.iter().all(|p| fini(*p)) {
        if timer::monotonic_ms() >= fin {
            return false;
        }
        task::sleep_ticks(timer::ms_to_ticks(50).max(1));
    }
    true
}

/// Avant un redemarrage ou une extinction. Seul le premier de chaque lignee
/// est prie : il ferme lui-meme ses enfants, dans son ordre (xbridge ferme
/// l'IDE AVANT le serveur X dont il depend).
pub fn applications() {
    if task::try_current().is_none() {
        return;
    }
    let pries: Vec<u32> = task::processes().iter()
        .filter(|p| !p.lifecycle.lock().zombie && traite_sigterm(p))
        .filter(|p| !task::process_by_pid(p.parent).is_some_and(|q| traite_sigterm(&q)))
        .map(|p| p.pid)
        .collect();
    if pries.is_empty() {
        return;
    }
    crate::gui::power_screen::progress("Fermeture des applications", 2);
    let debut = timer::monotonic_ms();
    for pid in &pries {
        crate::kernel::abi::proc::send_signal(*pid, signal::SIGTERM);
    }
    let finis = attend(&pries);
    crate::serial_println!("FERMETURE_APPLICATIONS priees={} finies={} ms={}",
        pries.len(), finis as u8, timer::monotonic_ms().saturating_sub(debut));
}

/// Arrete un arbre de processus, sans delai.
pub fn arrete_arbre(pid: u32) {
    let arbre = task::arbre_de(pid);
    for pid in &arbre {
        task::tue_processus(*pid, 0);
    }
    task::nettoie_zombies();
    for pid in arbre {
        task::collect_child(pid);
    }
}

static EN_COURS: SpinLock<Vec<u32>> = SpinLock::new(Vec::new());
static FIL: AtomicBool = AtomicBool::new(false);

/// Ferme le client d'une fenetre. Le bureau n'attend pas : un fil accorde le
/// delai. Sans gestionnaire de SIGTERM, l'arret est immediat.
pub fn client(pid: u32) {
    if fini(pid) || !task::process_by_pid(pid).is_some_and(|p| traite_sigterm(&p)) {
        return arrete_arbre(pid);
    }
    crate::kernel::abi::proc::send_signal(pid, signal::SIGTERM);
    EN_COURS.lock().push(pid);
    if !FIL.swap(true, AcqRel) && !task::spawn_noyau(fil, "fermeture") {
        FIL.store(false, core::sync::atomic::Ordering::Release);
        EN_COURS.lock().retain(|p| *p != pid);
        arrete_arbre(pid);
    }
}

fn fil() -> ! {
    loop {
        let suivant = EN_COURS.lock().pop();
        match suivant {
            Some(pid) => {
                if !attend(&[pid]) {
                    crate::serial_println!("FERMETURE_FORCEE pid={}", pid);
                }
                arrete_arbre(pid);
            }
            None => task::sleep_ticks(timer::ms_to_ticks(200).max(1)),
        }
    }
}
