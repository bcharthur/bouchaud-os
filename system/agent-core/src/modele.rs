//! Le modele : un classifieur lineaire appris (regression logistique) sur les
//! mots, les paires de mots et les morceaux de quatre lettres de la phrase.
//! Les morceaux de mots le rendent tolerant aux fautes de frappe.
//!
//! Poids entiers sur un octet : le noyau n'a aucun flottant a manipuler, et une
//! phrase donne toujours la meme reponse. `examples/entraine.rs` fabrique
//! `modele.bin` avec EXACTEMENT ces fonctions-ci.
use alloc::{string::String, vec::Vec};

/// Cases de hachage. Le modele fait `CASES` octets par intention.
pub const CASES: usize = 4096;
/// Une saisie au clavier, pas un document : au-dela, le reste est ignore.
const LETTRES_MAX: usize = 256;

/// Le lexique : un bit par mot vu a l'apprentissage, apres les poids.
pub const LEXIQUE: usize = 4096;

static MODELE: &[u8] = include_bytes!("../modele.bin");

/// Minuscules sans accent ; tout ce qui n'est pas lettre ou chiffre separe.
/// Les valeurs (adresse, fichier, nombre, citation) deviennent un mot unique :
/// « supprime a.txt » et « supprime zz.log » sont la meme question.
pub fn mots(phrase: &str) -> Vec<String> {
    let mut sortie = Vec::new();
    for brut in crate::arguments::jetons(phrase) {
        if let Some(genre) = brut.genre() {
            sortie.push(String::from(genre));
            continue;
        }
        let mut mot = String::new();
        for c in crate::arguments::sans_accent(brut.texte).chars() {
            if c.is_ascii_alphanumeric() { mot.push(c) }
            else if !mot.is_empty() { sortie.push(core::mem::take(&mut mot)) }
        }
        if !mot.is_empty() { sortie.push(mot) }
    }
    sortie
}

fn hache(sel: u8, a: &[u8], b: &[u8]) -> usize {
    let mut h: u32 = 0x811c_9dc5 ^ sel as u32;
    for &o in a.iter().chain(core::iter::once(&0x1f)).chain(b) {
        h = (h ^ o as u32).wrapping_mul(0x0100_0193);
    }
    (h ^ (h >> 15)) as usize
}

fn case(sel: u8, a: &[u8], b: &[u8]) -> u16 { (hache(sel, a, b) % CASES) as u16 }

/// La place d'un mot dans le lexique.
pub fn bit(mot: &str) -> usize { hache(4, mot.as_bytes(), b"") % (LEXIQUE * 8) }

/// Ce mot a-t-il ete vu a l'apprentissage ? Quelques mots inconnus passent pour
/// connus (collisions), jamais l'inverse.
pub fn connu(mot: &str) -> bool {
    let b = bit(mot);
    MODELE.len().checked_sub(LEXIQUE).and_then(|d| MODELE.get(d + b / 8)).is_some_and(|o| o >> (b % 8) & 1 == 1)
}

/// Les cases allumees par la phrase, triees, sans doublon.
pub fn traits(phrase: &str) -> Vec<u16> {
    let court = match phrase.char_indices().nth(LETTRES_MAX) { Some((i, _)) => &phrase[..i], None => phrase };
    let m = mots(court);
    let mut t = Vec::new();
    for (i, mot) in m.iter().enumerate() {
        t.push(case(1, mot.as_bytes(), b""));
        if let Some(suivant) = m.get(i + 1) { t.push(case(2, mot.as_bytes(), suivant.as_bytes())) }
        let mut borne = String::from("^");
        borne.push_str(mot);
        borne.push('$');
        for g in borne.as_bytes().windows(4) { t.push(case(3, g, b"")) }
    }
    t.sort_unstable();
    t.dedup();
    t
}

/// Racine carree entiere, pour ramener les phrases longues et courtes a la
/// meme echelle.
fn racine(n: u32) -> i32 {
    let mut r = 0u32;
    while (r + 1) * (r + 1) <= n { r += 1 }
    r.max(1) as i32
}

/// Les intentions par score decroissant. Vide si la phrase n'a aucun mot.
pub fn scores(phrase: &str) -> Vec<(usize, i32)> {
    let t = traits(phrase);
    if t.is_empty() { return Vec::new() }
    let norme = racine(t.len() as u32 * 256);
    let mut s: Vec<(usize, i32)> = MODELE[..MODELE.len().saturating_sub(LEXIQUE)].chunks_exact(CASES).enumerate()
        .map(|(k, poids)| {
            let somme: i32 = t.iter().map(|&c| poids[c as usize] as i8 as i32).sum();
            (k, somme * 1024 / norme)
        })
        .collect();
    s.sort_by(|a, b| b.1.cmp(&a.1));
    s
}
