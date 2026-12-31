//! Les choix de Personnalisation, dans l'espace durable de la personne.

use alloc::string::String;

const FICHIER: &str = "personnalisation";

pub fn lus() -> Option<String> {
    let noeud = {
        let fs = crate::fs::ramfs::fs();
        let racine = fs.resolve(crate::fs::atelier::RACINE, 0)?;
        fs.resolve(FICHIER, fs.resolve(".config", racine)?)?
    };
    Some(String::from_utf8_lossy(&crate::fs::backing::contenu(noeud)?).into_owned())
}

pub fn ecrits(texte: &str) -> bool {
    let mut fs = crate::fs::ramfs::fs();
    let Some(racine) = fs.resolve(crate::fs::atelier::RACINE, 0) else { return false };
    let dossier = match fs.resolve(".config", racine) { Some(d) => Ok(d), None => fs.mkdir_at(racine, ".config") };
    let noeud = dossier.and_then(|d| fs.touch_at(d, FICHIER));
    drop(fs);
    noeud.is_ok_and(|n| crate::fs::atelier::rend_modifiable(n) && crate::fs::ramfs::fs().write_node_bytes(n, texte.as_bytes()))
}
