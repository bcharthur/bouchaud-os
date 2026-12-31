//! Spotlight cote bureau : ce qu'on cherche, ce qu'on a trouve, ce qui s'ouvre.
//! Les applications du menu, la mise en veille, celles qu'on a installees et les fichiers reels du dossier personnel.

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use crate::fs::ramfs::NodeKind;
use crate::gui::atelier::recherche as r;
use crate::gui::atelier::saisie::{Geste, Saisie};

#[derive(Clone)]
pub enum Quoi {
    Application(usize),
    /// Une application de la bibliotheque, par son executable.
    Installee(String),
    Dossier(String),
    /// Une page des Réglages, et les mots qui y mènent.
    Reglage(&'static str, &'static str),
    Fichier(String),
}

#[derive(Clone)]
pub struct Entree {
    pub nom: String,
    pub quoi: Quoi,
}

pub struct Etat {
    pub requete: Saisie,
    pub resultats: Vec<Entree>,
    pub choix: usize,
    tout: Vec<Entree>,
}

/// Les pages de `reglages_app.cpp`, sous les mots que la personne emploie.
const REGLAGES: [(&str, &str, &str); 11] = [
    ("Wi-Fi", "wifi", "Réglages réseau sans fil"),
    ("Bluetooth", "bluetooth", "Réglages casque enceinte manette appairage"),
    ("Réseau", "reseau", "Réglages internet ethernet câble adresse"),
    ("Système", "systeme", "Réglages santé diagnostic lenteur chaleur version mise à jour"),
    ("Services", "services", "Réglages pilotes"),
    ("Historique", "historique", "Réglages pourquoi annuler changement"),
    ("Données", "donnees", "Réglages confidentialité vie privée mot de passe chiffrement effacer"),
    ("Écran", "ecran", "Réglages luminosité apparence sombre"),
    ("Son", "son", "Réglages volume audio"),
    ("USB", "usb", "Réglages clavier souris clé"),
    ("Matériel", "materiel", "Réglages composants disque"),
];

/// Ce qu'on cherche pour trouver une application dont le nom ne le dit pas.
fn mots(kind: usize) -> &'static str {
    use crate::gui::window as w;
    match kind {
        0 => "Terminal",
        w::KIND_STOCKAGE => "sauvegarde disque clé place",
        w::KIND_PERSONNALISATION => "fond d'écran couleur dock widgets",
        w::KIND_ENERGIE => "batterie veille consommation",
        w::KIND_PERMISSIONS => "autorisations accès sécurité",
        _ => "",
    }
}

/// Plafond du parcours : au-dela, les fichiers ne sont pas indexes.
const MAX_FICHIERS: usize = 600;

static mut ETAT: Option<Etat> = None;

/// SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
pub fn etat() -> Option<&'static mut Etat> {
    unsafe { (*core::ptr::addr_of_mut!(ETAT)).as_mut() }
}

/// L'application que la personne a choisi d'ouvrir depuis l'Assistant.
static DEMANDEE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

/// Une application du lanceur, par son nom exact ; faux pour tout le reste.
pub fn demande_application(nom: &str) -> bool {
    let Some(rang) = crate::gui::window::MENU.iter().take(crate::gui::window::applications())
        .position(|(n, _)| *n == nom) else { return false };
    DEMANDEE.store(rang, core::sync::atomic::Ordering::Release);
    true
}

pub fn prends_rang() -> Option<usize> {
    Some(DEMANDEE.swap(usize::MAX, core::sync::atomic::Ordering::AcqRel)).filter(|r| *r != usize::MAX)
}

pub fn prends_demande() -> Option<Entree> {
    #[cfg(bureau_ring3)]
    let rang = crate::relais::application_par_nom()?;
    #[cfg(not(bureau_ring3))]
    let rang = prends_rang()?;
    crate::gui::window::MENU.get(rang).map(|(nom, kind)| Entree { nom: String::from(*nom), quoi: Quoi::Application(*kind) })
}

static A_FERMER: crate::kernel::sync::SpinLock<Option<String>> = crate::kernel::sync::SpinLock::new(None);

