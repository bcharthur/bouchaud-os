//! Ce qu'un nom de fichier dit de son contenu. PUR : le bureau et l'application
//! Fichiers incluent ce fichier, et montrent donc la meme icone.

use alloc::string::String;

/// Le genre d'un element, pour son icone et sa colonne « Type ».
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre {
    Dossier,
    Fichier,
    Texte,
    Image,
    Code,
    Archive,
    Executable,
    Corbeille,
}

/// Le genre d'apres le nom (extension) ; un dossier est un dossier.
pub fn genre(nom: &str, dossier: bool) -> Genre {
    if dossier {
        return if nom == ".corbeille" { Genre::Corbeille } else { Genre::Dossier };
    }
    let ext = match nom.rfind('.') {
        Some(p) if p > 0 && p + 1 < nom.len() => &nom[p + 1..],
        _ => return Genre::Fichier,
    };
    let e: String = ext.chars().map(|c| c.to_ascii_lowercase()).collect();
    match e.as_str() {
        "txt" | "md" | "log" | "conf" | "cfg" | "ini" | "csv" => Genre::Texte,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "ppm" | "svg" | "webp" => Genre::Image,
        "rs" | "c" | "h" | "cpp" | "py" | "sh" | "js" | "ts" | "html" | "css" | "json"
        | "toml" | "yaml" | "yml" => Genre::Code,
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" => Genre::Archive,
        "elf" | "bin" | "exe" | "so" | "appimage" | "run" | "apk" | "bo" => Genre::Executable,
        _ => Genre::Fichier,
    }
}
