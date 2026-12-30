//! BOUCHAUD_PERMISSIONS_V1 : la question que pose le bureau quand une
//! application demande un acces pour la premiere fois.
//!
//! Le NOYAU la peint, au-dessus de toutes les fenetres : aucune application ne
//! peut la recouvrir ni y repondre. La souris seule repond : une frappe
//! destinee a une autre fenetre n'accorde rien.
//!
//! Le choix d'un fichier (`choix.rs`) prend le meme chemin vers l'ecran ; une
//! question de permission passe devant.

use crate::gui::atelier::{composants, matiere, question as g};
use crate::gui::choix;
use crate::gui::event::{Key, KeyEvent};
use crate::gui::{framebuffer as fb, geste};
use crate::gui::installation::{self, Proposition};
use crate::gui::windowing::Rect;
use crate::kernel::security::autorisations::{self, Question};

/// Une question abandonnee doit quitter l'ecran d'elle-meme.
const RELECTURE_MS: u64 = 250;

struct Vue { question: Option<Question>, depuis: u64, relue: u64, generation: u32 }
/// Fil unique du bureau.
static VUE: crate::kernel::sync::SpinLock<Vue> =
    crate::kernel::sync::SpinLock::new(Vue { question: None, depuis: 0, relue: 0, generation: 0 });

/// Une installation a accepter, et depuis quand elle est montree (0 : pas encore).
static INSTALLATION: crate::kernel::sync::SpinLock<Option<(Proposition, u64)>> = crate::kernel::sync::SpinLock::new(None);

/// La derniere demandee remplace la precedente.
pub fn propose(p: Proposition) {
    crate::serial_println!("BOUCHAUD_INSTALLATION_PROPOSEE nom=\"{}\" version={} editeur=\"{}\" remplace={}",
        p.nom, p.version, p.editeur(), p.ancienne.as_deref().unwrap_or("-"));
    *INSTALLATION.lock() = Some((p, 0));
}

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
    let date = v.question.as_ref().map(|_| v.relue + RELECTURE_MS);
    // Une permission passe devant : le delai de garde repart quand elle s'en va.
    let couverte = v.question.is_some();
    drop(v);
    if let Some((_, depuis)) = INSTALLATION.lock().as_mut() {
        if couverte { *depuis = 0 } else if *depuis == 0 { *depuis = maintenant.max(1); change = true; }
    }
    change |= geste::avance(couverte || installe(), maintenant);
    let (choix_change, date_choix) = choix::avance(maintenant);
    (change | choix_change, date.into_iter().chain(date_choix).min())
}

fn posee() -> bool { VUE.lock().question.is_some() }
fn installe() -> bool { INSTALLATION.lock().is_some() }
pub fn visible() -> bool { posee() || installe() || geste::pose() || choix::visible() }

/// Celle du choix contient celle de la question.
pub fn zone() -> g::Cadre { let (l, h) = ecran(); choix::zone().unwrap_or(g::zone(l, h)) }

/// Les touches dont l'appui etait pour le panneau : leur relachement aussi.
static AVALEES: crate::kernel::sync::SpinLock<[u64; 4]> = crate::kernel::sync::SpinLock::new([0; 4]);

/// `None` : la touche n'est pas pour nous. Sinon, faut-il repeindre ?
pub fn touche(e: &KeyEvent, maintenant: u64) -> Option<bool> {
    let rang = (e.scancode as usize & 0x7f) | (e.etendue as usize) << 7;
    let (mot, bit) = (rang / 64, 1u64 << (rang % 64));
    let libre = !choix::visible() || posee()
        // Verrouiller la session reste possible.
        || e.modificateurs.ctrl && e.modificateurs.alt && matches!(e.logique, Key::Char(b'l') | Key::Char(b'L'));
    let mut avalees = AVALEES.lock();
    if !e.appui {
        let notre = avalees[mot] & bit != 0;
        avalees[mot] &= !bit;
        return notre.then_some(false);
    }
    if libre { return None; }
    avalees[mot] |= bit;
    drop(avalees);
    use crate::gui::atelier::choix::Touche;
    let t = match e.logique {
        // Echap n'a pas de touche logique a elle.
        Key::Other if e.scancode == 0x01 && !e.etendue => Touche::Echap,
        Key::Enter => Touche::Entree,
        Key::Up => Touche::Haut,
        Key::Down => Touche::Bas,
        _ => match crate::gui::apps::geste(e) { Some(g) => Touche::Texte(g), None => return Some(false) },
    };
    Some(choix::touche(t, e.modificateurs.ctrl, maintenant))
}

/// Le pointeur et la molette, a chaque tour. Rend (molette prise, repeindre).
pub fn souris(x: i32, y: i32, crans: i32) -> (bool, bool) {
    if posee() || installe() || geste::pose() || !choix::visible() { return (false, false); }
    (true, choix::souris(x, y, crans))
}

