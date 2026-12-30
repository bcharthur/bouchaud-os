//! Les notifications du bureau, cote noyau : n'importe quel fil en pose une, le
//! bureau les fait vivre et les peint. File, durees et geometrie :
//! `atelier::notification` (pur).

pub use crate::gui::atelier::notification::{Cible, Icone};
use crate::gui::atelier::{matiere, notification as n};
use crate::gui::framebuffer as fb;
use crate::gui::windowing::Rect;
use crate::kernel::sync::SpinLock;

static PILE: SpinLock<n::Pile> = SpinLock::new(n::Pile::neuve());

/// Annonce `titre`, et `detail` en dessous. Un clic ouvre `cible`.
pub fn pose(icone: Icone, titre: &str, detail: &str, cible: Cible) {
    crate::serial_println!("BOUCHAUD_NOTIFICATION titre=\"{}\" detail=\"{}\"", titre, detail);
    PILE.lock().pose(icone, titre, detail, cible);
    crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
}

/// Un peripherique USB vient d'arriver ou de partir.
pub fn annonce_usb(c: &crate::drivers::xhci_active::inventaire::Changement) {
    use crate::drivers::xhci_active::inventaire::Genre;
    // Une cle s'annonce quand son contenu est pret (`fs::cle_usb`).
    if c.support != 0 { return; }
    let icone = match c.genre {
        Genre::Clavier | Genre::ClavierSouris => Icone::Clavier,
        Genre::Souris => Icone::Souris,
        Genre::Stockage => Icone::Stockage,
        _ => Icone::Autre,
    };
    pose(icone, &crate::drivers::xhci_active::inventaire::annonce(c.genre, c.branche), &c.nom, Cible::Usb);
}

/// Voir `Pile::avance`.
pub fn avance(maintenant: u64) -> (bool, Option<u64>) {
    // Mesurer hors du verrou, sur le fil du bureau.
    loop {
        let Some(detail) = PILE.lock().a_mesurer() else { break };
        let lignes = n::en_lignes(&detail, |t| fb::text_width(t, CORPS_DETAIL, false) <= PLACE as usize);
        PILE.lock().mesure(&detail, lignes);
    }
    PILE.lock().avance(maintenant)
}

/// Entre l'icone et la croix.
const PLACE: i32 = n::LARGEUR - 14 - 40 - 12 - 34;
const CORPS_DETAIL: f32 = 12.5;

pub fn visible() -> bool { PILE.lock().visibles().next().is_some() }

pub fn clic(x: i32, y: i32, maintenant: u64) -> Option<Cible> {
    PILE.lock().clic(fb::width() as i32, crate::gui::window::BAR_H as i32, x, y, maintenant)
}

/// Le pointeur est-il sur une bulle ? L'application dessous ne le voit pas.
pub fn sous(x: i32, y: i32) -> bool {
    let (l, h) = (fb::width() as i32, crate::gui::window::BAR_H as i32);
    let cadres = PILE.lock().cadres(l, h);
    cadres.iter().any(|c| x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h)
}

pub fn zone() -> n::Cadre { n::zone(fb::width() as i32, crate::gui::window::BAR_H as i32) }

pub fn dessine(maintenant: u64) {
    let p = crate::gui::atelier::reglages::palette();
    let (bulles, cadres): (alloc::vec::Vec<n::Bulle>, _) = {
        let pile = PILE.lock();
        (pile.visibles().cloned().collect(), pile.cadres(fb::width() as i32, crate::gui::window::BAR_H as i32))
    };
    for (b, c) in bulles.iter().zip(cadres) {
        let x = c.x + b.decalage(maintenant);
        let r = Rect::new(x, c.y, c.w as u32, c.h as u32);
        matiere::ombre_douce(r, 14, n::OMBRE as u32, p.ombre_flottant);
        matiere::pave(r, 14, p.contenu, 0xf6);
        matiere::filet(r, 14, p.filet, p.filet_opacite);
        dessine_icone(&b.icone, x + 14, c.y + 14);
        let place = (c.w - n::LARGEUR + PLACE).max(0) as usize;
        let tx = x + 66;
        if tx >= fb::width() as i32 { continue; }
        texte(tx, c.y + 14, &b.titre, place, p.encre, 14.0, true);
        for (i, ligne) in b.lignes.iter().enumerate() {
            texte(tx, c.y + 36 + i as i32 * n::INTERLIGNE, ligne, place, p.encre_douce, CORPS_DETAIL, false);
        }
        let k = n::croix(n::Cadre { x, ..c });
        texte(k.x + 8, k.y + 5, "\u{d7}", 20, p.encre_tenue, 14.0, false);
    }
}

fn texte(x: i32, y: i32, t: &str, place: usize, couleur: u32, corps: f32, gras: bool) {
    let t = crate::gui::widgets::tronque_a_la_largeur(t, place, corps, gras);
    fb::draw_text_prop(x.max(0) as usize, y.max(0) as usize, &t, couleur, corps, gras);
}

/// L'icone de l'application, ou un pictogramme de 40 pixels dans un carre arrondi de couleur.
fn dessine_icone(icone: &Icone, x: i32, y: i32) {
    if let Icone::Application(exec) = icone {
        let sienne = crate::gui::bibliotheque::liste().iter().find(|a| a.exec == *exec).and_then(|a| a.icone.as_deref());
        if let Some(image) = sienne {
            return crate::gui::icones::dessine_externe(image, x.max(0) as usize, y.max(0) as usize, 40);
        }
    }
    let p = crate::gui::atelier::reglages::palette();
    let blanc = |dx: i32, dy: i32, w: u32, h: u32, rayon: u32, a: u8| matiere::pave(Rect::new(x + dx, y + dy, w, h), rayon, 0xffffff, a);
    let fond = if *icone == Icone::Alerte { p.danger } else { p.accent };
    matiere::pave(Rect::new(x, y, 40, 40), 11, fond, 0xff);
    match icone {
        Icone::Stockage => {
            blanc(15, 8, 10, 8, 1, 0xb0);
            blanc(12, 16, 16, 17, 4, 0xff);
        }
        Icone::Clavier => {
            blanc(7, 12, 26, 16, 4, 0xff);
            let touche = |dx: i32, dy: i32, w: u32| matiere::pave(Rect::new(x + dx, y + dy, w, 2), 0, fond, 0xff);
            for i in 0..5 { touche(10 + i * 4, 16, 2); touche(10 + i * 4, 20, 2); }
            touche(14, 24, 12);
        }
        Icone::Souris => {
            blanc(13, 8, 14, 24, 7, 0xff);
            matiere::pave(Rect::new(x + 19, y + 12, 2, 6), 1, fond, 0xff);
        }
        Icone::Autre => {
            blanc(12, 9, 16, 12, 2, 0xff);
            blanc(17, 21, 6, 10, 1, 0xff);
        }
        Icone::Application(_) => {
            blanc(9, 10, 22, 20, 4, 0xff);
            matiere::pave(Rect::new(x + 9, y + 16, 22, 2), 0, fond, 0xff);
        }
        Icone::Fichier => {
            blanc(18, 8, 4, 12, 1, 0xff);
            for i in 0..7 { blanc(13 + i, 18 + i, (14 - 2 * i) as u32, 1, 0, 0xff); }
            blanc(11, 29, 18, 3, 1, 0xff);
        }
        Icone::Alerte => {
            blanc(18, 9, 4, 14, 2, 0xff);
            blanc(18, 27, 4, 4, 2, 0xff);
        }
    }
}
