//! Les images que les vues demandent par une clé : une application, un fichier, ou l'un de ces préfixes.
use smooth_platform::image::{self, Pixels};

pub const FACE: &str = "face:";
pub const BIG: &str = "big:";

/// Les icônes d'applications : `<dossier>/<id>.png`.
const DOSSIERS: [&str; 2] = ["/usr/share/smooth/icones", "/usr/share/icons"];

pub fn load(key: &str, _window: Option<isize>) -> Option<Pixels> {
    if key.is_empty() || key.starts_with("tray:") {
        return None;
    }
    // `nom#fenetre` : deux fenetres de la même application ont la même image.
    let key = key.split('#').next()?;
    let chemin = key.strip_prefix(FACE).or(key.strip_prefix(BIG)).unwrap_or(key);
    if chemin.is_empty() {
        return None;
    }
    if chemin.starts_with('/') {
        return image::load(chemin, 720).ok();
    }
    if chemin.contains(['/', '\\']) {
        return None;
    }
    let autre = std::env::var("SMOOTH_ICONES").unwrap_or_default();
    let ouvre = |d: &str| image::load(&format!("{d}/{chemin}.png"), 256).ok();
    ouvre(&autre).or_else(|| DOSSIERS.into_iter().find_map(ouvre))
}