/// Vrai : le clic est a la question, la fenetre dessous n'en sait rien.
pub fn clic(x: i32, y: i32, maintenant: u64) -> bool {
    let (l, h) = ecran();
    let (q, reponse) = {
        let mut v = VUE.lock();
        let Some(q) = v.question.clone() else {
            drop(v);
            return clic_installation(x, y, maintenant).or_else(|| geste::clic(l, h, x, y, maintenant)).unwrap_or_else(|| choix::clic(x, y, maintenant));
        };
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

fn clic_installation(x: i32, y: i32, maintenant: u64) -> Option<bool> {
    let (l, h) = ecran();
    let mut place = INSTALLATION.lock();
    let (_, depuis) = place.as_ref()?;
    let age = if *depuis == 0 { 0 } else { maintenant.saturating_sub(*depuis) };
    let reponse = g::clic(l, h, x, y, age);
    if matches!(reponse, g::Clic::Dehors | g::Clic::Rien) { return Some(reponse == g::Clic::Rien); }
    let p = place.take()?.0;
    drop(place);
    if reponse == g::Clic::Permettre { installation::accepte(p); }
    Some(true)
}

/// Un cadenas : ce panneau vient du systeme.
pub(crate) fn cadenas(x: i32, y: i32) {
    let accent = crate::gui::atelier::reglages::palette().accent;
    let blanc = |dx: i32, dy: i32, w: u32, h: u32, rayon: u32, couleur: u32| matiere::pave(Rect::new(x + dx, y + dy, w, h), rayon, couleur, 0xff);
    blanc(0, 0, 44, 44, 12, accent);
    blanc(14, 10, 16, 16, 8, 0xffffff);
    blanc(17, 13, 10, 13, 5, accent);
    blanc(11, 20, 22, 15, 3, 0xffffff);
}

pub fn dessine() {
    let question = VUE.lock().question.clone();
    if let Some(q) = question {
        // Une identite pour tous les programmes Windows, mais un seul demande.
        let nom = if q.nom == crate::kernel::security::permissions::WINDOWS { "Un programme Windows" } else { &q.nom };
        return panneau(nom, &alloc::format!("veut {}.", q.permission.verbe()), &q.objet,
            "Vous pourrez changer d'avis dans Permissions.", ["Refuser", "Permettre"]);
    }
    let proposee = INSTALLATION.lock().as_ref().map(|(p, _)| p.clone());
    let Some(i) = proposee else {
        let Some(g) = geste::montre() else { return choix::dessine() };
        let (titre, phrase, ligne, note) = geste::textes(&g);
        return panneau(&titre, &phrase, &ligne, note, ["Annuler", "Faire"]);
    };
    let (titre, version, oui) = match &i.ancienne {
        Some(v) => (alloc::format!("Mettre à jour {} ?", i.nom), alloc::format!("Version {v} → {}, {}. Vos données restent.", i.version, i.editeur()), "Mettre à jour"),
        None => (alloc::format!("Installer {} ?", i.nom), alloc::format!("Version {}, {}.", i.version, i.editeur()), "Installer"),
    };
    panneau(&titre, &version, &i.acces, "Rien ne lui est permis sans votre accord.", ["Annuler", oui]);
}

fn panneau(titre: &str, quoi: &str, objet: &str, note: &str, [non, oui]: [&str; 2]) {
    let p = crate::gui::atelier::reglages::palette();
    let (l, h) = ecran();
    let c = g::cadre(l, h);
    let r = Rect::new(c.x, c.y, c.w as u32, c.h as u32);
    matiere::ombre_douce(r, 16, g::OMBRE as u32, p.ombre_flottant);
    matiere::pave(r, 16, p.contenu, 0xff);
    matiere::filet(r, 16, p.filet, p.filet_opacite);
    cadenas(c.x + 18, c.y + 18);
    let (tx, place) = (c.x + 76, (c.w - 76 - 18) as usize);
    let ligne = |y: i32, t: &str, couleur: u32, corps: f32, gras: bool| {
        let t = crate::gui::widgets::tronque_a_la_largeur(t, place, corps, gras);
        fb::draw_text_prop(tx.max(0) as usize, (c.y + y) as usize, &t, couleur, corps, gras);
    };
    ligne(18, titre, p.encre, 16.0, true);
    ligne(42, quoi, p.encre, 14.0, false);
    if !objet.is_empty() { ligne(66, objet, p.encre_tenue, 12.5, false); }
    ligne(92, note, p.encre_douce, 12.5, false);
    let bouton = |b: g::Cadre, t: &str, s| composants::bouton(b.x as usize, b.y as usize, b.w as usize, b.h as usize, t, s);
    bouton(g::bouton_refuser(c), non, composants::Style::Normal);
    bouton(g::bouton_permettre(c), oui, composants::Style::Principal);
}
