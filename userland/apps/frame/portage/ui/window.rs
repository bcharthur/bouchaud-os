// SPDX-License-Identifier: GPL-3.0-only
//! La fenetre de frame-rust sur Bouchaud OS : une page dans Nautile.

use crate::instance::ActivateEvent;
use crate::protocol::{PreviewRegistry, serve_ui_request};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use wry::http::Request;
use wry::{RequestAsyncResponder, Theme, WebView, WebViewBuilder};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsAccentPalette { pub base: String, pub hover: String, pub subtle: String, pub text_on_accent: String }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSyncEvent { Minimized, VisibleSized(u32, u32) }

pub struct ComApartmentGuard;
impl ComApartmentGuard { pub fn init_sta() -> Self { Self } }

pub(crate) fn wake_main_loop() { wry::reveille(); }

pub struct UiWindow;

impl UiWindow {
    pub fn new(_titre: &str, _l: i32, _h: i32) -> Result<Self, String> { Ok(Self) }
    pub fn build_webview(&self, b: WebViewBuilder<'_>) -> wry::Result<WebView> { b.build() }
    pub fn set_live_resize_handler(&self, _: Box<dyn Fn(u32, u32)>) {}
    pub fn clear_live_resize_handler(&self) {}
    pub fn raw_hwnd(&self) {}
    pub fn client_size(&self) -> (u32, u32) { (1360, 860) }
    pub fn is_minimized(&self) -> bool { false }
    /// Le lanceur ouvre ou remonte la fenetre de Nautile lui-meme.
    pub fn focus(&self) {}
    pub fn pump_messages(&self) { pump_thread_messages(); }
    pub fn take_close_requested(&self) -> bool { wry::fermee() }
    pub fn current_sync_state(&self) -> WindowSyncEvent { WindowSyncEvent::VisibleSized(1360, 860) }
}

pub fn pump_thread_messages() { wry::pompe(); }
pub fn wait_for_ui_messages(ms: u32) { wry::attends(ms); }
pub fn wait_for_ui_messages_or_event(ms: u32, evenement: Option<ActivateEvent>) -> bool {
    let signale = || evenement.as_ref().is_some_and(|e| e.swap(false, Ordering::AcqRel));
    signale() || { wry::attends(ms); signale() }
}

/// Une miniature absente du cache prend des secondes : jamais sur le fil principal.
pub fn serve_ui_request_async(apercus: PreviewRegistry, langue: String, r: Request<Vec<u8>>, reponse: RequestAsyncResponder) {
    std::thread::spawn(move || reponse.respond(serve_ui_request(&apercus, &langue, &r)));
}

const FONDS: &[&str] = &[".mp4", ".mkv", ".webm", ".mov", ".avi", ".m4v", ".wmv", ".gif", ".png", ".jpg", ".jpeg",
    ".webp", ".bmp", ".pkg", "project.json", "scene.json", ".model3.json", ".zip", ".7z"];

pub fn pick_wallpaper_file_dialog(_: Option<()>, langue: &str) -> Option<PathBuf> {
    wry::choisis(crate::i18n::tr_or(langue, "dialog.importFileTitle", "Import Wallpaper File"), false, FONDS)
}
pub fn pick_music_file_dialog(_: Option<()>, langue: &str) -> Option<PathBuf> {
    wry::choisis(crate::i18n::tr_or(langue, "dialog.musicTitle", "Choose Music"), false, &[".mp3", ".ogg", ".wav", ".flac"])
}
pub fn pick_folder_dialog(_: Option<()>, titre: &str) -> Option<PathBuf> { wry::choisis(titre, true, &[]) }

/// L'accent de Bouchaud OS.
pub fn read_windows_accent_palette() -> WindowsAccentPalette {
    WindowsAccentPalette { base: "#0a84ff".into(), hover: "#409cff".into(), subtle: "rgba(10, 132, 255, 0.15)".into(), text_on_accent: "#ffffff".into() }
}
pub(crate) fn take_accent_update() -> bool { false }

pub trait WebViewBuilderCompat: Sized {
    fn with_theme(self, _: Theme) -> Self { self }
    fn with_https_scheme(self, _: bool) -> Self { self }
    fn with_additional_browser_args<S: Into<String>>(self, _: S) -> Self { self }
    fn with_browser_accelerator_keys(self, _: bool) -> Self { self }
    fn with_default_context_menus(self, _: bool) -> Self { self }
}
impl WebViewBuilderCompat for WebViewBuilder<'_> {}

#[derive(Debug, Clone, Copy)]
pub enum MemoryUsageLevel { Normal, Low }
pub trait WebViewCompat { fn set_memory_usage_level(&self, _: MemoryUsageLevel) -> wry::Result<()> { Ok(()) } }
impl WebViewCompat for WebView {}
