//! Une ligne de texte qu'on edite, pour les applications du noyau : Terminal,
//! recherche du bureau, renommage dans Fichiers.
//!
//! Chacune ajoutait a la fin et retirait a la fin : les fleches, Debut, Fin et
//! Suppr n'y faisaient rien. Une seule table de touches les sert toutes.
//!
//! Pur : `tools/gui/test_atelier.rs` l'exerce sur l'hote.

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

/// La touche, debarrassee de ce que le pilote y met d'autre.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Geste {
    Caractere(char),
    Retour,
    Supprimer,
    Gauche,
    Droite,
    Debut,
    Fin,
}

#[derive(Clone, Default)]
pub struct Saisie {
    texte: String,
    /// En octets, toujours sur un debut de caractere.
    curseur: usize,
}

impl Saisie {
    pub fn neuve(texte: &str) -> Self {
        Self { texte: String::from(texte), curseur: texte.len() }
    }
    pub fn texte(&self) -> &str { &self.texte }
    pub fn est_vide(&self) -> bool { self.texte.is_empty() }
    pub fn avant(&self) -> &str { &self.texte[..self.curseur] }
    pub fn prend(&mut self) -> String {
        self.curseur = 0;
        core::mem::take(&mut self.texte)
    }

    fn precedent(&self) -> usize {
        self.avant().char_indices().next_back().map_or(0, |(i, _)| i)
    }
    fn suivant(&self) -> usize {
        self.texte[self.curseur..].chars().next().map_or(self.curseur, |c| self.curseur + c.len_utf8())
    }
    fn mot_precedent(&self) -> usize {
        let sans_blanc = self.avant().trim_end();
        sans_blanc.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8())
    }
    fn mot_suivant(&self) -> usize {
        let reste = &self.texte[self.curseur..];
        let mot = reste.find(char::is_whitespace).unwrap_or(reste.len());
        self.curseur + mot + (reste[mot..].len() - reste[mot..].trim_start().len())
    }

    /// Insere au curseur, sans depasser `max` octets. Un collage de plusieurs
    /// lignes devient une seule ligne : rien ne s'execute tout seul.
    pub fn insere(&mut self, texte: &str, max: usize) {
        for c in texte.chars() {
            let c = if c == '\n' || c == '\t' { ' ' } else { c };
            if !c.is_control() && self.texte.len() + c.len_utf8() <= max {
                self.texte.insert(self.curseur, c);
                self.curseur += c.len_utf8();
            }
        }
    }

    /// `mots` : Ctrl est tenu. Rend vrai si le texte a change.
    pub fn geste(&mut self, geste: Geste, mots: bool, max: usize) -> bool {
        let taille = self.texte.len();
        match geste {
            Geste::Caractere(_) if mots => {}
            Geste::Caractere(c) => {
                let mut b = [0u8; 4];
                self.insere(c.encode_utf8(&mut b), max);
            }
            Geste::Retour => {
                let de = if mots { self.mot_precedent() } else { self.precedent() };
                self.texte.replace_range(de..self.curseur, "");
                self.curseur = de;
            }
            Geste::Supprimer => {
                let a = if mots { self.mot_suivant() } else { self.suivant() };
                self.texte.replace_range(self.curseur..a, "");
            }
            Geste::Gauche => self.curseur = if mots { self.mot_precedent() } else { self.precedent() },
            Geste::Droite => self.curseur = if mots { self.mot_suivant() } else { self.suivant() },
            Geste::Debut => self.curseur = 0,
            Geste::Fin => self.curseur = taille,
        }
        taille != self.texte.len()
    }
}

/// La ligne de commande du Terminal : une saisie, les commandes d'avant, et le
/// defilement de l'affichage.
#[derive(Clone, Default)]
pub struct LigneCommande {
    pub saisie: Saisie,
    passees: Vec<String>,
    /// Rang remonte dans `passees`, compte depuis la fin ; 0 : la ligne neuve.
    rang: usize,
    /// La ligne commencee, rendue quand on redescend.
    brouillon: String,
    /// Rangs remontes dans l'affichage (Page haut, molette).
    pub defil: usize,
}

impl LigneCommande {
    pub fn valide(&mut self) -> String {
        let ligne = self.saisie.prend();
        if !ligne.trim().is_empty() && self.passees.last() != Some(&ligne) {
            self.passees.push(ligne.clone());
            if self.passees.len() > 100 {
                self.passees.remove(0);
            }
        }
        self.rang = 0;
        self.defil = 0;
        ligne
    }

    /// Fleche haut (`true`) ou bas.
    pub fn remonte(&mut self, haut: bool) {
        let rang = if haut { (self.rang + 1).min(self.passees.len()) } else { self.rang.saturating_sub(1) };
        if rang == self.rang {
            return;
        }
        if self.rang == 0 {
            self.brouillon = String::from(self.saisie.texte());
        }
        self.rang = rang;
        self.saisie = Saisie::neuve(if rang == 0 { &self.brouillon } else { &self.passees[self.passees.len() - rang] });
    }
}
