//! La charge d'un paquet : une suite d'entrees, lue STRICTEMENT.
//!
//! Ce n'est pas un tar : pas de liens, pas de peripheriques, pas de droits ni
//! de proprietaires venus de l'editeur -- seulement des fichiers, executables
//! ou non. Moins un format sait dire, moins un paquet hostile peut lui faire
//! faire.
//!
//!   entree = 'F' | 'X'   (fichier | fichier executable)
//!            <longueur du chemin : 1 octet, 1..=96>  <chemin>
//!            <longueur du contenu : u32 LE>          <contenu>
//!
//! Refus : chemin non relatif ou contenant `.` / `..` / segment vide, doublon,
//! chemin reserve (`.manifeste`, `.signature`, `.icone`), plus de 512 entrees, contenu
//! total au-dela de ce que le manifeste annonce (`taille`), octets en trop.
use crate::manifeste::chemin_valide;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const ENTREES_MAX: usize = 512;

#[derive(Debug, PartialEq, Eq)]
pub struct Entree<'a> {
    pub chemin: String,
    pub executable: bool,
    pub contenu: &'a [u8],
}

pub fn analyse<'a>(octets: &'a [u8], taille_max: u64) -> Result<Vec<Entree<'a>>, &'static str> {
    let mut v: Vec<Entree<'a>> = Vec::new();
    let mut i = 0usize;
    let mut total = 0u64;
    while i < octets.len() {
        let executable = match octets[i] { b'F' => false, b'X' => true, _ => return Err("genre d'entree inconnu") };
        let n = *octets.get(i + 1).ok_or("entree tronquee")? as usize;
        let chemin = octets.get(i + 2..i + 2 + n).ok_or("entree tronquee")?;
        let chemin = core::str::from_utf8(chemin).map_err(|_| "chemin non ASCII")?;
        if !chemin_valide(chemin) { return Err("chemin refuse"); }
        if matches!(chemin, ".manifeste" | ".signature" | ".icone") { return Err("chemin reserve"); }
        let d = i + 2 + n;
        let l = octets.get(d..d + 4).ok_or("entree tronquee")?;
        let l = u32::from_le_bytes([l[0], l[1], l[2], l[3]]) as usize;
        let contenu = octets.get(d + 4..d + 4 + l).ok_or("entree tronquee")?;
        total += l as u64;
        if total > taille_max { return Err("charge plus grosse que la taille annoncee"); }
        if v.len() >= ENTREES_MAX { return Err("trop d'entrees"); }
        if v.iter().any(|e| e.chemin == chemin) { return Err("entree en double"); }
        // Un fichier ne peut pas etre aussi le dossier d'un autre.
        if v.iter().any(|e| e.chemin.starts_with(&alloc::format!("{chemin}/")) || chemin.starts_with(&alloc::format!("{}/", e.chemin))) {
            return Err("fichier et dossier de meme nom");
        }
        v.push(Entree { chemin: chemin.to_string(), executable, contenu });
        i = d + 4 + l;
    }
    if v.is_empty() { return Err("charge vide"); }
    Ok(v)
}

/// Encode une charge (outils et tests ; le noyau ne fabrique rien).
pub fn encode(entrees: &[(&str, bool, &[u8])]) -> Vec<u8> {
    let mut o = Vec::new();
    for (c, x, d) in entrees {
        o.push(if *x { b'X' } else { b'F' });
        o.push(c.len() as u8);
        o.extend_from_slice(c.as_bytes());
        o.extend_from_slice(&(d.len() as u32).to_le_bytes());
        o.extend_from_slice(d);
    }
    o
}
