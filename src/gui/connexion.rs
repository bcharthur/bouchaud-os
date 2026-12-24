//! Demandes d'ouverture locales de l'atelier. Ne jamais journaliser l'URL OAuth.
//!
//! Deux programmes seulement en font : `xdg-open`, vers les pages de connexion
//! connues, et le lanceur des fonds d'ecran, vers la page que son application
//! sert a cette machine (`userland/apps/frame`).
use alloc::collections::VecDeque;
use alloc::string::String;
use crate::kernel::abi::errno;
use crate::kernel::sync::SpinLock;

static FILE: SpinLock<VecDeque<(&'static str, String)>> = SpinLock::new(VecDeque::new());

fn fournisseur(url: &str) -> Option<&'static str> {
    if !url.bytes().all(|c| c.is_ascii_graphic() && c != b'\\') {
        return None;
    }
    let (hote, _) = url.strip_prefix("https://")?.split_once('/')?;
    match hote {
        "auth.openai.com" | "chatgpt.com" => Some("Codex"),
        "claude.com" | "claude.ai" | "console.anthropic.com" | "platform.claude.com" => Some("Claude"),
        "github.com" | "account.jetbrains.com" | "oauth.jetbrains.com" |
        "plugins.jetbrains.com" => Some("GitHub"),
        _ => None,
    }
}

/// Le nom sous lequel `prend` rend la page des fonds d'ecran.
pub const FONDS: &str = "Fonds d'écran";

/// `http://127.0.0.1:PORT/?cle=HEXA`, et rien d'autre.
fn page_des_fonds(url: &str) -> Option<&'static str> {
    let (port, cle) = url.strip_prefix("http://127.0.0.1:")?.split_once("/?cle=")?;
    (port.parse::<u16>().is_ok_and(|p| p >= 1024) && cle.len() == 48 && cle.bytes().all(|c| c.is_ascii_hexdigit()))
        .then_some(FONDS)
}

pub fn demande(adresse: u64, taille: usize) -> i64 {
    let proc = crate::kernel::task::current_process();
    let accepte: fn(&str) -> Option<&'static str> = match proc.metadata.lock().name.as_str() {
        "/usr/bin/xdg-open" => fournisseur,
        crate::gui::window_manager::CHEMIN_FONDS => page_des_fonds,
        _ => return -errno::EPERM,
    };
    if !(1..=8192).contains(&taille) { return -errno::EINVAL; }
    let Some(octets) = crate::kernel::abi::user_read(adresse, taille) else {
        return -errno::EFAULT;
    };
    let Ok(url) = String::from_utf8(octets) else { return -errno::EINVAL };
    let Some(nom) = accepte(&url) else { return -errno::EACCES };
    let mut file = FILE.lock();
    if file.len() >= 3 { return -errno::EAGAIN; }
    file.push_back((nom, url));
    drop(file);
    crate::kernel::sync::reveil::INTERFACE.signale(crate::kernel::sync::reveil::Source::Explicite);
    0
}

pub fn prend() -> Option<(&'static str, String)> {
    FILE.lock().pop_front()
}
