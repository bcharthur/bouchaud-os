//! Demandes d'ouverture locales de l'atelier. Ne jamais journaliser l'URL OAuth.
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

pub fn demande(adresse: u64, taille: usize) -> i64 {
    let proc = crate::kernel::task::current_process();
    if proc.metadata.lock().name != "/usr/bin/xdg-open" {
        return -errno::EPERM;
    }
    if !(1..=8192).contains(&taille) { return -errno::EINVAL; }
    let Some(octets) = crate::kernel::abi::user_read(adresse, taille) else {
        return -errno::EFAULT;
    };
    let Ok(url) = String::from_utf8(octets) else { return -errno::EINVAL };
    let Some(nom) = fournisseur(&url) else { return -errno::EACCES };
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
