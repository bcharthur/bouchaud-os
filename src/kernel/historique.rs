//! BOUCHAUD_HISTORIQUE_V1, cote noyau : note ce que la machine change, le garde
//! dans `/persist/.bouchaud/historique` et defait ce qui peut l'etre. Le recit et
//! ses regles : `bouchaud_agent_core::historique`.

use alloc::string::String;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::{AcqRel, Acquire, Release}};
use bouchaud_agent_core::historique::{self as h, Historique, Note};
use crate::gui::atelier::reglages;
use crate::kernel::{sync::SpinLock, task};

const DOSSIER: &str = ".bouchaud";
const FICHIER: &str = "historique";
/// Attendre la fin d'un geste avant d'ecrire.
const CALME_MS: u64 = 3_000;

static REGISTRE: SpinLock<Historique> = SpinLock::new(Historique::neuf());
static CHARGE: AtomicBool = AtomicBool::new(false);
static A_ECRIRE: AtomicU64 = AtomicU64::new(0);
static ECRIT: AtomicBool = AtomicBool::new(false);

fn maintenant_s() -> i64 { crate::kernel::abi::realtime_ns_ancree().map_or(0, |ns| (ns / 1_000_000_000) as i64) }

/// `retour` : ce que `annule` rendra ; vide, rien ne defait ce fait d'ici.
pub fn note(quoi: &str, pourquoi: &str, cle: &str, retour: &str) {
    crate::serial_println!("BOUCHAUD_HISTORIQUE quoi=\"{}\" pourquoi=\"{}\" annulable={}", quoi, pourquoi, !retour.is_empty() as u8);
    charge();
    REGISTRE.lock().note(maintenant_s(), Note { quoi, pourquoi, cle, retour });
    A_ECRIRE.store(crate::kernel::timer::monotonic_ms() + CALME_MS, Release);
}

/// Les reglages que la personne touche, releves avant et apres un geste.
pub struct Reglages { volume: u8, muet: bool, luminosite: u8, choix: String }

impl Reglages {
    pub fn releve() -> Self {
        use crate::drivers::ac97;
        Self { volume: ac97::volume(), muet: ac97::muet(), luminosite: reglages::luminosite(), choix: reglages::personnalisation() }
    }

    /// Note ce qui a change depuis ; `ou` dit d'ou vient le geste.
    pub fn note(self, ou: &str) {
        let neuf = Self::releve();
        if neuf.volume != self.volume {
            // Regler le volume retablit le son : les deux reviennent ensemble.
            let (dit, muet) = if self.muet && !neuf.muet { (", son rétabli", "&muet=1") } else { ("", "") };
            note(&alloc::format!("Volume : {} → {} %{dit}", self.volume, neuf.volume), ou, "volume", &alloc::format!("volume={}{muet}", self.volume));
        } else if neuf.muet != self.muet {
            note(if neuf.muet { "Son coupé" } else { "Son rétabli" }, ou, "muet", &alloc::format!("muet={}", self.muet as u8));
        }
        if neuf.luminosite != self.luminosite {
            note(&alloc::format!("Luminosité : {} → {} %", self.luminosite, neuf.luminosite), ou, "luminosite", &alloc::format!("luminosite={}", self.luminosite));
        }
        for (cle, avant, apres) in h::differences(&self.choix, &neuf.choix) {
            let Some(quoi) = h::dit_choix(cle, avant, apres) else { continue };
            note(&quoi, ou, &alloc::format!("perso.{cle}"), &alloc::format!("perso:{cle}={avant}"));
        }
    }
}

/// Avant que le disque n'ait rendu les faits d'hier, les numeros peuvent encore
/// changer : rien ne s'annule sur un numero provisoire.
fn numeros_surs() -> bool {
    use crate::fs::persistance::{etat_montage, EtatMontage};
    CHARGE.load(Acquire) || matches!(etat_montage(), EtatMontage::SansZone | EtatMontage::Echec(_))
}

/// D'ou vient un geste qui en annule un autre.
pub const ANNULATION: &str = "Vous avez annulé un changement";

/// Le bureau n'a pas pu appliquer l'annulation du dernier fait sur `cle` : elle
/// reste possible.
pub fn rends(cle: &str) {
    let mut r = REGISTRE.lock();
    let numero = r.dernier_annule(cle).map(|f| f.numero);
    if let Some(n) = numero { r.n_a_pas_pu(n); }
    A_ECRIRE.store(crate::kernel::timer::monotonic_ms() + CALME_MS, Release);
    crate::serial_println!("BOUCHAUD_HISTORIQUE_RENDU cle={} numero={}", cle, numero.unwrap_or(0));
}

