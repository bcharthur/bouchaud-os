//! BOUCHAUD_INCIDENT_V1, cote noyau : le bureau constate qu'une application s'est
//! arretee toute seule ; `bouchaud_agent_core::incident` juge et raconte. La
//! personne est prevenue, et peut la rouvrir d'un clic.

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::{AcqRel, Acquire, Release}};
use bouchaud_agent_core::incident::{self, Fin, Incident, Paroles, Registre};
use crate::gui::notifications::{pose, Cible, Icone};
use crate::kernel::{sync::SpinLock, task};

const DOSSIER: &str = ".bouchaud";
const FICHIER: &str = "incidents";

static REGISTRE: SpinLock<Registre> = SpinLock::new(Registre::neuf());
static PAROLES: SpinLock<Paroles> = SpinLock::new(Paroles::neuves());
static CHARGE: AtomicBool = AtomicBool::new(false);
static A_ENREGISTRER: AtomicBool = AtomicBool::new(false);

/// Ce qu'un programme ecrit sur la console.
pub fn ecoute(pid: u32, octets: &[u8]) { PAROLES.lock().ecoute(pid, octets); }

fn maintenant_s() -> i64 { crate::kernel::abi::realtime_ns_ancree().map_or(0, |ns| (ns / 1_000_000_000) as i64) }

/// Une fenetre a perdu son programme sans qu'on l'ait fermee. `rouvre` : ce qu'un
/// clic sur la notification relance. Faux : ce n'est pas un incident.
pub fn constate(pid: u32, code: i32, application: &str, native: bool, ouverte_ms: u64, rouvre: Cible) -> bool {
    let trace = PAROLES.lock().prend(pid);
    let Some(cause) = incident::cause(Fin { code, memoire: task::oom_a_tue(pid), native }) else { return false };
    crate::serial_println!("BOUCHAUD_INCIDENT application=\"{}\" pid={} code={} ouverte_ms={}", application, pid, code, ouverte_ms);
    crate::kernel::historique::note(&alloc::format!("{application} s'est arrêtée toute seule"), &majuscule(&cause), "incident", "");
    charge();
    let fois = REGISTRE.lock().ajoute(Incident {
        quand_s: maintenant_s(), application: application.into(), cause, duree_s: ouverte_ms / 1_000, trace,
    });
    let suite = if rouvre == Cible::Aucune { "Le reste du système va bien." } else { "Cliquez ici pour la rouvrir." };
    let detail = if fois < 3 { String::from(suite) } else { alloc::format!("{fois} fois en un jour. {suite}") };
    // Tout juste mise a jour, la version d'avant revient, et le dit.
    let revient = match &rouvre {
        Cible::Application { chemin, .. } if native && ouverte_ms < crate::gui::epreuve::ESSAI_MS => crate::gui::epreuve::revient(chemin, application),
        _ => false,
    };
    if !revient { pose(Icone::Alerte, &alloc::format!("{application} s'est arrêtée"), &detail, rouvre); }
    A_ENREGISTRER.store(true, Release);
    // Le disque peut etre lent : hors du fil du bureau.
    if !task::spawn_noyau(fil_enregistre, "incidents") { crate::serial_println!("BOUCHAUD_INCIDENTS_NON_ENREGISTRES raison=fil-refuse"); }
    true
}

/// BOUCHAUD_BUREAU_RELEVE_V1 : le bureau lui-meme est tombe, et s'est relance.
pub fn bureau(trace: &str, ouvert_ms: u64, gardees: bool) {
    let cause = String::from(bouchaud_agent_core::incident::cause_du_systeme(trace));
    crate::kernel::historique::note("Le bureau s'est relancé tout seul", &majuscule(&cause), "incident", "");
    charge();
    let fois = REGISTRE.lock().ajoute(Incident {
        quand_s: maintenant_s(), application: "Le bureau".into(), cause, duree_s: ouvert_ms / 1_000, trace: trace.into(),
    });
    let detail = if gardees { "Vos applications sont restées ouvertes." } else { "Il a fallu fermer vos applications : l'erreur revenait." };
    pose(Icone::Alerte, "Le bureau s'est relancé", &if fois < 3 { String::from(detail) } else { alloc::format!("{fois} fois en un jour. {detail}") }, Cible::Aucune);
    A_ENREGISTRER.store(true, Release);
    if !task::spawn_noyau(fil_enregistre, "incidents") { crate::serial_println!("BOUCHAUD_INCIDENTS_NON_ENREGISTRES raison=fil-refuse"); }
}

