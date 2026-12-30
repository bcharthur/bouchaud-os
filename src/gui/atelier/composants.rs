//! Elements d'interface communs aux fenetres natives
//! (BOUCHAUD_ATELIER_COMPOSANTS_V1).
//!
//! Une application demande un ROLE (bouton principal, carte, jauge) ; teinte,
//! rayon et espacement viennent d'ici et de `reglages::palette()`. Les
//! applications ring 3 ont les memes dans `userland/libs/police/composants.h`.

use super::{matiere, reglages};
use crate::gui::framebuffer as fb;
use crate::gui::windowing::Rect;

pub const RAYON: u32 = 7;
pub const RAYON_CARTE: u32 = 11;
/// Hauteur d'une barre d'outils et d'un de ses boutons.
pub const BARRE_H: usize = 44;
pub const BOUTON_H: usize = 28;

pub const SUCCES: u32 = 0x30d158;
pub const ALERTE: u32 = 0xffb340;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Normal,
    Principal,
    Destructif,
    Inactif,
}

fn rect(x: usize, y: usize, l: usize, h: usize) -> Rect {
    Rect::new(x as i32, y as i32, l as u32, h as u32)
}

pub fn texte(x: usize, y: usize, s: &str, couleur: u32, gras: bool) -> usize {
    fb::draw_text_prop(x, y, s, couleur, 13.0, gras)
}

/// `s`, raccourci avec « … » s'il depasse `largeur`.
pub fn texte_court(x: usize, y: usize, s: &str, couleur: u32, gras: bool, largeur: usize) {
    if fb::text_width(s, 13.0, gras) <= largeur {
        texte(x, y, s, couleur, gras);
        return;
    }
    let place = largeur.saturating_sub(fb::text_width("…", 13.0, gras));
    let mut fin = 0;
    for (i, c) in s.char_indices() {
        let suite = i + c.len_utf8();
        if fb::text_width(&s[..suite], 13.0, gras) > place {
            break;
        }
        fin = suite;
    }
    let suite = texte(x, y, &s[..fin], couleur, gras);
    texte(suite, y, "…", couleur, gras);
}

pub fn texte_droite(x_droit: usize, y: usize, s: &str, couleur: u32, gras: bool) {
    texte(x_droit.saturating_sub(fb::text_width(s, 13.0, gras)), y, s, couleur, gras);
}

/// Bande pleine largeur, separee du contenu par un trait en bas ou en haut.
pub fn barre(x: usize, y: usize, l: usize, h: usize, trait_en_haut: bool) {
    let p = reglages::palette();
    fb::fill_rect_rgb(x, y, l, h, p.lateral);
    let yt = if trait_en_haut { y } else { y + h.saturating_sub(1) };
    trait_fin(x, yt, l, 1);
}

/// Trait de separation, horizontal (`h` = 1) ou vertical (`l` = 1).
pub fn trait_fin(x: usize, y: usize, l: usize, h: usize) {
    for j in 0..h {
        fb::blend_rect_rgb(x, y + j, l, reglages::palette().survol, 28);
    }
}

pub fn carte(x: usize, y: usize, l: usize, h: usize) {
    let p = reglages::palette();
    let r = rect(x, y, l, h);
    matiere::pave(r, RAYON_CARTE, p.survol, 13);
    matiere::filet(r, RAYON_CARTE, p.survol, 22);
}

/// Voile arrondi d'une ligne : `opacite` faible pour une alternance.
pub fn voile(x: usize, y: usize, l: usize, h: usize, opacite: u8) {
    matiere::pave(rect(x, y, l, h), 5, reglages::palette().survol, opacite);
}

/// Ligne choisie d'une liste.
pub fn choisie(x: usize, y: usize, l: usize, h: usize) {
    matiere::pave(rect(x, y, l, h), 5, reglages::palette().accent,
        if reglages::apparence() == super::theme::Apparence::Sombre { 200 } else { 70 });
}

pub fn bouton(x: usize, y: usize, l: usize, h: usize, s: &str, style: Style) {
    let p = reglages::palette();
    let r = rect(x, y, l, h);
    let encre = match style {
        Style::Principal => { matiere::pave(r, RAYON, p.accent, 255); p.sur_accent }
        Style::Destructif => { matiere::pave(r, RAYON, p.danger, 46); p.danger }
        Style::Normal => { matiere::pave(r, RAYON, p.survol, 28); p.encre }
        Style::Inactif => { matiere::pave(r, RAYON, p.survol, 12); p.encre_tenue }
    };
    if style != Style::Inactif {
        matiere::filet(r, RAYON, p.survol, 24);
    }
    let w = fb::text_width(s, 13.0, false);
    texte(x + l.saturating_sub(w) / 2, y + h.saturating_sub(16) / 2, s, encre, false);
}

/// Jauge en gelule, `pour_mille` de 0 a 1000.
pub fn jauge(x: usize, y: usize, l: usize, h: usize, pour_mille: u32, couleur: u32) {
    let rayon = (h / 2) as u32;
    matiere::pave(rect(x, y, l, h), rayon, reglages::palette().survol, 28);
    let plein = l * pour_mille.min(1000) as usize / 1000;
    if plein > 0 {
        matiere::pave(rect(x, y, plein.max(h), h), rayon, couleur, 255);
    }
}

/// Fleche de repli : vers le bas si `ouvert`, vers la droite sinon.
pub fn chevron(x: usize, y: usize, ouvert: bool, couleur: u32) {
    for i in 0..4 {
        if ouvert {
            fb::fill_rect_rgb(x + i, y + 2 + i, 8 - 2 * i, 1, couleur);
        } else {
            fb::fill_rect_rgb(x + 2 + i, y + i, 1, 8 - 2 * i, couleur);
        }
    }
}