/// Defait un fait. `Err` : une phrase pour la personne.
pub fn annule(numero: u32) -> Result<String, &'static str> {
    use crate::kernel::security::{autorisations, permissions::PERMISSIONS};
    charge();
    if !numeros_surs() { return Err("L'historique n'est pas encore lu. Réessayez dans un instant."); }
    let (retour, quoi) = {
        let mut r = REGISTRE.lock();
        let retour = r.annule(numero).ok_or("Ce changement ne s'annule pas d'ici.")?;
        (retour, r.trouve(numero).map_or(String::new(), |f| f.quoi.clone()))
    };
    let fait = if let Some((cle, nom)) = retour.strip_prefix("permission:").and_then(|r| r.split_once('=')) {
        // Un acces accorde se reprend ; l'inverse se fait dans Permissions, en
        // sachant ce qu'on accorde.
        PERMISSIONS.into_iter().find(|p| p.cle() == cle).map(|p| autorisations::decide(autorisations::numero(nom), p, false)).is_some()
    } else {
        use crate::gui::reglage_demande::{demande_reglage_de, lit_retour};
        // Une Personnalisation est un seul reglage, quoi que contienne sa valeur.
        let gestes: Option<alloc::vec::Vec<_>> = if retour.starts_with("perso:") { lit_retour(&retour).map(|r| alloc::vec![r]) }
            else { retour.split('&').map(lit_retour).collect() };
        gestes.map(|g| g.into_iter().for_each(|r| demande_reglage_de(r, ANNULATION))).is_some()
    };
    A_ECRIRE.store(crate::kernel::timer::monotonic_ms() + CALME_MS, Release);
    if !fait { REGISTRE.lock().n_a_pas_pu(numero); }
    crate::serial_println!("BOUCHAUD_HISTORIQUE_ANNULE numero={} retour=\"{}\" fait={}", numero, retour, fait as u8);
    if fait { Ok(quoi) } else { Err("Ce changement n'a pas pu être annulé.") }
}

/// `historique [MOT]`
pub fn raconte(mot: &str) -> String {
    charge();
    REGISTRE.lock().raconte(mot, maintenant_s())
}

/// Pour les Reglages : `fait=NUMERO TAB QUOI TAB POURQUOI TAB AGE TAB ETAT`, ou
/// ETAT vaut 0 (rien a faire), 1 (peut s'annuler) ou 2 (annule). Ne charge rien :
/// appelee pendant une lecture de fichier.
pub fn lignes(t: &mut String) {
    if !numeros_surs() { return; }
    let maintenant = maintenant_s();
    for f in REGISTRE.lock().recents().take(40) {
        let etat = if f.annule { 2 } else { !f.retour.is_empty() as u8 };
        let _ = writeln!(t, "fait={}\t{}\t{}\t{}\t{}", f.numero, f.quoi, f.pourquoi, bouchaud_agent_core::incident::il_y_a(maintenant - f.quand_s), etat);
    }
}

/// Le volume personnel arrive apres le bureau : relu jusqu'a le trouver.
fn charge() {
    if CHARGE.load(Acquire) { return; }
    let texte = {
        let fs = crate::fs::ramfs::fs();
        let Some(dossier) = fs.resolve("/persist", 0).and_then(|r| fs.find_child(r, DOSSIER)) else { return };
        fs.find_child(dossier, FICHIER).map(|f| String::from_utf8_lossy(&fs.nodes[f].content.to_vec()).into_owned()).unwrap_or_default()
    };
    if CHARGE.swap(true, AcqRel) { return; }
    let mut r = REGISTRE.lock();
    r.importe(&texte);
    // La version du systeme se compare a la derniere notee.
    let version = crate::kernel::blackbox::BUILD_COMMIT;
    let cle = alloc::format!("systeme.{version}");
    let connue = r.dernier_de("systeme.").map(|f| f.cle.clone());
    if connue.as_ref() == Some(&cle) { return; }
    let quoi = alloc::format!("Bouchaud OS {}", &version[..version.len().min(12)]);
    let pourquoi = if connue.is_none() { "La version en service quand cet historique a commencé" }
        else { "Une autre version du système a démarré ; la précédente reste à côté, prête à revenir" };
    r.note(maintenant_s(), Note { quoi: &quoi, pourquoi, cle: &cle, retour: "" });
    A_ECRIRE.store(crate::kernel::timer::monotonic_ms() + CALME_MS, Release);
}

/// A chaque tour du bureau : lit l'historique des qu'il est la, l'ecrit quand un
/// geste est fini.
pub fn tour(maintenant_ms: u64) {
    static RELUE_MS: AtomicU64 = AtomicU64::new(0);
    if !CHARGE.load(Acquire) && maintenant_ms >= RELUE_MS.load(Acquire) {
        RELUE_MS.store(maintenant_ms + 500, Release);
        charge();
    }
    let quand = A_ECRIRE.load(Acquire);
    if quand == 0 || maintenant_ms < quand || !CHARGE.load(Acquire) || ECRIT.swap(true, AcqRel) { return; }
    A_ECRIRE.store(0, Release);
    // Le disque peut etre lent : hors du fil du bureau.
    if !task::spawn_noyau(fil, "historique") { ECRIT.store(false, Release); A_ECRIRE.store(maintenant_ms + 10_000, Release); }
}

fn fil() -> ! {
    let r = range().and_then(|()| crate::fs::persistance::synchronise().map(|_| ()).map_err(|e| e.phrase()));
    if let Err(e) = r { crate::serial_println!("BOUCHAUD_HISTORIQUE_NON_ECRIT raison={}", e); }
    ECRIT.store(false, Release);
    task::exit_current(0)
}

fn range() -> Result<(), &'static str> {
    let texte = REGISTRE.lock().exporte();
    let mut fs = crate::fs::ramfs::fs();
    let dossier = fs.resolve("/persist", 0).and_then(|r| fs.find_child(r, DOSSIER)).ok_or("zone persistante absente")?;
    let fichier = fs.touch_at(dossier, FICHIER)?;
    (fs.nodes[fichier].uid, fs.nodes[fichier].gid, fs.nodes[fichier].mode) = (0, 0, 0o600);
    fs.write_node(fichier, &texte);
    Ok(())
}