/// BOUCHAUD_NOYAU_RELEVE_V1 : un service du noyau est tombe, et repart.
pub fn service(nom: &str, trace: &str, repart: bool) {
    let cause = String::from(bouchaud_agent_core::incident::cause_du_systeme(trace));
    crate::kernel::historique::note(&alloc::format!("{nom} : une erreur du système, rattrapée"), &majuscule(&cause), "incident", "");
    charge();
    REGISTRE.lock().ajoute(Incident { quand_s: maintenant_s(), application: nom.into(), cause, duree_s: 0, trace: trace.into() });
    pose(Icone::Alerte, &alloc::format!("{nom} : une erreur du système"),
        if repart { "Il s'est relancé. Vos applications sont restées ouvertes." } else { "L'erreur revient : redémarrez quand vous pourrez." }, Cible::Aucune);
    A_ENREGISTRER.store(true, Release);
    if !task::spawn_noyau(fil_enregistre, "incidents") { crate::serial_println!("BOUCHAUD_INCIDENTS_NON_ENREGISTRES raison=fil-refuse"); }
}

fn majuscule(t: &str) -> String {
    let mut c = t.chars();
    c.next().map_or(String::new(), |p| p.to_uppercase().chain(c).collect())
}

/// `diagnostic incidents`
pub fn raconte() -> String {
    charge();
    REGISTRE.lock().raconte(maintenant_s())
}

/// (application, cause, il y a combien de secondes), le plus recent d'abord.
pub fn recents() -> Vec<(String, String, i64)> {
    charge();
    let maintenant = maintenant_s();
    REGISTRE.lock().recents(maintenant).map(|i| (i.application.clone(), i.cause.clone(), maintenant - i.quand_s)).collect()
}

/// Le volume personnel arrive apres le bureau : relu jusqu'a le trouver.
fn charge() {
    if CHARGE.load(Acquire) { return; }
    let texte = {
        let fs = crate::fs::ramfs::fs();
        let Some(dossier) = fs.resolve("/persist", 0).and_then(|r| fs.find_child(r, DOSSIER)) else { return };
        fs.find_child(dossier, FICHIER).map(|f| String::from_utf8_lossy(&fs.nodes[f].content.to_vec()).into_owned()).unwrap_or_default()
    };
    if !CHARGE.swap(true, AcqRel) { REGISTRE.lock().importe(&texte); }
}

/// La personne supprime les donnees de cette application. L'appelant synchronise.
pub fn oublie(application: &str) {
    charge();
    REGISTRE.lock().oublie(application);
    let _ = range();
}

fn enregistre() -> Result<(), &'static str> {
    range()?;
    crate::fs::persistance::synchronise().map(|_| ()).map_err(|e| e.phrase())
}

fn range() -> Result<(), &'static str> {
    // Sans avoir lu l'ancien, on ne l'ecrase pas.
    charge();
    if !CHARGE.load(Acquire) { return Err("zone persistante absente"); }
    let texte = REGISTRE.lock().exporte();
    let mut fs = crate::fs::ramfs::fs();
    let dossier = fs.resolve("/persist", 0).and_then(|r| fs.find_child(r, DOSSIER)).ok_or("zone persistante absente")?;
    let fichier = fs.touch_at(dossier, FICHIER)?;
    (fs.nodes[fichier].uid, fs.nodes[fichier].gid, fs.nodes[fichier].mode) = (0, 0, 0o600);
    fs.write_node(fichier, &texte);
    Ok(())
}

fn fil_enregistre() -> ! {
    while A_ENREGISTRER.swap(false, AcqRel) {
        match enregistre() {
            Ok(()) => crate::serial_println!("BOUCHAUD_INCIDENTS_ENREGISTRES"),
            Err(e) => crate::serial_println!("BOUCHAUD_INCIDENTS_NON_ENREGISTRES raison={}", e),
        }
    }
    task::exit_current(0)
}
