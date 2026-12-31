//! BOUCHAUD_INSTALLATION_V1 : ouvrir un `.bo` telecharge propose de l'installer.
//!
//! La personne lit de qui il vient et ce qu'il pourra lui demander, puis dit oui.
//! La copie est verifiee AVANT de prendre la place : on installe ce qui a ete
//! montre, ou rien. Le panneau est celui des permissions (`question.rs`).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use crate::fs::ramfs;
use crate::gui::bibliotheque::NATIVE;
use crate::gui::notifications::{pose, Cible, Icone};
use crate::kernel::security::natif::{self, Manifeste};
use crate::kernel::security::permissions::{self, Editeur};
use crate::kernel::security::autorisations;
use crate::kernel::sync::{signale_interface, SourceReveil, SpinLock};
use crate::kernel::task;

#[derive(Clone)]
pub struct Proposition {
    source: String,
    /// `.../Applications/NOM.bo` : le nom vient du manifeste, pas du fichier
    /// (« Carnet (1).bo » est toujours Carnet).
    cible: String,
    editeur: Editeur,
    empreinte: [u8; 64],
    pub nom: String,
    pub version: String,
    /// La version qu'elle remplace.
    pub ancienne: Option<String>,
    pub acces: String,
    /// Une mise a jour de fond (`maj_applications.rs`) : elle ne s'ouvre pas.
    discrete: bool,
}

impl Proposition {
    pub fn editeur(&self) -> String { self.editeur.montre() }
}

/// Ce que devient la demande d'ouvrir une application native : la decision est au noyau,
/// la fenetre au bureau.
pub use crate::kernel::bureau::Ouverture;

pub enum Suite { Propose(Proposition), Ouvre(String) }

/// Deja la ou les applications vivent : rien a installer.
pub fn installee(chemin: &str) -> bool {
    permissions::application_de(chemin).is_some() || ["/bin/", "/usr/"].iter().any(|r| chemin.starts_with(r))
}

fn resout(chemin: &str) -> Option<usize> { ramfs::fs().resolve(chemin, 0) }

/// Que faire de ce fichier ? L'erreur est pour la personne.
pub fn examine(source: &str, node: usize, m: &Manifeste) -> Result<Suite, String> {
    let fichier = format!("{}{NATIVE}", m.nom);
    if !natif::nom_valide(&fichier) || fichier.starts_with('.') || fichier.len() > 64 {
        return Err("Son nom ne peut pas être celui d'un fichier.".into());
    }
    if resout(&format!("/usr/share/bouchaud/applications/{fichier}")).is_some() {
        return Err(format!("{} fait déjà partie du système.", m.nom));
    }
    let (editeur, empreinte) = autorisations::editeur_de(node)?;
    let presente = permissions::RACINES.iter().map(|r| format!("{r}{fichier}")).find_map(|c| resout(&c).map(|n| (c, n)));
    let (cible, ancienne) = match presente {
        Some((cible, n)) => {
            // Illisible ou abimee : ce qui la remplace vaut mieux.
            if let Ok((e, h)) = autorisations::signataire(n) {
                if h == empreinte && e == editeur { return Ok(Suite::Ouvre(cible)); }
                if !autorisations::meme_editeur(&e, &editeur) {
                    return Err(format!("Une autre application s'appelle déjà {}. Désinstallez-la d'abord dans Permissions.", m.nom));
                }
            }
            (cible, crate::kernel::exec::manifeste(n).ok().flatten().map(|m| m.version))
        }
        None => (format!("{}/{fichier}", crate::kernel::native::stockage::dossier_applications()
            .map_err(|_| String::from("Aucun disque où la ranger."))?), None),
    };
    autorisations::accepterait(&cible, &editeur)?;
    let mut acces: Vec<String> = Vec::new();
    if !m.reseau.is_empty() { acces.push(format!("Internet ({})", crate::kernel::security::natif::lieux(&m.reseau))); }
    if m.ecoute.is_some() { acces.push("votre réseau local".into()); }
    if m.documents { acces.push("vos documents".into()); }
    if m.cles { acces.push("vos clés USB".into()); }
    let acces = if acces.is_empty() { "Elle ne demandera aucun accès.".into() } else { format!("Pourra demander : {}.", acces.join(", ")) };
    Ok(Suite::Propose(Proposition {
        source: source.into(), cible, editeur, empreinte, nom: m.nom.clone(), version: m.version.clone(), ancienne, acces, discrete: false,
    }))
}

