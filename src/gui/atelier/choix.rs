//! Choisir un fichier pour une application (BOUCHAUD_CHOIX_V1) : ou est chaque
//! chose, ce que fait un geste. PUR, teste par `tools/gui/test_choix.rs`. Le
//! disque est lu par `gui::choix`.

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::question::{Cadre, GARDE_MS, OMBRE};
use super::saisie::{Geste, Saisie};

/// Ce qu'on montre a une personne : ses dossiers, jamais ceux du systeme.
pub const LIEUX: [&str; 4] = ["Documents", "Images", "T\u{e9}l\u{e9}chargements", "Cl\u{e9}s USB"];
/// Le rang des cles : leur racine n'est pas une cle.
pub const CLES: usize = 3;

const LARGEUR: i32 = 680;
const HAUTEUR: i32 = 470;
pub const MARGE: i32 = 22;
const LIEU_L: i32 = 150;
const LIEU_H: i32 = 34;
pub const RANG: i32 = 34;
const TETE: i32 = 76;
const CHAMP_H: i32 = 38;
const PIED: i32 = 62;
const BOUTON: (i32, i32) = (128, 32);
/// Deux clics sur la meme ligne.
const DOUBLE_MS: u64 = 500;
const NOM_MAX: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element { pub nom: String, pub dossier: bool, pub taille: u64 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cible { Lieu(usize), Remonter, Ligne(usize), Annuler, Valider, Fond }

/// Ce que le bureau doit faire apres un geste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effet { Rien, Peindre, Lire, Annuler, Valider }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touche { Echap, Entree, Haut, Bas, Texte(Geste) }

/// Au milieu, sous la barre du haut, comme la question d'une permission.
pub fn cadre((largeur, hauteur): (i32, i32), haut: i32) -> Cadre {
    let w = LARGEUR.min(largeur - 2 * OMBRE);
    Cadre { x: (largeur - w) / 2, y: haut + 18, w, h: HAUTEUR.min(hauteur - haut - 18 - OMBRE) }
}

pub fn zone(ecran: (i32, i32), haut: i32) -> Cadre {
    let c = cadre(ecran, haut);
    Cadre { x: c.x - OMBRE, y: c.y - OMBRE, w: c.w + 2 * OMBRE, h: c.h + 2 * OMBRE }
}

pub fn valider(c: Cadre) -> Cadre {
    Cadre { x: c.x + c.w - MARGE - BOUTON.0, y: c.y + c.h - 15 - BOUTON.1, w: BOUTON.0, h: BOUTON.1 }
}
pub fn annuler(c: Cadre) -> Cadre { Cadre { x: valider(c).x - 12 - BOUTON.0, ..valider(c) } }
pub fn champ(c: Cadre) -> Cadre { Cadre { x: c.x + MARGE, y: c.y + TETE, w: c.w - 2 * MARGE, h: CHAMP_H } }

pub struct Choix {
    pub enregistre: bool,
    /// On choisit une application, pas un fichier : ni dossiers, ni lieux.
    pub applications: bool,
    /// Ou se trouve chacun des `LIEUX` : les dossiers de CETTE personne, ceux
    /// que Fichiers lui montre.
    pub racines: [String; 4],
    pub lieu: usize,
    /// Les dossiers ouverts sous ce lieu.
    pub sous: Vec<String>,
    pub elements: Vec<Element>,
    /// Le dossier montre existe.
    pub present: bool,
    pub choisi: Option<usize>,
    pub defil: usize,
    pub saisie: Saisie,
    pub survol: Option<Cible>,
    /// Ce que le DISQUE a deja sous le nom ecrit ; vrai : autre chose qu'un
    /// fichier. La liste montree est bornee, elle ne peut pas en repondre.
    pub pris: Option<bool>,
    dernier: Option<(usize, u64)>,
    /// La personne a deja fait un geste ici.
    touche: bool,
}

/// Un nom de fichier que la personne peut donner : ni chemin, ni cache.
pub fn nom_donne(texte: &str) -> Option<&str> {
    let nom = texte.trim();
    (!nom.is_empty() && nom.len() <= NOM_MAX && !nom.starts_with('.') && !nom.contains('/')
        && !nom.chars().any(char::is_control)).then_some(nom)
}

impl Choix {
    pub fn neuf(enregistre: bool, propose: &str, racines: [String; 4]) -> Choix {
        Choix {
            enregistre, applications: false, racines, lieu: 0, sous: Vec::new(), elements: Vec::new(), present: false, choisi: None, defil: 0,
            saisie: Saisie::neuve(propose), survol: None, pris: None, dernier: None, touche: false,
        }
    }

    /// Choisir l'une de ces applications (BOUCHAUD_PARTAGE_V1).
    pub fn parmi(noms: impl Iterator<Item = String>) -> Choix {
        let mut c = Choix { applications: true, ..Choix::neuf(false, "", Default::default()) };
        c.montre(Some(noms.map(|nom| Element { nom, dossier: false, taille: 0 }).collect()));
        // Une seule : la designer n'apprend rien. L'accord reste le bouton.
        if c.elements.len() == 1 { c.choisi = Some(0); }
        c
    }

    pub fn racine(&self) -> &String { &self.racines[self.lieu] }

    /// Le dossier montre.
    pub fn dossier(&self) -> String {
        self.sous.iter().fold(self.racine().clone(), |c, s| format!("{c}/{s}"))
    }
    pub fn titre_dossier(&self) -> &str { self.sous.last().map_or(LIEUX[self.lieu], |s| s) }

    /// Ce que contient `dossier()`. `None` : il n'existe pas.
    pub fn montre(&mut self, elements: Option<Vec<Element>>) {
        self.present = elements.is_some();
        self.elements = elements.unwrap_or_default();
        self.elements.sort_by(|a, b| b.dossier.cmp(&a.dossier)
            .then_with(|| a.nom.to_lowercase().cmp(&b.nom.to_lowercase())).then_with(|| a.nom.cmp(&b.nom)));
        (self.choisi, self.defil, self.dernier) = (None, 0, None);
    }

    fn accueille(&self) -> bool { self.present && (self.lieu != CLES || !self.sous.is_empty()) }

    /// Le nom que « Valider » rendrait ; `None` : rien a valider.
    pub fn retenu(&self) -> Option<&str> {
        if self.enregistre {
            let nom = nom_donne(self.saisie.texte())?;
            return (self.accueille() && self.pris != Some(true)).then_some(nom);
        }
        self.elements.get(self.choisi?).filter(|e| !e.dossier).map(|e| e.nom.as_str())
    }

    pub fn remplacera(&self) -> bool {
        self.enregistre && self.retenu().is_some() && self.pris.is_some()
    }

    // --- Geometrie ---------------------------------------------------------------

    fn haut(&self, c: Cadre) -> i32 { c.y + TETE + if self.enregistre { CHAMP_H + 14 } else { 0 } }
    pub fn boite_lieu(&self, c: Cadre, i: usize) -> Cadre {
        Cadre { x: c.x + MARGE - 8, y: self.haut(c) + i as i32 * LIEU_H, w: LIEU_L, h: LIEU_H - 2 }
    }
    /// La ligne du dossier montre ; cliquer remonte.
    pub fn tete(&self, c: Cadre) -> Cadre {
        let x = c.x + MARGE + if self.applications { -10 } else { LIEU_L };
        Cadre { x, y: self.haut(c), w: c.x + c.w - MARGE - x, h: 30 }
    }
    pub fn rang(&self, c: Cadre, i: usize) -> Cadre {
        let t = self.tete(c);
        Cadre { x: t.x, y: t.y + t.h + 4 + i as i32 * RANG, w: t.w, h: RANG - 2 }
    }
    pub fn visibles(&self, c: Cadre) -> usize {
        ((c.y + c.h - PIED - self.rang(c, 0).y) / RANG).max(1) as usize
    }

    pub fn cible(&self, c: Cadre, x: i32, y: i32) -> Option<Cible> {
        if !c.contient(x, y) { return None; }
        if valider(c).contient(x, y) { return Some(Cible::Valider); }
        if annuler(c).contient(x, y) { return Some(Cible::Annuler); }
        if let Some(i) = (0..if self.applications { 0 } else { LIEUX.len() }).find(|&i| self.boite_lieu(c, i).contient(x, y)) { return Some(Cible::Lieu(i)); }
        if !self.sous.is_empty() && self.tete(c).contient(x, y) { return Some(Cible::Remonter); }
        Some((0..self.visibles(c)).find(|&i| self.rang(c, i).contient(x, y)).map(|i| i + self.defil)
            .filter(|&n| n < self.elements.len()).map_or(Cible::Fond, Cible::Ligne))
    }

    // --- Gestes ------------------------------------------------------------------

    fn entre(&mut self, n: usize) -> Effet {
        self.sous.push(self.elements[n].nom.clone());
        Effet::Lire
    }
    fn remonte(&mut self) -> Effet { if self.sous.pop().is_some() { Effet::Lire } else { Effet::Rien } }
    fn valide(&self) -> Effet { if self.retenu().is_some() { Effet::Valider } else { Effet::Rien } }

    fn choisit(&mut self, n: usize) {
        self.choisi = Some(n);
        if self.enregistre && !self.elements[n].dossier { self.saisie = Saisie::neuve(&self.elements[n].nom); }
    }

    /// `age_ms` : depuis l'apparition. Un clic deja lance ne visait rien d'ici.
    pub fn clic(&mut self, c: Cadre, x: i32, y: i32, age_ms: u64, maintenant: u64) -> Effet {
        let Some(cible) = self.cible(c, x, y) else { return Effet::Rien };
        if age_ms < GARDE_MS { return Effet::Rien; }
        self.touche = true;
        match cible {
            Cible::Annuler => Effet::Annuler,
            Cible::Valider => self.valide(),
            Cible::Remonter => self.remonte(),
            Cible::Lieu(i) => {
                (self.lieu, self.sous) = (i, Vec::new());
                Effet::Lire
            }
            Cible::Ligne(n) if self.elements[n].dossier => self.entre(n),
            Cible::Ligne(n) => {
                let double = self.dernier.is_some_and(|(d, quand)| d == n && maintenant < quand + DOUBLE_MS);
                self.dernier = Some((n, maintenant));
                self.choisit(n);
                if double { self.valide() } else { Effet::Peindre }
            }
            Cible::Fond => Effet::Rien,
        }
    }

    pub fn molette(&mut self, c: Cadre, crans: i32) -> Effet {
        let fin = self.elements.len().saturating_sub(self.visibles(c)) as i32;
        let neuf = (self.defil as i32 - crans * 2).clamp(0, fin) as usize;
        if core::mem::replace(&mut self.defil, neuf) == neuf { Effet::Rien } else { Effet::Peindre }
    }

    /// `mots` : Ctrl est tenu.
    pub fn touche(&mut self, c: Cadre, touche: Touche, mots: bool, age_ms: u64) -> Effet {
        if age_ms < GARDE_MS { return Effet::Rien; }
        // Entree, tapee pour la fenetre d'avant, ne doit ni remplacer un fichier
        // ni envoyer quoi que ce soit.
        let deja = core::mem::replace(&mut self.touche, true);
        if touche == Touche::Entree && !deja && (self.remplacera() || self.applications) { return Effet::Rien; }
        match touche {
            Touche::Echap => Effet::Annuler,
            Touche::Entree => match self.choisi {
                Some(n) if self.elements[n].dossier => self.entre(n),
                _ => self.valide(),
            },
            Touche::Haut | Touche::Bas => {
                let Some(fin) = self.elements.len().checked_sub(1) else { return Effet::Rien };
                let n = match (self.choisi, touche) {
                    (None, _) => 0,
                    (Some(n), Touche::Haut) => n.saturating_sub(1),
                    (Some(n), _) => (n + 1).min(fin),
                };
                self.choisit(n);
                self.defil = self.defil.clamp((n + 1).saturating_sub(self.visibles(c)), n);
                Effet::Peindre
            }
            Touche::Texte(g) if self.enregistre => {
                // Ecrire un nom, c'est quitter la liste.
                self.choisi = None;
                self.saisie.geste(g, mots, NOM_MAX);
                Effet::Peindre
            }
            Touche::Texte(Geste::Retour) => self.remonte(),
            Touche::Texte(Geste::Caractere(l)) => {
                let lettre = |e: &Element| e.nom.to_lowercase().starts_with(&l.to_lowercase().collect::<String>());
                // La suivante, puis on recommence.
                let apres = self.choisi.map_or(0, |n| n + 1);
                let Some(n) = (apres..self.elements.len()).chain(0..apres).find(|&n| lettre(&self.elements[n])) else { return Effet::Rien };
                self.choisit(n);
                self.defil = self.defil.clamp((n + 1).saturating_sub(self.visibles(c)), n);
                Effet::Peindre
            }
            Touche::Texte(_) => Effet::Rien,
        }
    }
}

pub fn taille_lisible(o: u64) -> String {
    match o {
        0..=999 => format!("{o} o"),
        1_000..=999_999 => format!("{} Ko", o / 1_000),
        1_000_000..=999_999_999 => format!("{},{} Mo", o / 1_000_000, o / 100_000 % 10),
        _ => format!("{},{} Go", o / 1_000_000_000, o / 100_000_000 % 10),
    }
}
