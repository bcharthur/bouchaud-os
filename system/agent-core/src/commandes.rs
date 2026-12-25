//! Le registre des commandes : la palette « / », `help` et l'agent lisent la
//! meme liste. `tools/verifie-commandes-internes.py` refuse qu'une commande du
//! shell y manque.
use crate::arguments::sans_accent;
use alloc::{format, string::String, vec::Vec};

const REGISTRE: &str = include_str!("../commandes.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Niveau { Lecture, Action, Danger, Banc }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fiche {
    pub nom: &'static str,
    pub famille: &'static str,
    pub niveau: Niveau,
    pub arguments: &'static str,
    pub dit: &'static str,
}

impl Fiche {
    /// La lancer sans rien ajouter n'a pas de sens : il faut un argument.
    pub fn exige(&self) -> bool { self.arguments.contains('<') }
    /// Choisie d'une fleche dans une liste, elle demande un accord.
    pub fn accord(&self) -> bool { matches!(self.niveau, Niveau::Danger | Niveau::Banc) }
}

pub fn registre() -> impl Iterator<Item = Fiche> {
    REGISTRE.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).filter_map(|l| {
        let mut c = l.splitn(5, '|').map(str::trim);
        Some(Fiche {
            nom: c.next()?,
            famille: c.next()?,
            niveau: match c.next()? {
                "lecture" => Niveau::Lecture,
                "action" => Niveau::Action,
                "danger" => Niveau::Danger,
                _ => Niveau::Banc,
            },
            arguments: c.next()?,
            dit: c.next()?,
        })
    })
}

pub fn fiche(nom: &str) -> Option<Fiche> { registre().find(|f| f.nom == nom) }

/// Les commandes pour ce debut de mot : le nom d'abord, puis les mots de la
/// description. Les essais du noyau viennent toujours en dernier.
pub fn cherche(debut: &str) -> Vec<Fiche> {
    let d = sans_accent(debut);
    let mut v: Vec<(u8, Fiche)> = registre().filter_map(|f| {
        let rang = if f.nom == d { 0 } else if f.nom.starts_with(d.as_str()) { 1 }
            else if d.len() >= 3 && f.nom.contains(d.as_str()) { 2 }
            else if d.len() >= 3 && sans_accent(f.dit).split(|c: char| !c.is_alphanumeric()).any(|m| m.starts_with(d.as_str())) { 3 }
            else { return None };
        Some((rang + if f.niveau == Niveau::Banc && rang > 0 { 4 } else { 0 }, f))
    }).collect();
    v.sort_by_key(|(r, _)| *r);
    v.into_iter().map(|(_, f)| f).collect()
}

/// Le texte de `help` : tout par famille, une commande, ou une recherche.
pub fn aide(mot: &str) -> String {
    let mut t = String::new();
    if mot.is_empty() {
        let mut familles: Vec<&str> = Vec::new();
        for f in registre() { if !familles.contains(&f.famille) && f.famille != "essais" && f.famille != "fenetre" { familles.push(f.famille) } }
        for famille in familles {
            t.push_str(&format!("{famille}\n"));
            for f in registre().filter(|f| f.famille == famille && f.niveau != Niveau::Banc) {
                t.push_str(&format!("  {:<18}{}\n", f.nom, f.dit));
            }
        }
        let essais = registre().filter(|f| f.niveau == Niveau::Banc).count();
        t.push_str(&format!("essais\n  {essais} essais du noyau, à ne pas lancer par curiosité : help essais\n"));
        t.push_str("help <commande> pour une seule ; cmd1 ; cmd2, &&, ||, |, > et >> fonctionnent\n");
        return t;
    }
    if let Some(f) = fiche(mot) {
        t.push_str(&format!("{} {}\n  {}.\n", f.nom, f.arguments, f.dit));
        match f.niveau {
            Niveau::Lecture => {}
            Niveau::Action => t.push_str("  Peut modifier quelque chose selon ses arguments.\n"),
            Niveau::Danger => t.push_str("  Attention : effet immédiat, sans retour en arrière automatique.\n"),
            Niveau::Banc => t.push_str("  Essai du noyau : peut figer ou arrêter la machine.\n"),
        }
        return t;
    }
    let famille = sans_accent(mot);
    let mut v: Vec<Fiche> = registre().filter(|f| sans_accent(f.famille) == famille).collect();
    if v.is_empty() { v = cherche(mot) }
    if v.is_empty() { return format!("Aucune commande pour « {mot} ». Toutes les commandes : help\n") }
    for f in v { t.push_str(&format!("{:<20}{}\n", f.nom, f.dit)) }
    t
}