/// Une copie peut etre longue : elle ne se fait pas sur le fil du bureau. Un seul
/// fil a la fois : deux installations de la meme application se marcheraient dessus.
struct File { attente: Vec<Proposition>, au_travail: bool }
static A_FAIRE: SpinLock<File> = SpinLock::new(File { attente: Vec::new(), au_travail: false });

/// La personne a dit oui.
pub fn accepte(p: Proposition) {
    if autorisations::ouverte(&p.cible) {
        return pose(Icone::Alerte, &format!("Fermez d'abord {}", p.nom), "Puis recommencez.", Cible::Aucune);
    }
    confie(p, false);
}

pub fn confie(p: Proposition, discrete: bool) {
    {
        let mut f = A_FAIRE.lock();
        f.attente.push(Proposition { discrete, ..p });
        if core::mem::replace(&mut f.au_travail, true) { return; }
    }
    if !task::spawn_noyau(fil, "installe-application") { travaille(); }
}

fn fil() -> ! {
    travaille();
    task::exit_current(0)
}

fn travaille() {
    loop {
        let p = {
            let mut f = A_FAIRE.lock();
            if f.attente.is_empty() { f.au_travail = false; return; }
            f.attente.remove(0)
        };
        let fait = installe(&p);
        crate::serial_println!("BOUCHAUD_INSTALLATION nom=\"{}\" version={} remplace={} resultat={}", p.nom, p.version,
            p.ancienne.as_deref().unwrap_or("-"), fait.as_ref().err().map_or("ok", |r| r));
        if fait.is_ok() {
            crate::kernel::historique::note(&match &p.ancienne {
                Some(a) => format!("{} est passé de la {a} à la {}", p.nom, p.version),
                None => format!("{} {} est installé", p.nom, p.version),
            }, if p.discrete { "Mise à jour automatique, signée par le même éditeur" } else { "Vous l'avez accepté" }, "", "");
        }
        match fait {
            Ok(()) if p.discrete => pose(Icone::Stockage, &format!("{} est à jour", p.nom), &format!("La {} est installée.", p.version),
                Cible::Application { chemin: p.cible, titre: p.nom, zone: (700, 480) }),
            Ok(()) => {
                pose(Icone::Stockage, &format!("{} est installé{}", p.nom, if p.ancienne.is_some() { " : à jour" } else { "" }),
                    "Retrouvez-le dans le lanceur.", Cible::Aucune);
                crate::gui::apps::demande_native(p.cible);
                signale_interface(SourceReveil::Explicite);
            }
            Err(raison) => pose(Icone::Alerte, &format!("{} n'est pas installé", p.nom), &raison, Cible::Aucune),
        }
    }
}

fn installe(p: &Proposition) -> Result<(), String> {
    let source = resout(&p.source).ok_or("Le fichier n'est plus là.")?;
    let (dossier, fichier) = p.cible.rsplit_once('/').ok_or("Aucun disque où la ranger.")?;
    let parent = resout(dossier).ok_or("Aucun disque où la ranger.")?;
    // Une autre a pu prendre la place depuis la question.
    if let Some(n) = resout(&p.cible) {
        if autorisations::signataire(n).is_ok_and(|(e, _)| !autorisations::meme_editeur(&e, &p.editeur)) {
            return Err("Une autre application a pris ce nom entre-temps.".into());
        }
    }
    let copie = depose(source, parent, fichier)?;
    // Le fichier a pu changer depuis qu'il a ete montre.
    if autorisations::editeur_de(copie)? != (p.editeur, p.empreinte) {
        ramfs::fs().libere_noeud(copie);
        return Err("Le fichier a changé entre-temps.".into());
    }
    // Ce qui marche se garde d'abord ; abime, il n'y a rien a garder.
    let ancienne = ramfs::fs().find_child(parent, fichier);
    if let Some(n) = ancienne.filter(|&n| autorisations::editeur_de(n).is_ok()) {
        if let Err(raison) = crate::gui::epreuve::garde(fichier, n) {
            ramfs::fs().libere_noeud(copie);
            return Err(raison);
        }
    }
    remplace(copie, parent, fichier)?;
    crate::gui::maj_applications::retire(&p.source);
    crate::kernel::partage::balaie();
    if ecrit_tout() { Ok(()) } else { Err("Le disque n'a pas répondu : à refaire après un redémarrage.".into()) }
}

