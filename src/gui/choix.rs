//! BOUCHAUD_CHOIX_V1 : la personne choisit UN fichier pour une application.
//!
//! Le bureau montre les dossiers ; l'application, elle, n'en voit rien. Elle
//! recoit ensuite ce fichier-la, et lui seul : choisir, c'est permettre. Le
//! panneau est peint par le noyau au-dessus de tout, comme la question d'une
//! permission (`question.rs`, qui le relaie). Regles et gestes : `atelier/choix.rs`.

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::fs::ramfs::NodeKind;
use crate::gui::atelier::choix::{self as g, Choix, Cible, Effet, Element};
use crate::gui::atelier::question::Cadre;
use crate::gui::atelier::{composants, matiere};
use crate::gui::framebuffer as fb;
use crate::gui::windowing::Rect;
use crate::kernel::security::chemins;
use crate::kernel::sync::{signale_interface, SourceReveil, SpinLock};
use crate::kernel::{task, timer::monotonic_ms};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre { Lire, Modifier, Enregistrer, Partager }

#[derive(Clone)]
pub struct Choisi {
    /// Un des lieux montres, puis les dossiers ouverts dessous. Pour un partage :
    /// `dossier` est le programme choisi, `nom` celui que la personne a lu.
    pub lieu: String,
    pub dossier: String,
    pub nom: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refus {
    /// Un autre choix est a l'ecran.
    Occupe,
    /// Sa fenetre n'est pas celle que la personne utilise.
    ArrierePlan,
    Annule,
    /// Personne ne peut repondre.
    SansBureau,
}

const PAS_MS: u64 = 50;
/// Le temps que le bureau note au premier plan une fenetre qui vient de s'ouvrir.
const PREMIER_PLAN_MS: u64 = 500;
/// Sans nouvelles de l'application, elle est morte : le panneau s'en va.
const ABANDON_MS: u64 = 1_500;
/// Le bureau montre le panneau dans ce delai, ou il n'y a pas de bureau.
const APPARITION_MS: u64 = 5_000;
/// Apres « Annuler » : l'application ne peut pas insister aussitot.
const REPIT_MS: u64 = 500;
/// Au-dela, un dossier n'est pas montre en entier.
const ELEMENTS_MAX: usize = 4_000;

struct Demande {
    jeton: u64,
    genre: Genre,
    application: String,
    propose: String,
    vue_ms: u64,
    montree: bool,
    issue: Option<Option<Choisi>>,
}

static DEMANDE: SpinLock<Option<Demande>> = SpinLock::new(None);
static JETON: AtomicU64 = AtomicU64::new(1);
static REPIT: AtomicU64 = AtomicU64::new(0);
/// Le programme dont la fenetre est au premier plan.
static ACTIF: AtomicU32 = AtomicU32::new(0);

// --- L'application ------------------------------------------------------------

/// Attend le choix de la personne.
pub fn demande(pid: u32, application: String, genre: Genre, propose: &str) -> Result<Choisi, Refus> {
    let limite = monotonic_ms() + PREMIER_PLAN_MS;
    while ACTIF.load(Ordering::Acquire) != pid {
        if monotonic_ms() >= limite || task::condamnee_courante() || task::sleep_ns_signalable(10_000_000).is_some() {
            return Err(Refus::ArrierePlan);
        }
    }
    let debut = monotonic_ms();
    if debut < REPIT.load(Ordering::Acquire) { return Err(Refus::Annule); }
    let jeton = JETON.fetch_add(1, Ordering::Relaxed);
    let neuve = Demande { jeton, genre, application, propose: String::from(propose), vue_ms: debut, montree: false, issue: None };
    {
        let mut d = DEMANDE.lock();
        if d.as_ref().is_some_and(|d| debut < d.vue_ms + ABANDON_MS) { return Err(Refus::Occupe); }
        *d = Some(neuve);
    }
    signale_interface(SourceReveil::Explicite);
    let issue = loop {
        // Un signal ou la fermeture de l'application valent « Annuler ».
        let interrompue = task::sleep_ns_signalable(PAS_MS * 1_000_000).is_some() || task::condamnee_courante();
        let maintenant = monotonic_ms();
        let mut place = DEMANDE.lock();
        let Some(d) = place.as_mut().filter(|d| d.jeton == jeton) else { break Err(Refus::Annule) };
        d.vue_ms = maintenant;
        let issue = match d.issue.take() {
            Some(i) => i.ok_or(Refus::Annule),
            None if interrompue => Err(Refus::Annule),
            None if !d.montree && maintenant > debut + APPARITION_MS => Err(Refus::SansBureau),
            None => continue,
        };
        *place = None;
        break issue;
    };
    signale_interface(SourceReveil::Explicite);
    issue
}

// --- Le bureau ------------------------------------------------------------------

struct Vue { jeton: u64, genre: Genre, application: String, choix: Choix, depuis: u64, receveurs: Vec<(String, String)> }
static mut VUE: Option<Vue> = None;
/// La zone reste celle du panneau jusqu'au tour qui suit sa fermeture : c'est
/// elle qu'il faut repeindre.
static GRANDE: AtomicBool = AtomicBool::new(false);

fn vue() -> &'static mut Option<Vue> {
    // SAFETY : fil unique du gestionnaire de fenetres, comme `recherche::ETAT`.
    unsafe { &mut *core::ptr::addr_of_mut!(VUE) }
}

