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
pub mod historique;
pub mod pourquoi;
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

/// BOUCHAUD_ASSISTANT_AGIT_V1 : les seules commandes que l'Assistant peut
/// demander. Ni fichier, ni compte, ni reseau : cela se fait dans Commande.
pub const GESTES: &[&str] = &["volume", "apparence", "luminosite", "ouvre", "ferme", "session", "poweroff", "reboot"];
/// Une question, un texte a ecrire ou un refus n'est pas un geste.
const PAS_UN_GESTE: &[&str] = &["comment", "pourquoi", "combien", "quel", "quelle", "quels", "quelles", "quoi", "qui", "quand", "est-ce",
    "ne", "n", "pas", "jamais", "sans", "si", "ecris", "ecrire", "ecrit", "redige", "rediger", "traduis", "traduire", "traduction", "resume",
    "resumer", "corrige", "corriger", "reformule", "imagine", "raconte", "explique", "expliquer", "invente", "mail", "lettre", "poeme",
    "histoire", "how", "why", "what", "write", "translate"];
const MOTS_GESTE: usize = 14;

/// « Tu peux baisser le son » demande de baisser le son.
fn sans_politesse(phrase: &str) -> &str {
    const DEBUTS: &[&str] = &["tu peux ", "peux-tu ", "peux tu ", "tu pourrais ", "pourrais-tu ", "vous pouvez ", "pouvez-vous ",
        "pourriez-vous ", "je veux ", "je voudrais ", "j'aimerais ", "merci de "];
    let p = phrase.trim();
    DEBUTS.iter().find_map(|d| p.get(..d.len()).filter(|t| t.eq_ignore_ascii_case(d)).map(|_| &p[d.len()..])).unwrap_or(p)
}

/// Le modele a appris « baisse le son » : « baisser le son » dit la meme chose.
fn imperatif(phrase: &str) -> String {
    let (verbe, suite) = phrase.split_once(' ').unwrap_or((phrase, ""));
    let v = match arguments::sans_accent(verbe).as_str() {
        "mettre" => "mets", "ouvrir" => "ouvre", "eteindre" => "eteins",
        v if v.len() > 4 && v.ends_with("er") => &verbe[..verbe.len() - 1],
        _ => verbe,
    };
    alloc::format!("{v} {suite}")
}

/// Ce que la personne demande de FAIRE, ou rien : la phrase va alors au modele.
pub fn geste(phrase: &str) -> Option<Proposition> {
    let mots = modele::mots(phrase);
    if mots.len() > MOTS_GESTE || mots.iter().any(|m| PAS_UN_GESTE.contains(&m.as_str())) { return None }
    let essaie = |phrase: &str| match comprend(phrase) {
        Reponse::Commande(p) => {
            let nom = p.ligne.split(' ').next()?;
            (GESTES.contains(&nom) && (p.risque != Risque::Lecture || nom == "ouvre")).then_some(p)
        }
        _ => None,
    };
    essaie(phrase).or_else(|| essaie(&imperatif(sans_politesse(phrase))))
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
