// SPDX-License-Identifier: GPL-3.0-only
//! Le lecteur de fonds de Bouchaud OS, autour du code de frame-rust.
pub mod bureau;
pub mod film;
pub mod ordre;
pub mod sortie;
pub mod vivant;
pub mod voit;

use frame_scene::{VIDEO_EXTENSIONS, WallpaperProject, WallpaperType};
use std::path::{Path, PathBuf};

pub enum Fond { Scene(PathBuf), Film(PathBuf), Live2d(PathBuf) }

/// Ce qu'est ce fond, et le fichier a jouer.
pub fn reconnait(chemin: &Path) -> Result<Fond, String> {
    let finit = |p: &Path, s: &str| p.to_string_lossy().to_lowercase().ends_with(s);
    if !chemin.is_dir() {
        if !chemin.is_file() { return Err(format!("fond introuvable : {}", chemin.display())); }
        let ext = chemin.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        return match ext.as_str() {
            _ if finit(chemin, ".model3.json") => Ok(Fond::Live2d(chemin.into())),
            "pkg" | "json" => Ok(Fond::Scene(chemin.into())),
            "gif" | "png" | "jpg" | "jpeg" | "webp" | "bmp" => Ok(Fond::Film(chemin.into())),
            e if VIDEO_EXTENSIONS.contains(&e) => Ok(Fond::Film(chemin.into())),
            "html" | "htm" => Err(PAGE.into()),
            e => Err(format!("genre de fond inconnu : .{e}")),
        };
    }
    if frame_scene::is_music_wallpaper_dir(chemin) { return Err("Le fond « Musique » n'est pas encore jou\u{e9} par Bouchaud OS".into()); }
    if frame_scene::is_stream_wallpaper_dir(chemin) { return Err("Les fonds YouTube ne sont pas encore jou\u{e9}s par Bouchaud OS".into()); }
    let projet = WallpaperProject::load_or_infer_from_dir(chemin).ok_or("dossier sans fond")?;
    let fichier = projet.resolve_entry_path(chemin).ok().filter(|p| p.is_file());
    match projet.wallpaper_type() {
        WallpaperType::Scene => Ok(Fond::Scene(chemin.into())),
        WallpaperType::Video => fichier.map(Fond::Film).ok_or_else(|| "vid\u{e9}o absente du dossier".into()),
        WallpaperType::Live2D => fichier.map(Fond::Live2d).ok_or_else(|| "mod\u{e8}le absent du dossier".into()),
        WallpaperType::Web => Err(PAGE.into()),
        WallpaperType::Application => Err("Les fonds .exe ne sont pas jou\u{e9}s".into()),
        t => Err(format!("genre de fond non jou\u{e9} : {t:?}")),
    }
}

const PAGE: &str = "Les fonds en page web ne sont pas encore jou\u{e9}s par Bouchaud OS";
