// SPDX-License-Identifier: GPL-3.0-only
//! Ce que frame-rust demande a un bureau, repondu par Bouchaud OS.
//! `monitor.rs` est celui de frame-rust, sans changement.

pub mod monitor;
pub use monitor::{MonitorInfo, PixelRect};
use std::path::PathBuf;

#[derive(Debug)]
pub enum DesktopHostError { GnomeExtensionMissing }
impl std::fmt::Display for DesktopHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("sans objet sur Bouchaud OS") }
}
impl std::error::Error for DesktopHostError {}
pub type Result<T> = std::result::Result<T, DesktopHostError>;

/// Un seul ecran, a la taille donnee par le lanceur.
pub fn enumerate_monitors() -> Result<Vec<MonitorInfo>> {
    let n = |nom, sinon| std::env::var(nom).ok().and_then(|v| v.parse().ok()).unwrap_or(sinon);
    let zone = PixelRect::new(0, 0, n("BO_ECRAN_LARGEUR", 1920), n("BO_ECRAN_HAUTEUR", 1080));
    Ok(vec![MonitorInfo { device_name: "Écran".into(), handle: 1, bounds: zone, work_area: zone, dpi_x: 96, dpi_y: 96, is_primary: true }])
}

/// Un evenement nomme entre l'application et le lecteur : un fichier vide.
#[derive(Debug)]
pub struct NamedEvent(PathBuf);

fn place(nom: &str) -> Option<PathBuf> {
    let nom: String = nom.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let dossier = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("evenements");
    std::fs::create_dir_all(&dossier).ok()?;
    (!nom.is_empty()).then(|| dossier.join(nom))
}

impl NamedEvent {
    pub fn create(nom: &str) -> std::io::Result<Self> {
        let p = place(nom).ok_or(std::io::ErrorKind::NotFound)?;
        let _ = std::fs::remove_file(&p);
        Ok(Self(p))
    }
    pub fn is_signaled(&self) -> bool { self.0.exists() }
}
impl Drop for NamedEvent { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

pub fn signal_named_event(nom: &str) { if let Some(p) = place(nom) { let _ = std::fs::write(p, []); } }

/// La pause, lue par le lecteur (`ordre.rs`).
pub fn pause(oui: bool) {
    let Some(p) = std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("pause")) else { return };
    if oui { let _ = std::fs::write(p, []); } else { let _ = std::fs::remove_file(p); }
}

pub fn enable_per_monitor_dpi_awareness() -> bool { true }
pub fn trim_process_working_set() {
    // SAFETY : prototype de la glibc.
    unsafe extern "C" { safe fn malloc_trim(garde: usize) -> i32; }
    let _ = malloc_trim(0);
}
pub fn trim_webview_children_working_sets() {}

/// Bouchaud OS n'a pas de zone de notification : l'application reste en service
/// fenetre fermee et se rouvre par son icone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand { OpenUi, NextWallpaper, NextPlaylist, TogglePause, ToggleMute, Reload, Exit }

#[derive(Debug, Clone, Default)]
pub struct TrayLabels {
    pub open_ui: String, pub pause: String, pub resume: String, pub mute: String, pub unmute: String,
    pub next_wallpaper: String, pub next_playlist: String, pub reload: String, pub exit: String,
}

pub struct SystemTrayIcon;
impl SystemTrayIcon {
    pub fn new_with_ui_and_icon_and_labels(_: &str, _: Option<&[u8]>, _: TrayLabels) -> Result<Self> { Ok(Self) }
    pub fn set_labels(&mut self, _: TrayLabels) {}
    pub fn set_has_playlists(&self, _: bool) {}
    pub fn update_status(&mut self, _: bool, _: bool, _: &str) {}
    pub fn has_host(&self) -> bool { true }
    pub fn poll_commands(&mut self) -> Vec<TrayCommand> { Vec::new() }
}