/// Copie `source` a cote de la place de `fichier`, ou `remplace` la prendra.
pub(super) fn depose(source: usize, parent: usize, fichier: &str) -> Result<usize, String> {
    let provisoire = format!(".installe-{fichier}");
    {
        // Une seule prise : ce qu'une installation coupee avait laisse.
        let mut fs = ramfs::fs();
        if let Some(n) = fs.find_child(parent, &provisoire) { fs.libere_noeud(n); }
    }
    Ok(crate::fs::operations::copie_entiere(source, parent, &provisoire)?)
}

/// Tout ce qui vient de changer, sur les deux volumes de la personne.
pub(super) fn ecrit_tout() -> bool {
    let atelier = !crate::fs::durabilite::perte(&crate::fs::atelier::synchronise());
    crate::fs::persistance::synchronise().is_ok() && atelier
}

/// `copie`, deja dans `parent`, prend la place de `fichier`.
pub(super) fn remplace(copie: usize, parent: usize, fichier: &str) -> Result<(), String> {
    {
        let mut fs = ramfs::fs();
        let ancienne = fs.find_child(parent, fichier);
        if ancienne.is_some_and(|n| fs.nodes[n].kind != ramfs::NodeKind::File) {
            fs.libere_noeud(copie);
            return Err("Un dossier porte déjà son nom.".into());
        }
        // Sous une seule prise : l'ancienne ou la nouvelle, jamais ni l'une ni l'autre.
        if let Some(n) = ancienne { fs.libere_noeud(n); }
        if !fs.nodes[copie].set_name(fichier) { fs.libere_noeud(copie); return Err("Son nom ne convient pas.".into()); }
        fs.nodes[copie].mode = 0o755;
        fs.touche(copie);
        fs.touche(parent);
    }
    Ok(())
}

pub fn ouverture(chemin: &str) -> Ouverture {
    let noeud = crate::fs::ramfs::fs().resolve(chemin, 0);
    let lue = noeud.map(|n| crate::kernel::exec::manifeste(n).and_then(|m| {
        match &m {
            Some(m) if !installee(chemin) => return examine(chemin, n, m).map(Err),
            Some(_) => crate::kernel::security::autorisations::reconnait(chemin, n)?,
            None => {}
        }
        Ok(Ok::<_, Suite>(m))
    }));
    match lue {
        Some(Ok(Err(Suite::Propose(p)))) => { crate::gui::question::propose(p); Ouverture::Demandee }
        Some(Ok(Err(Suite::Ouvre(c)))) => Ouverture::Ailleurs(c),
        Some(Ok(Ok(Some(_)))) => {
            // Un fichier telecharge n'a pas le bit d'execution de POSIX. La personne
            // vient de l'ouvrir et son manifeste le confine : c'est l'accord.
            if let Some(n) = noeud {
                let mut fs = crate::fs::ramfs::fs();
                if fs.nodes[n].mode & 0o100 == 0 { fs.nodes[n].mode |= 0o100; fs.note_durable(n); }
            }
            Ouverture::Lance
        }
        Some(Ok(Ok(None))) => Ouverture::Refusee(String::from("Ce fichier n'est pas une application Bouchaud.")),
        Some(Err(raison)) => Ouverture::Refusee(raison),
        None => Ouverture::Refusee(String::from("Le fichier n'est plus là.")),
    }
}

/// Elle ne s'ouvre pas : la version d'avant revient, ou la personne apprend pourquoi.
pub fn ouverture_ratee(chemin: &str, raison: &str) {
    use crate::gui::notifications::{pose, Cible, Icone};
    let nom = crate::gui::bibliotheque::nom_natif(chemin);
    if crate::gui::epreuve::revient(chemin, nom) { return; }
    pose(Icone::Alerte, &alloc::format!("{nom} ne s'ouvre pas"), raison, Cible::Aucune);
}