fn ecran() -> ((i32, i32), i32) { ((fb::width() as i32, fb::height() as i32), crate::gui::window::BAR_H as i32) }
pub(crate) fn cadre() -> Cadre { let (e, h) = ecran(); g::cadre(e, h) }

pub fn regle_actif(pid: u32) { ACTIF.store(pid, Ordering::Release); }
pub fn visible() -> bool { vue().is_some() }
pub fn jeton() -> Option<u64> { vue().as_ref().map(|v| v.jeton) }
/// `None` : rien n'est ni n'etait montre.
pub fn zone() -> Option<Cadre> {
    let (e, h) = ecran();
    GRANDE.load(Ordering::Relaxed).then(|| g::zone(e, h))
}

/// Ce que contient le dossier montre, sans ce qu'une personne n'a pas a voir :
/// fichiers caches, identifiants, liens (ils menent ailleurs).
fn lit(choix: &mut Choix) {
    if choix.applications { return; }
    let dossier = choix.dossier();
    let vus: Option<Vec<(usize, bool, String)>> = {
        let fs = crate::fs::ramfs::fs();
        crate::kernel::native::stockage::sans_lien(&fs, choix.racine(), &dossier).map(|d| {
            fs.enfants(d).filter(|&n| matches!(fs.nodes[n].kind, NodeKind::File | NodeKind::Dir))
                .map(|n| (n, fs.nodes[n].kind == NodeKind::Dir, String::from(fs.nodes[n].name_str())))
                .filter(|(_, _, nom)| !nom.starts_with('.') && !chemins::secret(&alloc::format!("{dossier}/{nom}")))
                .take(ELEMENTS_MAX).collect()
        })
    };
    choix.montre(vus.map(|v| v.into_iter().map(|(n, dossier, nom)| Element {
        nom, dossier, taille: if dossier { 0 } else { crate::fs::backing::logical_len(n) as u64 },
    }).collect()));
}

/// Regarde ce que le disque a deja sous le nom ecrit. Rend vrai si cela change.
fn vise(choix: &mut Choix) -> bool {
    if !choix.enregistre { return false; }
    let pris = g::nom_donne(choix.saisie.texte()).and_then(|nom| {
        let fs = crate::fs::ramfs::fs();
        let dossier = crate::kernel::native::stockage::sans_lien(&fs, choix.racine(), &choix.dossier())?;
        fs.find_child(dossier, nom).map(|n| fs.nodes[n].kind != NodeKind::File)
    });
    core::mem::replace(&mut choix.pris, pris) != pris
}

fn publie(v: &Vue) {
    let c = cadre();
    let (o, a) = (g::valider(c), g::annuler(c));
    crate::serial_println!("BOUCHAUD_CHOIX_VUE genre={:?} lieu={} profondeur={} elements={} valider={},{} annuler={},{} rang0={},{} pas={}",
        v.genre, v.choix.lieu, v.choix.sous.len(), v.choix.elements.len(), o.x + o.w / 2, o.y + o.h / 2, a.x + a.w / 2, a.y + a.h / 2,
        v.choix.rang(c, 0).x + 60, v.choix.rang(c, 0).y + 14, g::RANG);
}

