//! BOUCHAUD_MAJ_APPLICATIONS_V1 : les applications se tiennent a jour sans deranger.
//!
//! L'agent (`/bin/bo-ota`, anneau 3) lit ici ce qui est installe, telecharge, et
//! depose dans `PREPAREES`. Il n'a aucune autorite : c'est ici que se verifient
//! l'editeur, la version et les acces. Ce qui n'en demande pas davantage remplace
//! l'ancienne des qu'elle est fermee ; sinon la personne decide. Une version qui
//! est tombee (`epreuve.rs`) ne revient pas.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use bouchaud_update_core::application::plus_recente;
use crate::fs::ramfs;
use crate::gui::bibliotheque::{nom_natif, programmes_natifs};
use crate::gui::installation::{self, Proposition, Suite};
use crate::gui::notifications::{pose, Cible, Icone};
use crate::kernel::exec::manifeste;
use crate::kernel::native::abi::types::{ABI_MAJOR, ABI_MINOR};
use crate::kernel::security::{autorisations, natif::Manifeste};
use crate::kernel::task;

/// En memoire : un redemarrage recommence le telechargement, sans rien laisser.
pub const PREPAREES: &str = "/update/applications";
const TOMBEES: (&str, &str) = ("/persist/.bouchaud", "versions-tombees");
const TOMBEES_MAX: usize = 64;
const PERIODE_MS: u64 = 5_000;

/// Installees par la personne : celles du systeme suivent le systeme.
fn suivies() -> Vec<(usize, String)> {
    programmes_natifs().into_iter().filter(|(_, c)| !c.starts_with("/usr/")).collect()
}

/// `/proc/bouchaud/maj-applications` : fichier, version, celle qui est tombee, et
/// adresse, separes par une tabulation. Vide quand la personne n'en veut pas.
pub fn liste() -> Vec<u8> {
    let mut t = String::new();
    if !crate::gui::atelier::reglages::choix().maj_applications { return t.into_bytes(); }
    for (n, chemin) in suivies() {
        let Ok(Some(m)) = manifeste(n) else { continue };
        let (Some(adresse), Some(fichier)) = (&m.maj, chemin.rsplit('/').next()) else { continue };
        t.push_str(&format!("{fichier}\t{}\t{}\t{adresse}\n", m.version, tombee(fichier).unwrap_or_default()));
    }
    t.into_bytes()
}

fn tombees() -> String {
    let chemin = format!("{}/{}", TOMBEES.0, TOMBEES.1);
    let fs = ramfs::fs();
    fs.resolve(&chemin, 0).map_or(String::new(), |n| String::from_utf8_lossy(&fs.nodes[n].content).into_owned())
}

fn tombee(fichier: &str) -> Option<String> {
    tombees().lines().filter_map(|l| l.split_once('\t')).find(|l| l.0 == fichier).map(|l| l.1.into())
}

/// Cette version vient de tomber. L'appelant synchronise.
pub fn note_tombee(fichier: &str, version: &str) {
    let mut t = format!("{fichier}\t{version}\n");
    for l in tombees().lines().filter(|l| l.split_once('\t').is_some_and(|l| l.0 != fichier)).take(TOMBEES_MAX - 1) {
        t.push_str(l);
        t.push('\n');
    }
    let mut fs = ramfs::fs();
    let Some(d) = fs.resolve(TOMBEES.0, 0) else { return };
    if let Ok(f) = fs.touch_at(d, TOMBEES.1) { let _ = fs.write_node_bytes(f, t.as_bytes()); }
}

pub fn demarre() {
    if !task::spawn_noyau(fil, "maj-applications") { crate::serial_println!("BOUCHAUD_MAJ_APPLICATIONS inactif raison=fil-refuse"); }
}