/// Fermer l'application de ce nom, ou de ce programme, demande au clavier.
pub fn demande_fermeture(nom: &str) {
    *A_FERMER.lock() = Some(String::from(nom));
    crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
}

pub fn prends_fermeture() -> Option<String> {
    #[cfg(bureau_ring3)]
    return crate::relais::fermeture();
    #[cfg(not(bureau_ring3))]
    A_FERMER.lock().take()
}

/// Prepare l'index a l'ouverture : il decrit les fichiers de cet instant.
pub fn ouvre() {
    let n = crate::gui::window::applications();
    let mut tout: Vec<Entree> = crate::gui::window::MENU.iter().take(n)
        .map(|(nom, kind)| Entree { nom: String::from(*nom), quoi: Quoi::Application(*kind) })
        .collect();
    tout.push(Entree { nom: String::from("Mettre en veille"), quoi: Quoi::Application(crate::gui::window::KIND_VEILLE) });
    tout.extend(REGLAGES.iter().map(|(nom, page, mots)| Entree { nom: String::from(*nom), quoi: Quoi::Reglage(page, mots) }));
    crate::gui::bibliotheque::rafraichit();
    tout.extend(crate::gui::bibliotheque::liste().iter()
        .map(|a| Entree { nom: a.nom.clone(), quoi: Quoi::Installee(a.exec.clone()) }));
    let racine = crate::fs::dossiers::dossier_personnel();
    {
        let fs = crate::fs::ramfs::fs();
        if let Some(depart) = fs.resolve(&racine, 0) {
            let mut a_voir = alloc::vec![(depart, racine.clone())];
            let mut vus = 0;
            while let Some((dossier, chemin)) = a_voir.pop() {
                let Ok(enfants) = fs.enfants_lisibles(dossier) else { continue };
                for i in enfants {
                    if vus >= MAX_FICHIERS {
                        break;
                    }
                    let noeud = &fs.nodes[i];
                    let nom = String::from(noeud.name_str());
                    if nom.starts_with('.') {
                        continue;
                    }
                    let complet = alloc::format!("{}/{}", chemin.trim_end_matches('/'), nom);
                    vus += 1;
                    if noeud.kind == NodeKind::Dir {
                        a_voir.push((i, complet.clone()));
                        tout.push(Entree { nom, quoi: Quoi::Dossier(complet) });
                    } else {
                        tout.push(Entree { nom, quoi: Quoi::Fichier(complet) });
                    }
                }
            }
        }
    }
    unsafe {
        *core::ptr::addr_of_mut!(ETAT) = Some(Etat {
            requete: Saisie::default(), resultats: Vec::new(), choix: 0, tout,
        });
    }
}

impl Etat {
    /// Ce que montre le panneau : les resultats, ou la phrase qui dit qu'il n'y en a pas.
    pub fn lignes(&self) -> usize { if self.requete.texte().trim().is_empty() { 0 } else { self.resultats.len().max(1) } }

    fn cherche(&mut self) {
        let noms: Vec<String> = self.tout.iter().map(|e| match e.quoi {
            Quoi::Application(kind) if !mots(kind).is_empty() => alloc::format!("{} {}", e.nom, mots(kind)),
            Quoi::Reglage(_, mots) => alloc::format!("{} {}", e.nom, mots),
            _ => e.nom.clone(),
        }).collect();
        self.resultats = r::meilleurs(self.requete.texte(), noms.iter().map(String::as_str))
            .into_iter().map(|i| self.tout[i].clone()).collect();
        self.choix = 0;
    }

    /// Une touche de saisie ; `mots` : Ctrl est tenu.
    pub fn saisit(&mut self, geste: Geste, mots: bool) {
        if self.requete.geste(geste, mots, 80) {
            self.cherche();
        }
    }

    pub fn descend(&mut self) {
        if self.choix + 1 < self.resultats.len() {
            self.choix += 1;
        }
    }

    pub fn monte(&mut self) {
        self.choix = self.choix.saturating_sub(1);
    }
}