/// Rend (l'ecran change, prochaine date utile).
pub fn avance(maintenant: u64) -> (bool, Option<u64>) {
    let vue = vue();
    if vue.is_none() { GRANDE.store(false, Ordering::Relaxed); }
    let neuve = {
        let mut place = DEMANDE.lock();
        if place.as_ref().is_some_and(|d| maintenant > d.vue_ms + ABANDON_MS) { *place = None; }
        match place.as_mut().filter(|d| d.issue.is_none()) {
            Some(d) if vue.as_ref().is_some_and(|v| v.jeton == d.jeton) => return (false, Some(maintenant + ABANDON_MS / 3)),
            Some(d) => {
                d.montree = true;
                Some((d.jeton, d.genre, d.application.clone(), d.propose.clone()))
            }
            None => None,
        }
    };
    let Some((jeton, genre, application, propose)) = neuve else {
        let partie = vue.take().is_some();
        if partie { crate::serial_println!("BOUCHAUD_CHOIX_ABANDONNE"); }
        return (partie, None);
    };
    let mut receveurs = Vec::new();
    if genre == Genre::Partager {
        receveurs = crate::gui::bibliotheque::receveurs(&propose, &application);
        crate::gui::bibliotheque::rafraichit();
    }
    let mut choix = if genre == Genre::Partager { Choix::parmi(receveurs.iter().map(|r| r.0.clone())) } else { Choix::neuf(genre == Genre::Enregistrer, &propose, core::array::from_fn(|i|
        crate::fs::dossiers::SOUS_DOSSIERS.get(i).map_or(String::from("/media"), |nom| crate::fs::dossiers::sous_dossier(nom)))) };
    lit(&mut choix);
    vise(&mut choix);
    publie(vue.insert(Vue { jeton, genre, application, choix, depuis: maintenant, receveurs }));
    GRANDE.store(true, Ordering::Relaxed);
    (true, Some(maintenant + ABANDON_MS / 3))
}

/// Rend vrai s'il faut repeindre.
fn applique(effet: Effet) -> bool {
    let Some(v) = vue().as_mut() else { return false };
    let issue = match effet {
        Effet::Rien => return false,
        Effet::Peindre => { vise(&mut v.choix); return true; }
        Effet::Lire => {
            lit(&mut v.choix);
            vise(&mut v.choix);
            publie(v);
            return true;
        }
        Effet::Annuler => {
            REPIT.store(monotonic_ms() + REPIT_MS, Ordering::Release);
            None
        }
        Effet::Valider => {
            // Apparu depuis : la personne le voit d'abord.
            if vise(&mut v.choix) { return true; }
            let Some(nom) = v.choix.retenu().map(String::from) else { return false };
            let choisi = if v.genre == Genre::Partager {
                let Some((_, chemin)) = v.receveurs.iter().find(|r| r.0 == nom) else { return false };
                Choisi { lieu: String::new(), dossier: chemin.clone(), nom }
            } else { Choisi { lieu: v.choix.racine().clone(), dossier: v.choix.dossier(), nom } };
            crate::gui::question::accorde(crate::gui::question::Accord::Choix(choisi, v.jeton));
            return true;
        }
    };
    conclut(issue);
    true
}

/// Le fichier choisi, une fois la reponse sure : pour le panneau d'alors, ou pour rien.
pub(crate) fn accepte(c: Choisi, jeton: u64) { if self::jeton() == Some(jeton) { conclut(Some(c)); } }
pub(crate) fn refuse(jeton: u64) { if self::jeton() == Some(jeton) { applique(Effet::Annuler); } }

fn conclut(issue: Option<Choisi>) {
    let Some(v) = vue().as_mut() else { return };
    crate::serial_println!("BOUCHAUD_CHOIX_FAIT genre={:?} choisi={} remplace={}", v.genre, issue.is_some() as u8, v.choix.remplacera() as u8);
    if let Some(d) = DEMANDE.lock().as_mut().filter(|d| d.jeton == v.jeton) { d.issue = Some(issue); }
    *vue() = None;
}

