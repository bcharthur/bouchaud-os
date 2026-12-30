//! Les commandes qui parlent au bureau : ouvrir une application, lire les
//! fenetres, regler l'apparence. Elles passent par les memes portes que le
//! lanceur et les Reglages ; aucune n'a de droit a elle.
use crate::gui::atelier::{reglages, theme::Apparence};
use crate::gui::reglage_demande::{demande_reglage, Reglage};
use crate::{print, println};
use bouchaud_agent_core::applications;

use crate::gui::bibliotheque;

enum Trouvee { Integree(&'static str), Native(alloc::string::String) }

/// Ce que la personne designe. Une application installee ne prend jamais le nom
/// d'une application integree, mais passe avant un mot perdu dans une phrase.
fn application(nom: &str) -> Option<Trouvee> {
    let nom = nom.trim();
    let integree = |mot: &str| applications::application(mot).map(|(_, titre)| Trouvee::Integree(titre));
    integree(nom).or_else(|| bibliotheque::native(nom).map(Trouvee::Native))
        .or_else(|| nom.split_whitespace().find_map(integree))
}

/// La fenetre se ferme comme par son bouton rouge.
pub fn ferme(nom: &str) -> i32 {
    let (quoi, titre) = match &application(nom) {
        Some(Trouvee::Integree(t)) => (alloc::string::String::from(*t), alloc::string::String::from(*t)),
        Some(Trouvee::Native(c)) => (c.clone(), bibliotheque::nom_natif(c).into()),
        None => { println!("ferme : application inconnue"); return 1 }
    };
    crate::gui::recherche::demande_fermeture(&quoi);
    println!("{} se ferme, si elle est ouverte.", titre);
    0
}

pub fn ouvre(nom: &str) -> i32 {
    match application(nom) {
        Some(Trouvee::Integree(titre)) if crate::gui::recherche::demande_application(titre) => { println!("{} s'ouvre.", titre); 0 }
        Some(Trouvee::Native(chemin)) => {
            println!("{} s'ouvre.", bibliotheque::nom_natif(&chemin));
            crate::gui::apps::demande_native(chemin);
            crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
            0
        }
        _ => {
            println!("ouvre : application inconnue. Je connais :");
            for a in applications::toutes() { print!("{}  ", a) }
            for a in bibliotheque::noms_natifs() { print!("{}  ", a) }
            println!("");
            1
        }
    }
}

pub fn fenetres() -> i32 {
    let octets = crate::gui::fenetres_publiees::instantane();
    let texte = alloc::string::String::from_utf8_lossy(&octets);
    let mut n = 0;
    for l in texte.lines() {
        let Some((avant, titre)) = l.split_once(" titre=") else { continue };
        println!("{}{}", titre, if avant.ends_with("etat=ouverte") { "" } else { "  (réduite)" });
        n += 1;
    }
    if n == 0 { println!("Aucune fenêtre ouverte.") }
    0
}

pub fn apparence(voulue: &str) -> i32 {
    let a = match voulue {
        "sombre" => Apparence::Sombre,
        "claire" => Apparence::Claire,
        "" => {
            println!("Apparence {}.", if reglages::apparence() == Apparence::Sombre { "sombre" } else { "claire" });
            return 0;
        }
        _ => { println!("usage: apparence [claire|sombre]"); return 1 }
    };
    let change = reglages::apparence() != a;
    demande_reglage(Reglage::Sombre(a == Apparence::Sombre));
    println!("Apparence {}{}.", voulue, if change { "" } else { " : c'était déjà le cas" });
    0
}

pub fn luminosite(voulue: &str) -> i32 {
    if !voulue.is_empty() {
        let Some(v) = voulue.trim_end_matches('%').parse::<u8>().ok().filter(|v| *v <= 100) else {
            println!("usage: luminosite [0-100]");
            return 1;
        };
        // Vingt pour cent au moins : un ecran noir ne se rattrape pas a l'oeil.
        let v = v.max(20);
        demande_reglage(Reglage::Luminosite(v));
        println!("Luminosité : {} %", v);
        return 0;
    }
    println!("Luminosité : {} %", reglages::luminosite());
    0
}

pub fn paquets() -> i32 {
    let mut noms = crate::gui::bibliotheque::installees();
    // Les logiciels Linux de l'application Logiciels (`bopkg`).
    let fs = crate::fs::ramfs::fs();
    if let Some(d) = fs.resolve("/var/lib/bopkg", 0) {
        if let Ok(v) = fs.enfants_lisibles(d) {
            noms.extend(v.into_iter().filter_map(|i| fs.nodes[i].name_str().strip_suffix(".files").map(alloc::string::String::from)));
        }
    }
    drop(fs);
    noms.sort();
    if noms.is_empty() { println!("Aucun logiciel installé depuis la bibliothèque. Pour en ajouter : ouvre logiciels") }
    for n in noms { println!("{}", n) }
    0
}