fn fil() -> ! {
    // (fichier, version) deja traitees : une seule question, un seul essai.
    let mut vues: Vec<(String, String)> = Vec::new();
    loop {
        task::sleep_ticks(crate::kernel::timer::ms_to_ticks(PERIODE_MS));
        // Decoche : ce qui etait deja telecharge ne s'installe pas non plus.
        if !crate::gui::atelier::reglages::choix().maj_applications { continue; }
        for (n, fichier) in preparees() { traite(n, &fichier, &mut vues); }
    }
}

fn preparees() -> Vec<(usize, String)> {
    let fs = ramfs::fs();
    let Some(d) = fs.resolve(PREPAREES, 0) else { return Vec::new() };
    fs.enfants(d).filter(|&n| fs.nodes[n].kind == ramfs::NodeKind::File && fs.nodes[n].name_str().ends_with(crate::gui::bibliotheque::NATIVE))
        .map(|n| (n, String::from(fs.nodes[n].name_str()))).collect()
}

enum Issue { Attend, Demande(Proposition), Installe(Proposition), Jette(String) }

fn traite(node: usize, fichier: &str, vues: &mut Vec<(String, String)>) {
    let Ok(Some(neuve)) = manifeste(node) else { return jette(fichier, "illisible") };
    let cle = (String::from(fichier), neuve.version.clone());
    if vues.contains(&cle) { return; }
    let demande = match juge(node, fichier, &neuve) {
        Issue::Attend => return,
        Issue::Jette(raison) => return jette(fichier, &raison),
        Issue::Demande(p) => {
            pose(Icone::Stockage, &format!("{} {} demande un nouvel accès", p.nom, p.version), "Cliquez pour voir lequel, et décider.",
                Cible::Installation(format!("{PREPAREES}/{fichier}")));
            true
        }
        Issue::Installe(p) => { installation::confie(p, true); false }
    };
    crate::serial_println!("BOUCHAUD_MAJ_APPLICATION fichier=\"{}\" version={} suite={}", fichier, cle.1, if demande { "demande" } else { "installe" });
    vues.push(cle);
}

fn juge(node: usize, fichier: &str, neuve: &Manifeste) -> Issue {
    let jette = |r: &str| Issue::Jette(r.into());
    if nom_natif(fichier) != neuve.nom { return jette("autre-nom"); }
    let Some((ancienne, chemin)) = suivies().into_iter().find(|(_, c)| c.rsplit('/').next() == Some(fichier)) else { return jette("pas-installee") };
    let Ok(Some(actuelle)) = manifeste(ancienne) else { return jette("ancienne-illisible") };
    if actuelle.maj.is_none() { return jette("non-suivie"); }
    if !plus_recente(&neuve.version, &actuelle.version) { return jette("pas-plus-recente"); }
    if tombee(fichier).as_deref() == Some(&neuve.version) { return jette("deja-tombee"); }
    if !neuve.servie_par((ABI_MAJOR, ABI_MINOR)) { return jette("systeme-trop-ancien"); }
    if autorisations::ouverte(&chemin) { return Issue::Attend; }
    if autorisations::signataire(ancienne).is_err() { return jette("ancienne-abimee"); }
    // L'editeur, la signature et les cles retirees : comme une installation a la main.
    match installation::examine(&format!("{PREPAREES}/{fichier}"), node, neuve) {
        Ok(Suite::Propose(p)) if neuve.n_ajoute_rien(&actuelle) => Issue::Installe(p),
        Ok(Suite::Propose(p)) => Issue::Demande(p),
        Ok(Suite::Ouvre(_)) => jette("deja-la"),
        Err(raison) => Issue::Jette(raison),
    }
}

fn jette(fichier: &str, raison: &str) {
    crate::serial_println!("BOUCHAUD_MAJ_APPLICATION fichier=\"{}\" suite=jetee raison=\"{}\"", fichier, raison);
    retire(&format!("{PREPAREES}/{fichier}"));
}

/// Le telechargement a servi, ou ne servira pas.
pub fn retire(chemin: &str) {
    if !chemin.starts_with(PREPAREES) { return; }
    let mut fs = ramfs::fs();
    if let Some(n) = fs.resolve(chemin, 0) { fs.libere_noeud(n); }
}
