//! Application Terminal (rendu). La logique d'execution reutilise le shell via
//! `shell::run_capture` (voir `gui::apps::key_to_app`).

use crate::fs::ramfs;
use crate::gui::framebuffer as fb;
use crate::gui::atelier::saisie::LigneCommande;
use crate::users;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const TAILLE: f32 = 14.0;
const RANG: usize = 18;

/// Coupe un texte en rangs de `largeur` pixels. La police est proportionnelle :
/// compter des caracteres coupait des lignes au bord, ou trop tot.
fn rangs(texte: &str, largeur: usize) -> Vec<&str> {
    let mut sortie = Vec::new();
    let (mut debut, mut x) = (0, 0);
    let mut b = [0u8; 4];
    for (i, c) in texte.char_indices() {
        let l = fb::text_width(c.encode_utf8(&mut b), TAILLE, false) as usize;
        if x + l > largeur && i > debut {
            sortie.push(&texte[debut..i]);
            (debut, x) = (i, 0);
        }
        x += l;
    }
    sortie.push(&texte[debut..]);
    sortie
}

/// Dessine le terminal : historique defilant + ligne de saisie.
pub(crate) fn draw(sb: &[String], input: &LigneCommande, cwd: usize, occupe: bool, bx: usize, by: usize, bw: usize, bh: usize) {
    let largeur = bw.saturating_sub(4);
    let total = (bh / RANG).max(1);
    let prompt = format!("{}:{}$ ", users::session().username(), ramfs::path_string(&ramfs::fs(), cwd));
    let ligne = if occupe {
        String::from("Execution en cours (sans entree standard)...")
    } else {
        format!("{}{}", prompt, input.saisie.texte())
    };
    let saisie = rangs(&ligne, largeur);
    // Le rang et l'abscisse du curseur, dans la ligne deja coupee.
    let mut reste = prompt.len() + input.saisie.avant().len();
    let mut curseur = (0, 0);
    for (i, r) in saisie.iter().enumerate() {
        if reste <= r.len() || i + 1 == saisie.len() {
            curseur = (i, fb::text_width(&r[..reste.min(r.len())], TAILLE, false) as usize);
            break;
        }
        reste -= r.len();
    }
    // Une saisie plus haute que la fenetre montre les rangs autour du curseur.
    let premier = (curseur.0 + 1).saturating_sub(total);
    let visibles = &saisie[premier..saisie.len().min(premier + total)];

    // On remonte depuis la fin : seules les lignes visibles sont decoupees.
    let place = total - visibles.len();
    let voulus = place + input.defil;
    let mut hauts: Vec<&str> = Vec::new();
    for line in sb.iter().rev() {
        if hauts.len() >= voulus { break; }
        hauts.extend(rangs(line, largeur).iter().rev());
    }
    let fin = hauts.len().min(voulus);
    let debut = fin.saturating_sub(place);
    let mut yy = by;
    for rang in hauts[debut..fin].iter().rev() {
        fb::draw_text_prop(bx, yy, rang, 0x5bda8b, TAILLE, false);
        yy += RANG;
    }
    let y0 = yy;
    for rang in visibles {
        fb::draw_text_prop(bx, yy, rang, 0xeff3f8, TAILLE, false);
        yy += RANG;
    }
    if !occupe {
        fb::fill_rect_rgb(bx + curseur.1, y0 + (curseur.0 - premier) * RANG + 1, 2, RANG - 3, 0xeff3f8);
    }
}
