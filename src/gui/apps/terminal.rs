//! Application Terminal (rendu). La logique d'execution reutilise le shell via
//! `shell::run_capture` (voir `gui::apps::key_to_app`).

use crate::fs::ramfs;
use crate::gui::framebuffer as fb;
use crate::gui::window::clip;
use crate::users;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Dessine le terminal : historique defilant + ligne de saisie.
pub(crate) fn draw(sb: &[String], input: &str, cwd: usize, occupe: bool, bx: usize, by: usize, bw: usize, bh: usize) {
    let cols = bw / 7;
    let rows = bh / 18;
    let shown = rows.saturating_sub(1);
    // Une ligne trop longue continue a la suivante. On remonte depuis la fin :
    // seules les lignes visibles sont decoupees.
    let mut rangs: Vec<&str> = Vec::new();
    for line in sb.iter().rev() {
        if rangs.len() >= shown { break; }
        let depart = rangs.len();
        let mut reste = line.as_str();
        loop {
            let morceau = clip(reste, cols.max(1));
            rangs.push(morceau);
            reste = &reste[morceau.len()..];
            if reste.is_empty() || morceau.is_empty() { break; }
        }
        rangs[depart..].reverse();
    }
    rangs.truncate(shown);
    let mut yy = by;
    for rang in rangs.iter().rev() {
        fb::draw_text_prop(bx, yy, rang, 0x5bda8b, 14.0, false);
        yy += 18;
    }
    if occupe {
        fb::draw_text_prop(bx, yy, clip("Execution en cours (sans entree standard)...", cols), 0xeff3f8, 14.0, false);
        return;
    }
    let prompt = format!("{}:{}$ ", users::session().username(), ramfs::path_string(&ramfs::fs(), cwd));
    let cur = format!("{}{}_", prompt, input);
    fb::draw_text_prop(bx, yy, clip(&cur, cols), 0xeff3f8, 14.0, false);
}
