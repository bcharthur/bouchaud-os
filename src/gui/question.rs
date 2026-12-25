//! BOUCHAUD_PERMISSIONS_V1 : la question que pose le bureau quand une
//! application demande un acces pour la premiere fois.
//!
//! Le NOYAU la peint, au-dessus de toutes les fenetres : aucune application ne
//! peut la recouvrir ni y repondre. La souris seule repond : une frappe
//! destinee a une autre fenetre n'accorde rien.

use crate::gui::atelier::{composants, matiere, question as g};
use crate::gui::framebuffer as fb;
use crate::gui::windowing::Rect;
use crate::kernel::security::autorisations::{self, Question};

/// Une question abandonnee doit quitter l'ecran d'elle-meme.
const RELECTURE_MS: u64 = 250;

struct Vue { question: Option<Question>, depuis: u64, relue: u64, generation: u32 }
/// Fil unique du bureau.
static VUE: crate::kernel::sync::SpinLock<Vue> =
    crate::kernel::sync::SpinLock::new(Vue { question: None, depuis: 0, relue: 0, generation: 0 });

fn ecran() -> (i32, i32) { (fb::width() as i32, crate::gui::window::BAR_H as i32) }

/// Rend (l'ecran change, prochaine date utile).
pub fn avance(maintenant: u64) -> (bool, Option<u64>) {
    let mut v = VUE.lock();
    let generation = autorisations::generation();
    let mut change = false;
    if generation != v.generation || (v.question.is_some() && maintenant >= v.relue + RELECTURE_MS) {
        v.generation = generation;
        v.relue = maintenant;
        let neuve = autorisations::question();
        let meme = match (&neuve, &v.question) {
            (Some(a), Some(b)) => a.application == b.application && a.permission == b.permission,
            (None, None) => true,
            _ => false,
        };
        if !meme {
            change = true;
            v.depuis = maintenant;
            v.question = neuve;
        }
    }
    (change, v.question.as_ref().map(|_| v.relue + RELECTURE_MS))
}

pub fn visible() -> bool { VUE.lock().question.is_some() }

pub fn zone() -> g::Cadre { let (l, h) = ecran(); g::zone(l, h) }

/// Vrai : le clic est a la question, la fenetre dessous n'en sait rien.
pub fn clic(x: i32, y: i32, maintenant: u64) -> bool {
    let (l, h) = ecran();
    let (q, reponse) = {
        let mut v = VUE.lock();
        let Some(q) = v.question.clone() else { return false };
        let reponse = g::clic(l, h, x, y, maintenant.saturating_sub(v.depuis));
        if matches!(reponse, g::Clic::Permettre | g::Clic::Refuser) { v.question = None; }
        (q, reponse)
    };
    match reponse {
        g::Clic::Dehors => return false,
        g::Clic::Rien => {}
        r => autorisations::decide(q.application, q.permission, r == g::Clic::Permettre),
    }
    true
}

pub fn dessine() {
    let Some(q) = VUE.lock().question.clone() else { return };
    let p = crate::gui::atelier::reglages::palette();
    let (l, h) = ecran();
    let c = g::cadre(l, h);
    let r = Rect::new(c.x, c.y, c.w as u32, c.h as u32);
    matiere::ombre_douce(r, 16, g::OMBRE as u32, p.ombre_flottant);
    matiere::pave(r, 16, p.contenu, 0xff);
    matiere::filet(r, 16, p.filet, p.filet_opacite);
    // Un cadenas : la question vient du systeme.
    let blanc = |dx: i32, dy: i32, w: u32, h: u32, rayon: u32, couleur: u32| matiere::pave(Rect::new(c.x + 18 + dx, c.y + 18 + dy, w, h), rayon, couleur, 0xff);
    blanc(0, 0, 44, 44, 12, p.accent);
    blanc(14, 10, 16, 16, 8, 0xffffff);
    blanc(17, 13, 10, 13, 5, p.accent);
    blanc(11, 20, 22, 15, 3, 0xffffff);
    let (tx, place) = (c.x + 76, (c.w - 76 - 18) as usize);
    let ligne = |y: i32, t: &str, couleur: u32, corps: f32, gras: bool| {
        let t = crate::gui::widgets::tronque_a_la_largeur(t, place, corps, gras);
        fb::draw_text_prop(tx.max(0) as usize, (c.y + y) as usize, &t, couleur, corps, gras);
    };
    // Une identite pour tous les programmes Windows, mais un seul demande.
    let nom = if q.nom == crate::kernel::security::permissions::WINDOWS { "Un programme Windows" } else { &q.nom };
    ligne(18, nom, p.encre, 16.0, true);
    ligne(42, &alloc::format!("veut {}.", q.permission.verbe()), p.encre, 14.0, false);
    if !q.objet.is_empty() { ligne(66, &q.objet, p.encre_tenue, 12.5, false); }
    ligne(92, "Vous pourrez changer d'avis dans Permissions.", p.encre_douce, 12.5, false);
    let bouton = |b: g::Cadre, t: &str, s| composants::bouton(b.x as usize, b.y as usize, b.w as usize, b.h as usize, t, s);
    bouton(g::bouton_refuser(c), "Refuser", composants::Style::Normal);
    bouton(g::bouton_permettre(c), "Permettre", composants::Style::Principal);
}