/// Tout clic est au panneau tant qu'il est la, meme a cote.
pub fn clic(x: i32, y: i32, montre: Option<u64>, maintenant: u64) -> bool {
    let Some(v) = vue().as_mut() else { return false };
    let effet = v.choix.clic(cadre(), x, y, maintenant.saturating_sub(crate::gui::question::depuis(v.depuis, montre, maintenant)), maintenant);
    applique(effet);
    true
}

/// Le survol et la molette. Rend vrai s'il faut repeindre.
pub fn souris(x: i32, y: i32, crans: i32) -> bool {
    let Some(v) = vue().as_mut() else { return false };
    let mut change = crans != 0 && v.choix.molette(cadre(), crans) == Effet::Peindre;
    let survol = v.choix.cible(cadre(), x, y);
    change |= core::mem::replace(&mut v.choix.survol, survol) != survol;
    change
}

/// Rend vrai s'il faut repeindre.
pub fn touche(touche: g::Touche, mots: bool, montre: Option<u64>, maintenant: u64) -> bool {
    let Some(v) = vue().as_mut() else { return false };
    let effet = v.choix.touche(cadre(), touche, mots, maintenant.saturating_sub(crate::gui::question::depuis(v.depuis, montre, maintenant)));
    applique(effet)
}

pub fn dessine() {
    let Some(v) = vue().as_ref() else { return };
    let (p, c, choix) = (crate::gui::atelier::reglages::palette(), cadre(), &v.choix);
    let rect = |b: Cadre| Rect::new(b.x, b.y, b.w.max(0) as u32, b.h.max(0) as u32);
    let ecrit = |x: i32, y: i32, place: i32, t: &str, couleur: u32, corps: f32, gras: bool| {
        let t = crate::gui::widgets::tronque_a_la_largeur(t, place.max(0) as usize, corps, gras);
        fb::draw_text_prop(x.max(0) as usize, y.max(0) as usize, &t, couleur, corps, gras);
    };
    let r = rect(c);
    matiere::ombre_douce(r, 16, crate::gui::atelier::question::OMBRE as u32, p.ombre_flottant);
    matiere::pave(r, 16, p.contenu, 0xff);
    matiere::filet(r, 16, p.filet, p.filet_opacite);
    let gauche = c.x + g::MARGE;
    crate::gui::question::cadenas(gauche, c.y + 16);
    let nom = &v.application;
    let (titre, dessous) = match v.genre {
        Genre::Lire => (alloc::format!("Choisir un fichier pour {nom}"), alloc::format!("{nom} lira ce fichier, et aucun autre.")),
        Genre::Modifier => (alloc::format!("Choisir un fichier pour {nom}"), alloc::format!("{nom} pourra lire et modifier ce fichier, et aucun autre.")),
        Genre::Partager => (alloc::format!("Envoyer depuis {nom}"), String::from("L'application choisie recevra ce contenu, et rien d'autre.")),
        Genre::Enregistrer => (alloc::format!("Enregistrer pour {nom}"), alloc::format!("{nom} n'aura accès qu'à ce fichier.")),
    };
    ecrit(gauche + 58, c.y + 18, c.w - 58 - 2 * g::MARGE, &titre, p.encre, 16.0, true);
    ecrit(gauche + 58, c.y + 41, c.w - 58 - 2 * g::MARGE, &dessous, p.encre_douce, 13.0, false);
    if choix.enregistre {
        let b = g::champ(c);
        matiere::pave(rect(b), 10, p.champ, 0xff);
        matiere::filet(rect(b), 10, p.accent, 0x70);
        ecrit(b.x + 14, b.y + 10, b.w - 28, choix.saisie.texte(), p.encre, 14.0, false);
        let x = b.x + 14 + fb::text_width(choix.saisie.avant(), 14.0, false) as i32;
        matiere::pave(Rect::new(x.min(b.x + b.w - 14), b.y + 10, 1, 18), 0, p.accent, 0xff);
    }
    let survole = |cible: Cible| choix.survol == Some(cible);
    for (i, nom) in g::LIEUX.iter().enumerate().filter(|_| !choix.applications) {
        let b = choix.boite_lieu(c, i);
        if i == choix.lieu {
            matiere::pave(rect(b), 8, p.accent, 0x38);
        } else if survole(Cible::Lieu(i)) {
            matiere::pave(rect(b), 8, p.survol, p.survol_opacite);
        }
        ecrit(b.x + 12, b.y + 7, b.w - 16, nom, p.encre, 13.5, i == choix.lieu);
    }
    let tete = choix.tete(c);
    if choix.applications {
        ecrit(tete.x + 10, tete.y + 6, tete.w - 20, "Vers quelle application ?", p.encre_douce, 13.0, true);
    } else if choix.sous.is_empty() {
        ecrit(tete.x + 10, tete.y + 6, tete.w - 20, choix.titre_dossier(), p.encre_douce, 13.0, true);
    } else {
        if survole(Cible::Remonter) { matiere::pave(rect(tete), 8, p.survol, p.survol_opacite); }
        ecrit(tete.x + 10, tete.y + 6, tete.w - 20, &alloc::format!("‹  {}", choix.titre_dossier()), p.encre, 13.0, true);
    }
    for i in 0..choix.visibles(c) {
        let n = i + choix.defil;
        let Some(e) = choix.elements.get(n) else { break };
        let b = choix.rang(c, i);
        let choisi = choix.choisi == Some(n);
        if choisi {
            matiere::pave(rect(b), 8, p.accent, 0xff);
        } else if survole(Cible::Ligne(n)) {
            matiere::pave(rect(b), 8, p.survol, p.survol_opacite);
        }
        if choix.applications {
            let exec = v.receveurs.iter().find(|r| r.0 == e.nom).map_or("", |r| r.1.as_str());
            crate::gui::widgets::icone_programme(exec, (b.x + 9) as usize, (b.y + 6) as usize, 20);
        } else {
            crate::gui::icones::dessine_fichier(&e.nom, e.dossier, (b.x + 9) as usize, (b.y + 6) as usize, 20);
        }
        let encre = |normal| if choisi { p.sur_accent } else { normal };
        ecrit(b.x + 40, b.y + 7, b.w - 150, &e.nom, encre(p.encre), 13.5, false);
        let t = if choix.applications { String::new() } else if e.dossier { String::from("›") } else { g::taille_lisible(e.taille) };
        let l = fb::text_width(&t, 12.5, false) as i32;
        ecrit(b.x + b.w - l - 12, b.y + 8, l + 4, &t, encre(p.encre_tenue), 12.5, false);
    }
    if choix.elements.is_empty() {
        let t = if choix.applications { "Aucune application installée ne sait recevoir ce contenu." }
            else if choix.lieu == g::CLES && choix.sous.is_empty() { "Aucune clé USB branchée." }
            else if !choix.present { "Ce dossier n'existe plus." } else { "Aucun fichier ici." };
        ecrit(tete.x + 10, choix.rang(c, 0).y + 8, tete.w - 20, t, p.encre_tenue, 13.5, false);
    }
    let (annuler, valider) = (g::annuler(c), g::valider(c));
    matiere::pave(Rect::new(c.x, annuler.y - 15, c.w as u32, 1), 0, p.separateur, 0xff);
    let remplace = choix.remplacera();
    if remplace {
        ecrit(gauche, annuler.y + 8, annuler.x - gauche - 14, "Ce fichier existe : il sera remplacé.", p.encre, 13.0, true);
    }
    let bouton = |b: Cadre, t: &str, s| composants::bouton(b.x as usize, b.y as usize, b.w as usize, b.h as usize, t, s);
    bouton(annuler, "Annuler", composants::Style::Normal);
    bouton(valider, if remplace { "Remplacer" } else if choix.enregistre { "Enregistrer" } else if choix.applications { "Envoyer" } else { "Choisir" },
        if choix.retenu().is_none() { composants::Style::Inactif } else if remplace { composants::Style::Destructif } else { composants::Style::Principal });
}
