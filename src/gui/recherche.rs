//! Spotlight cote bureau : ce qu'on cherche, ce qu'on a trouve, ce qui s'ouvre.
//! Les applications du menu et les fichiers reels du dossier personnel.

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use crate::fs::ramfs::NodeKind;
use crate::gui::atelier::recherche as r;

#[derive(Clone)]
pub enum Quoi {
    Application(usize),
    Dossier(usize),
    Fichier(String),
}

#[derive(Clone)]
pub struct Entree {
    pub nom: String,
    pub quoi: Quoi,
}

impl Entree {
    pub fn dossier(noeud: usize, nom: &str) -> Self { Self { nom: nom.into(), quoi: Quoi::Dossier(noeud) } }
}

pub struct Etat {
    pub requete: String,
    pub resultats: Vec<Entree>,
    pub choix: usize,
    tout: Vec<Entree>,
}

/// Plafond du parcours : au-dela, les fichiers ne sont pas indexes.
const MAX_FICHIERS: usize = 600;

static mut ETAT: Option<Etat> = None;

/// SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
pub fn etat() -> Option<&'static mut Etat> {
    unsafe { (*core::ptr::addr_of_mut!(ETAT)).as_mut() }
}

/// Prepare l'index a l'ouverture : il decrit les fichiers de cet instant.
pub fn ouvre() {
    let n = crate::gui::window::applications();
    let mut tout: Vec<Entree> = crate::gui::window::MENU.iter().take(n)
        .map(|(nom, kind)| Entree { nom: String::from(*nom), quoi: Quoi::Application(*kind) })
        .collect();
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
                        a_voir.push((i, complet));
                        tout.push(Entree { nom, quoi: Quoi::Dossier(i) });
                    } else {
                        tout.push(Entree { nom, quoi: Quoi::Fichier(complet) });
                    }
                }
            }
        }
    }
    unsafe {
        *core::ptr::addr_of_mut!(ETAT) = Some(Etat {
            requete: String::new(), resultats: Vec::new(), choix: 0, tout,
        });
    }
}

impl Etat {
    fn cherche(&mut self) {
        self.resultats = r::meilleurs(&self.requete, self.tout.iter().map(|e| e.nom.as_str()))
            .into_iter().map(|i| self.tout[i].clone()).collect();
        self.choix = 0;
    }

    pub fn tape(&mut self, c: char) {
        if self.requete.chars().count() < 40 && !c.is_control() {
            self.requete.push(c);
            self.cherche();
        }
    }

    pub fn efface(&mut self) {
        self.requete.pop();
        self.cherche();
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
