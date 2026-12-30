//! bouchaud-agent-core -- la phrase d'un humain devient UNE commande du shell.
//!
//! BOUCHAUD_AGENT_TERMINAL_V1. `no_std` + `alloc`, sans `unsafe`, sans aucune
//! dependance au noyau : le crate suivra le terminal le jour ou celui-ci
//! quittera l'anneau 0.
//!
//! # Ce que l'agent peut faire, et ce qu'il ne peut pas
//!
//! Un petit modele APPRIS (`modele`) choisit une intention du `catalogue`, et
//! `arguments` lit dans la phrase les valeurs qu'elle demande. Le modele
//! n'ecrit jamais de commande : il ne peut proposer qu'une ligne du catalogue.
//! Ce crate n'execute rien. Le terminal execute la ligne par le MEME chemin que
//! si elle avait ete tapee : memes droits, memes refus, aucun privilege ajoute.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod applications;
pub mod arguments;
pub mod commandes;
pub mod diagnostic;
pub mod incident;
pub mod materiel;
pub mod modele;

use alloc::{string::String, vec::Vec};

const CATALOGUE: &str = include_str!("../catalogue.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risque { Lecture, Action, Danger, Info }

#[derive(Clone, Copy, Debug)]
pub struct Intention {
    pub nom: &'static str,
    pub risque: Risque,
    pub commande: &'static str,
    pub dit: &'static str,
}

/// Les intentions, dans l'ordre des classes du modele.
pub fn catalogue() -> impl Iterator<Item = Intention> {
    CATALOGUE.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).filter_map(|l| {
        let mut c = l.splitn(4, '|').map(str::trim);
        Some(Intention {
            nom: c.next()?,
            risque: match c.next()? {
                "lecture" => Risque::Lecture,
                "action" => Risque::Action,
                "danger" => Risque::Danger,
                _ => Risque::Info,
            },
            commande: c.next()?,
            dit: c.next()?,
        })
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposition {
    pub ligne: String,
    pub dit: &'static str,
    pub risque: Risque,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reponse {
    /// La commande comprise.
    Commande(Proposition),
    /// Comprise, mais il manque une valeur : ce que l'agent demande.
    Manque { dit: &'static str, quoi: &'static str },
    /// Plusieurs lectures possibles : a l'humain de choisir.
    Choix(Vec<Proposition>),
    /// Rien a executer, une phrase a afficher.
    Info(&'static str),
    HorsSujet,
}

/// Il faut ce score, et cet ecart avec le second, pour que l'agent decide seul.
const SCORE_SUR: i32 = 3300;
const ECART_SUR: i32 = 700;
/// Ce que coute un mot jamais vu, qui n'est pas une valeur de la commande.
const INCONNU: i32 = 1200;
/// Sous ce score, la phrase ne parle pas de la machine.
const SCORE_MIN: i32 = 2000;

/// Les mots de la phrase que le modele n'a jamais vus et que la commande
/// n'emploie pas : « eteins la LUMIERE du SALON » n'est pas `poweroff`.
fn inconnus(phrase: &str, ligne: &str) -> i32 {
    let ligne = arguments::sans_accent(ligne);
    modele::mots(phrase).iter().filter(|m| m.len() > 1 && !modele::connu(m) && !ligne.contains(m.as_str())).count() as i32
}

pub fn comprend(phrase: &str) -> Reponse {
    let scores = modele::scores(phrase);
    let intentions: Vec<Intention> = catalogue().collect();
    let Some((i, s1)) = scores.first().and_then(|&(k, s)| Some((intentions.get(k)?, s))) else { return Reponse::HorsSujet };
    if i.nom == "hors_sujet" { return Reponse::HorsSujet }
    let s2 = scores.get(1).map_or(i32::MIN, |s| s.1);
    let essai = arguments::remplit(i, phrase);
    let etranges = inconnus(phrase, essai.as_deref().unwrap_or(""));
    let sur = s1 - INCONNU * etranges;
    let modifie = matches!(i.risque, Risque::Action | Risque::Danger);
    if sur < SCORE_MIN || (modifie && etranges > 1) { return Reponse::HorsSujet }
    if sur >= SCORE_SUR && s1.saturating_sub(s2) >= ECART_SUR && !(modifie && etranges > 0) {
        return match essai {
            _ if i.risque == Risque::Info => Reponse::Info(i.dit),
            Ok(ligne) => Reponse::Commande(Proposition { ligne, dit: i.dit, risque: i.risque }),
            Err(quoi) => Reponse::Manque { dit: i.dit, quoi },
        };
    }
    let choix: Vec<Proposition> = scores.iter().take(4)
        .filter(|(_, s)| *s >= s1 - 2 * ECART_SUR)
        .filter_map(|&(k, _)| intentions.get(k))
        .filter(|i| i.risque != Risque::Info)
        // Une question ne se voit pas proposer d'effacer quelque chose.
        .filter(|autre| autre.risque != Risque::Danger || modifie)
        .filter_map(|i| arguments::remplit(i, phrase).ok()
            .map(|ligne| Proposition { ligne, dit: i.dit, risque: i.risque }))
        .take(3).collect();
    // Une seule lecture possible : autant repondre. Ce qui modifie la machine
    // passe de toute facon par la confirmation du terminal.
    if let [p] = choix.as_slice() { return Reponse::Commande(p.clone()) }
    if choix.is_empty() { Reponse::HorsSujet } else { Reponse::Choix(choix) }
}
