//! Liens symboliques : la resolution, pure et testee sur l'hote
//! (`tools/fs/test_liens.rs`).
//!
//! Un seul endroit suit les liens : ici, une fois, AVANT tout controle. Le
//! chemin rendu n'en traverse plus aucun ; c'est lui que la politique de
//! securite juge et que l'appel systeme emploie. `FileSystem::resolve`, lui,
//! n'en suit jamais : un dossier remplace par un lien apres le controle fait
//! echouer l'appel au lieu de le detourner.

use alloc::string::String;
use alloc::vec::Vec;

/// Comme Linux : au-dela, le chemin tourne en rond (`ELOOP`).
pub const SUIVIS_MAX: usize = 40;
/// Longueur d'une cible.
pub const CIBLE_MAX: usize = 4095;
/// Marque d'un lien dans le mode ecrit sur disque (`S_IFLNK`). Un noyau plus
/// ancien l'ignore : il voit un fichier ordinaire qui contient la cible.
pub const MODE_LIEN: u16 = 0o120000;

/// Un mode lu du disque est-il celui d'un lien ?
pub const fn est_lien(mode: u16) -> bool {
    mode & 0o170000 == MODE_LIEN
}

/// Une arborescence dont la racine est le noeud 0.
pub trait Vue {
    fn enfant(&self, parent: usize, nom: &str) -> Option<usize>;
    /// La cible du noeud, si c'est un lien.
    fn cible(&self, noeud: usize) -> Option<&str>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boucle;

/// Suit les liens du chemin absolu `chemin` ; le dernier composant n'est suivi
/// que si `fin` (ou si le chemin finit par `/`). Rend un chemin canonique, ou
/// `None` si aucun lien n'est traverse : `chemin` vaut alors tel quel.
pub fn suit(vue: &impl Vue, chemin: &str, fin: bool) -> Result<Option<String>, Boucle> {
    let fin = fin || chemin.ends_with('/');
    if !traverse_un_lien(vue, chemin, fin) {
        return Ok(None);
    }
    // Composants restants, le prochain en dernier ; dossiers deja resolus.
    let mut reste: Vec<String> = Vec::new();
    let empile = |reste: &mut Vec<String>, c: &str| {
        reste.extend(c.split('/').rev().filter(|m| !matches!(*m, "" | ".")).map(String::from));
    };
    empile(&mut reste, chemin);
    let mut faits: Vec<(String, Option<usize>)> = Vec::new();
    let mut suivis = 0;
    while let Some(nom) = reste.pop() {
        if nom == ".." {
            faits.pop();
            continue;
        }
        let parent = faits.last().map_or(Some(0), |f| f.1);
        let noeud = parent.and_then(|p| vue.enfant(p, &nom));
        match noeud.and_then(|n| vue.cible(n)) {
            Some(cible) if fin || !reste.is_empty() => {
                suivis += 1;
                if suivis > SUIVIS_MAX {
                    return Err(Boucle);
                }
                if cible.starts_with('/') {
                    faits.clear();
                }
                empile(&mut reste, cible);
            }
            // Absent de cette arborescence (`/proc`, `/dev`) : garde tel quel.
            _ => faits.push((nom, noeud)),
        }
    }
    let mut sortie = String::new();
    for (nom, _) in &faits {
        sortie.push('/');
        sortie.push_str(nom);
    }
    if sortie.is_empty() {
        sortie.push('/');
    }
    Ok(Some(sortie))
}

/// Cas courant, sans allocation. Un `..` demande le parcours complet.
fn traverse_un_lien(vue: &impl Vue, chemin: &str, fin: bool) -> bool {
    let mut courant = 0;
    let mut morceaux = chemin.split('/').filter(|m| !matches!(*m, "" | ".")).peekable();
    let mut absent = false;
    while let Some(nom) = morceaux.next() {
        if nom == ".." {
            return true;
        }
        if absent {
            continue;
        }
        match vue.enfant(courant, nom) {
            Some(n) if vue.cible(n).is_some() && (fin || morceaux.peek().is_some()) => return true,
            Some(n) => courant = n,
            None => absent = true,
        }
    }
    false
}
