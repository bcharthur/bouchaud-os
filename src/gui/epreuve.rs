//! BOUCHAUD_EPREUVE_V1 : la mise a jour d'une application s'annule d'elle-meme si
//! la nouvelle version tombe.
//!
//! Avant de remplacer, le systeme garde l'ancien programme et ses donnees, que la
//! nouvelle peut reecrire a sa facon. Elle s'arrete toute seule dans sa premiere
//! minute, ou ne demarre pas : les deux reviennent, et la personne le lit. Elle a
//! tenu, ou la personne l'a refermee : la copie s'en va.

use alloc::format;
use alloc::string::String;
use crate::fs::operations::copie_entiere;
use crate::fs::ramfs;
use crate::gui::notifications::{pose, Cible, Icone};
use crate::kernel::native::stockage;
use crate::kernel::security::{autorisations, chemins};
use crate::kernel::sync::SpinLock;
use crate::kernel::task;

/// Une version qui a tenu ce temps marche.
pub const ESSAI_MS: u64 = 60_000;
const PROGRAMME: &str = "programme";
const DONNEES: &str = "donnees";

fn dossier(commun: &str, fichier: &str) -> Option<usize> {
    stockage::dossiers_sous(&ramfs::fs(), commun).into_iter().find(|d| d.0 == fichier).map(|d| d.1)
}

/// Le programme se range en dernier : present, la copie est entiere.
fn gardee(fichier: &str) -> Option<(usize, usize)> {
    let d = dossier(chemins::VERSIONS_D_AVANT, fichier)?;
    let programme = ramfs::fs().find_child(d, PROGRAMME)?;
    Some((d, programme))
}

/// Garde `programme` et ses donnees avant qu'on le remplace. Une version encore a
/// l'epreuve ne chasse pas celle qui marchait.
pub fn garde(fichier: &str, programme: usize) -> Result<(), String> {
    if gardee(fichier).is_some() { return Ok(()); }
    oublie(fichier);
    let copie = || -> Result<(), &'static str> {
        let chemin = stockage::dossier_d_avant(fichier).map_err(|_| "aucun disque")?;
        let ou = ramfs::fs().resolve(&chemin, 0).ok_or("aucun disque")?;
        if let Some(d) = dossier(chemins::DONNEES_PRIVEES, fichier) { copie_entiere(d, ou, DONNEES)?; }
        copie_entiere(programme, ou, PROGRAMME).map(|_| ())
    };
    copie().map_err(|raison| {
        crate::serial_println!("BOUCHAUD_EPREUVE fichier=\"{}\" suite=non-gardee raison={}", fichier, raison);
        oublie(fichier);
        String::from("Pas assez de place pour garder la version actuelle.")
    })?;
    crate::serial_println!("BOUCHAUD_EPREUVE fichier=\"{}\" suite=commence", fichier);
    Ok(())
}

/// Retire la copie. L'appelant synchronise.
pub fn oublie(fichier: &str) -> bool {
    let Some(d) = dossier(chemins::VERSIONS_D_AVANT, fichier) else { return false };
    let mut fs = ramfs::fs();
    let parent = fs.nodes[d].parent;
    let _ = fs.retire_arbre(d);
    fs.touche(parent);
    true
}

fn nom_de(chemin: &str) -> &str { chemin.rsplit('/').next().unwrap_or(chemin) }

enum Travail { Reussie, Revient { chemin: String, nom: String } }
static A_FAIRE: SpinLock<alloc::vec::Vec<Travail>> = SpinLock::new(alloc::vec::Vec::new());

/// Le disque peut etre lent : hors du fil du bureau.
fn confie(t: Travail) {
    A_FAIRE.lock().push(t);
    if !task::spawn_noyau(fil, "epreuve-application") { travaille(); }
}

fn fil() -> ! {
    travaille();
    task::exit_current(0)
}

fn travaille() {
    loop {
        let Some(t) = A_FAIRE.lock().pop() else { return };
        match t {
            Travail::Reussie => { crate::gui::installation::ecrit_tout(); }
            Travail::Revient { chemin, nom } => {
                let fait = remet(&chemin);
                crate::serial_println!("BOUCHAUD_EPREUVE fichier=\"{}\" suite=annulee resultat={}", nom_de(&chemin), fait.as_deref().unwrap_or_else(|e| e));
                match fait {
                    Ok(version) => pose(Icone::Alerte, &format!("{nom} : mise à jour annulée"),
                        &format!("La {version} est revenue, avec ses données."),
                        Cible::Application { chemin, titre: nom, zone: (700, 480) }),
                    Err(raison) => pose(Icone::Alerte, &format!("{nom} s'est arrêtée"), &raison, Cible::Aucune),
                }
            }
        }
    }
}

/// L'application installee en `chemin` a tenu.
pub fn reussie(chemin: &str) {
    let fichier = nom_de(chemin);
    if !oublie(fichier) { return; }
    crate::kernel::partage::balaie();
    crate::serial_println!("BOUCHAUD_EPREUVE fichier=\"{}\" suite=reussie", fichier);
    confie(Travail::Reussie);
}

/// Elle vient de tomber. Vrai si une version d'avant prend sa place : la personne
/// en sera prevenue ici.
pub fn revient(chemin: &str, nom: &str) -> bool {
    let Some((_, programme)) = gardee(nom_de(chemin)) else { return false };
    // Signee d'une cle retiree depuis, l'ancienne ne vaut plus rien.
    if !autorisations::editeur_de(programme).is_ok_and(|(e, _)| autorisations::accepterait(chemin, &e).is_ok()) { return false; }
    confie(Travail::Revient { chemin: chemin.into(), nom: nom.into() });
    true
}

fn remet(chemin: &str) -> Result<String, String> {
    let (ou, fichier) = chemin.rsplit_once('/').ok_or("Son dossier a disparu.")?;
    let (d, programme) = gardee(fichier).ok_or("La version d'avant a disparu.")?;
    let parent = ramfs::fs().resolve(ou, 0).ok_or("Son dossier a disparu.")?;
    // Celle qui est tombee : les mises a jour de fond ne la rapporteront pas.
    let tombee = ramfs::fs().find_child(parent, fichier);
    if let Some(m) = tombee.and_then(|n| crate::kernel::exec::manifeste(n).ok().flatten()) { crate::gui::maj_applications::note_tombee(fichier, &m.version); }
    let copie = crate::gui::installation::depose(programme, parent, fichier)?;
    crate::gui::installation::remplace(copie, parent, fichier)?;
    // Ses donnees telles qu'elle les avait laissees : la nouvelle a pu les changer.
    if let Some(n) = dossier(chemins::DONNEES_PRIVEES, fichier) {
        let mut fs = ramfs::fs();
        let parent = fs.nodes[n].parent;
        fs.retire_arbre(n)?;
        fs.touche(parent);
        let donnees = fs.find_child(d, DONNEES);
        drop(fs);
        if let Some(donnees) = donnees { copie_entiere(donnees, parent, fichier)?; }
    }
    let version = crate::kernel::exec::manifeste(copie).ok().flatten().map_or(String::new(), |m| m.version);
    crate::kernel::historique::note(&format!("{} est revenu à la version d'avant", fichier.trim_end_matches(".bo")),
        "La nouvelle s'est arrêtée toute seule pendant son essai", "", "");
    oublie(fichier);
    crate::kernel::partage::balaie();
    if crate::gui::installation::ecrit_tout() { Ok(version) } else { Err("Le disque n'a pas répondu.".into()) }
}
