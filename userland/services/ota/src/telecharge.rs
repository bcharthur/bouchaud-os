//! `wget ADRESSE` : `bo-ota --telecharge`, en anneau 3 et avec les droits de
//! celui qui demande. Le fichier arrive dans le dossier courant, sous un nom
//! libre : rien n'est jamais ecrase.
use crate::web::{get, Echec};
use std::path::Path;

/// Tout tient en memoire avant d'etre ecrit : un fichier coupe n'existe pas.
const MAX: usize = 256 << 20;

/// Le nom que l'adresse propose, sans rien qui sorte du dossier ou se cache.
fn nom(url: &str) -> String {
    let chemin = url.split(['?', '#']).next().unwrap_or("").splitn(4, '/').nth(3).unwrap_or("");
    let n: String = chemin.rsplit('/').next().unwrap_or("").chars()
        .filter(|c| c.is_alphanumeric() || "._- %+()".contains(*c)).take(120).collect();
    let n = n.trim_start_matches('.').trim();
    if n.is_empty() { "page.html".into() } else { n.into() }
}

fn libre(nom: &str, pris: impl Fn(&str) -> bool) -> String {
    if !pris(nom) { return nom.into(); }
    let (debut, fin) = nom.rsplit_once('.').map_or((nom, String::new()), |(a, b)| (a, format!(".{b}")));
    (2..).map(|i| format!("{debut} ({i}){fin}")).find(|n| !pris(n)).unwrap_or_default()
}

fn taille(n: usize) -> String {
    match n { 0..=1023 => format!("{n} octets"), 1024..=1048575 => format!("{} Kio", n / 1024), _ => format!("{},{} Mio", n >> 20, (n >> 10) % 1024 * 10 / 1024) }
}

pub fn commande(url: &str) -> i32 {
    let url = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
    let r = match get(&url, MAX) {
        Ok(r) if r.statut == 200 => r,
        Ok(r) => { println!("wget : le site repond {} pour cette adresse.", r.statut); return 1; }
        Err(Echec::Confiance(d)) => { println!("wget : le certificat de ce site n'est pas valable, rien n'a ete lu.\n{d}"); return 1; }
        Err(Echec::Transport(d)) => { println!("wget : le site ne repond pas ({d})."); return 1; }
        Err(Echec::Protocole(d)) => { println!("wget : adresse ou reponse refusee ({d})."); return 1; }
    };
    let n = libre(&nom(&url), |n| Path::new(n).symlink_metadata().is_ok());
    if let Err(e) = std::fs::write(&n, &r.corps) { println!("wget : impossible d'ecrire {n} ici ({e})."); return 1; }
    println!("{n} : {} enregistres dans ce dossier.", taille(r.corps.len()));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_nom_sur_et_jamais_pris() {
        for (u, n) in [("https://a.fr/b/c.txt?x=/y", "c.txt"), ("https://a.fr", "page.html"), ("https://a.fr/d/", "page.html"),
            ("https://a.fr/..", "page.html"), ("https://a.fr/.bashrc", "bashrc"), ("https://a.fr/a\\b\u{1b}[2J.txt", "ab2J.txt")] { assert_eq!(nom(u), n, "{u}"); }
        assert_eq!(libre("a.txt", |n| ["a.txt", "a (2).txt"].contains(&n)), "a (3).txt");
        assert_eq!(libre("a", |n| n == "a"), "a (2)");
        assert_eq!((taille(12), taille(2048), taille(3 << 19)), ("12 octets".into(), "2 Kio".into(), "1,5 Mio".into()));
    }
}
