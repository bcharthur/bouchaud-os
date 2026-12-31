//! BOUCHAUD_PERMISSIONS_V1 : la question que pose le bureau quand une
//! application demande un acces pour la premiere fois.
//!
//! Le NOYAU la peint, au-dessus de toutes les fenetres : aucune application, ni le
//! bureau, ne peut la recouvrir (`gfx::sceau`) ni y repondre. La souris seule
//! repond : une frappe destinee a une autre fenetre n'accorde rien.
//!
//! Une souris ou un clavier dont les gestes passent par un service hors du noyau ne
//! suffit pas : la personne recopie alors un code que l'ecran seul montre (`code`).
//!
//! Le choix d'un fichier (`choix.rs`) prend le meme chemin vers l'ecran ; une
//! question de permission passe devant.

use crate::gui::atelier::{composants, matiere, question as g};
use crate::gui::choix;
use crate::gui::event::{Key, KeyEvent};
use crate::gui::{framebuffer as fb, geste};
use crate::gui::installation::{self, Proposition};
use crate::gui::windowing::Rect;
use crate::drivers::{gfx::sceau, mouse::Appui};
use crate::kernel::security::autorisations::{self, Question};
use alloc::string::String;
use core::sync::atomic::{AtomicBool, Ordering::{Acquire, Release}};

/// Une question abandonnee doit quitter l'ecran d'elle-meme.
const RELECTURE_MS: u64 = 250;

struct Vue { question: Option<Question>, depuis: u64, relue: u64, generation: u32 }
/// Fil unique du bureau.
static VUE: crate::kernel::sync::SpinLock<Vue> =
    crate::kernel::sync::SpinLock::new(Vue { question: None, depuis: 0, relue: 0, generation: 0 });

/// Ce que le bureau transmet pour une application du systeme, et que rien ne defait. Un
/// bureau compromis pourrait l'inventer : la personne l'accepte donc sur ce panneau.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Effacement {
    /// Numero de la cle, son nom d'avant, celui voulu.
    Cle(u32, String, String),
    /// L'application, son nom montre, et si elle part avec ses donnees.
    Application(u16, String, bool),
}

impl Effacement {
    fn textes(&self) -> [String; 3] {
        use alloc::format;
        let non = "Annuler, si vous n'avez rien demandé.".into();
        match self {
            Self::Cle(_, ancien, _) if ancien.is_empty() => ["Effacer la clé USB ?".into(), "Tout ce qu'elle contient sera perdu.".into(), non],
            Self::Cle(_, ancien, _) => [format!("Effacer la clé « {ancien} » ?"), "Tout ce qu'elle contient sera perdu.".into(), non],
            Self::Application(_, nom, true) => [format!("Désinstaller {nom} ?"), "Ses données et ses accès partent avec elle.".into(), non],
            Self::Application(_, nom, false) => [format!("Effacer les données de {nom} ?"), "Il s'ouvrira comme la première fois.".into(), non],
        }
    }
    fn fait(self) {
        crate::serial_println!("BOUCHAUD_EFFACEMENT accorde quoi={:?}", self);
        match self {
            Self::Cle(numero, _, nom) => { crate::fs::cle_usb::formate(numero, nom); }
            Self::Application(application, _, entiere) => { autorisations::retire(application, entiere); }
        }
    }
}

#[derive(Clone)]
enum Proposee { Installation(Proposition), Effacement(Effacement) }

/// Une installation ou un effacement a accepter, et depuis quand c'est montre (0 : pas
/// encore).
static PROPOSEE: crate::kernel::sync::SpinLock<Option<(Proposee, u64)>> = crate::kernel::sync::SpinLock::new(None);

static REPIT: crate::kernel::sync::SpinLock<g::Repit> = crate::kernel::sync::SpinLock::new(g::Repit::neuf());

/// Ce que le bureau transmet peut-il encore poser une question ?
pub(crate) fn sollicite() -> bool {
    let libre = REPIT.lock().libre(crate::kernel::timer::monotonic_ms());
    if !libre { crate::serial_println!("BOUCHAUD_QUESTION_REPIT demande ecartee"); }
    libre
}

fn note_refus() {
    if !REPIT.lock().refuse(crate::kernel::timer::monotonic_ms()) { return; }
    use crate::gui::notifications::{pose, Cible, Icone};
    crate::serial_println!("BOUCHAUD_QUESTION_REPIT debut");
    pose(Icone::Alerte, "Trois refus de suite", "Le système n'écoute plus ces demandes pendant une minute.", Cible::Aucune);
}

/// Un effacement ne prend jamais la place d'une question deja posee.
pub(crate) fn efface(e: Effacement) -> bool {
    if !sollicite() { return false; }
    let mut place = PROPOSEE.lock();
    if place.is_some() { return false; }
    crate::serial_println!("BOUCHAUD_EFFACEMENT demande quoi={:?}", e);
    *place = Some((Proposee::Effacement(e), 0));
    true
}

/// La derniere demandee remplace la precedente.
pub fn propose(p: Proposition) {
    if !sollicite() { return; }
    crate::serial_println!("BOUCHAUD_INSTALLATION_PROPOSEE nom=\"{}\" version={} editeur=\"{}\" remplace={}",
        p.nom, p.version, p.editeur(), p.ancienne.as_deref().unwrap_or("-"));
    *PROPOSEE.lock() = Some((Proposee::Installation(p), 0));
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
    if let Some((_, depuis)) = PROPOSEE.lock().as_mut() {
        if couverte { *depuis = 0 } else if *depuis == 0 { *depuis = maintenant.max(1); change = true; }
    }
    change |= geste::avance(couverte || installe(), maintenant);
    let (choix_change, date_choix) = choix::avance(maintenant);
    change |= code::avance(maintenant);
    (change | choix_change, date.into_iter().chain(date_choix).min())
}

/// Rend l'heure depuis laquelle un clic compte : la question est apparue, et elle est a
/// l'ecran. Pas encore montree : l'heure du clic, donc un age nul.
pub(crate) fn depuis(posee: u64, montre: Option<u64>, maintenant: u64) -> u64 { montre.map_or(maintenant, |m| m.max(posee)) }

/// Ce que montre le panneau scelle ; une autre question a un autre nombre.
fn identite() -> u64 {
    if let Some(n) = code::numero() { return 5 << 60 | n; }
    let posee = { let v = VUE.lock(); v.question.as_ref().map(|_| v.depuis) };
    if let Some(d) = posee { return 1 << 60 | d; }
    let proposee = PROPOSEE.lock().as_ref().map(|(_, d)| *d);
    if let Some(d) = proposee { return 2 << 60 | d; }
    if let Some(d) = geste::depuis() { return 3 << 60 | d; }
    choix::jeton().map_or(0, |j| 4 << 60 | j)
}

static CHANGE: AtomicBool = AtomicBool::new(false);
pub fn note_change() { CHANGE.store(true, Release); }
/// Le panneau scelle montre-t-il autre chose que la question du moment ?
pub fn a_sceller() -> bool { CHANGE.load(Acquire) || visible() != sceau::actif() }

/// Dessine le panneau hors de portee du bureau, ou le leve. Sur le fil « desktop ».
pub fn scelle() {
    CHANGE.store(false, Release);
    if !visible() { return sceau::leve(); }
    let (l, h) = ecran();
    let c = if code::visible() || posee() || installe() || geste::pose() { g::cadre(l, h) } else { choix::cadre() };
    sceau::pose(identite(), (c.x.max(0) as usize, c.y.max(0) as usize, c.w as usize, c.h as usize), 16, dessine);
}

/// Une reponse « oui » : tout de suite si la personne l'a donnee sous les yeux du noyau,
/// apres le code sinon.
pub(crate) fn accorde(a: Accord) {
    if sceau::sans_doute() { a.fait() } else { code::demande(a, 0) }
}

fn posee() -> bool { VUE.lock().question.is_some() }
fn installe() -> bool { PROPOSEE.lock().is_some() }
pub fn visible() -> bool { code::visible() || posee() || installe() || geste::pose() || choix::visible() }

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
    if libre && !code::visible() { return None; }
    if code::visible() && e.modificateurs.ctrl && e.modificateurs.alt { return None; }
    avalees[mot] |= bit;
    drop(avalees);
    let montre = sceau::montre(identite());
    if code::visible() { return Some(montre.is_some() && code::touche(e.scancode, e.etendue)); }
    use crate::gui::atelier::choix::Touche;
    let t = match e.logique {
        // Echap n'a pas de touche logique a elle.
        Key::Other if e.scancode == 0x01 && !e.etendue => Touche::Echap,
        Key::Enter => Touche::Entree,
        Key::Up => Touche::Haut,
        Key::Down => Touche::Bas,
        _ => match crate::gui::apps::geste(e) { Some(g) => Touche::Texte(g), None => return Some(false) },
    };
    Some(choix::touche(t, e.modificateurs.ctrl, montre, maintenant))
}

/// Le pointeur et la molette, a chaque tour. Rend (molette prise, repeindre).
pub fn souris(x: i32, y: i32, crans: i32) -> (bool, bool) {
    if code::visible() { return (true, false); }
    if posee() || installe() || geste::pose() || !choix::visible() { return (false, false); }
    (true, choix::souris(x, y, crans))
}

/// Le dernier appui d'une souris : le bureau ne dit ni ou ni quand.
pub fn clic_de_la_personne() -> bool { clic(&crate::drivers::mouse::appui_de_la_personne()) }

/// Vrai : le clic est a la question, la fenetre dessous n'en sait rien.
pub fn clic(a: &Appui) -> bool {
    let (x, y, maintenant) = (a.x, a.y, a.ms);
    let (l, h) = ecran();
    let montre = sceau::montre(identite());
    if visible() && zone().contient(x, y) && !sceau::fidele(a) {
        crate::serial_println!("BOUCHAUD_QUESTION_SCELLEE clic refuse : pointeur montre ailleurs");
        return true;
    }
    if code::visible() { return montre.is_none() || code::clic(g::cadre(l, h), x, y); }
    let (q, reponse) = {
        let mut v = VUE.lock();
        let Some(q) = v.question.clone() else {
            drop(v);
            return clic_proposee(x, y, montre, maintenant).or_else(|| geste::clic(l, h, x, y, montre, maintenant)).unwrap_or_else(|| choix::clic(x, y, montre, maintenant));
        };
        let reponse = g::clic(l, h, x, y, maintenant.saturating_sub(depuis(v.depuis, montre, maintenant)));
        if matches!(reponse, g::Clic::Permettre | g::Clic::Refuser) { v.question = None; }
        (q, reponse)
    };
    match reponse {
        g::Clic::Dehors => return false,
        g::Clic::Rien => {}
        g::Clic::Refuser => Accord::Permission(q).refuse(),
        g::Clic::Permettre => accorde(Accord::Permission(q)),
    }
    true
}

fn clic_proposee(x: i32, y: i32, montre: Option<u64>, maintenant: u64) -> Option<bool> {
    let (l, h) = ecran();
    let mut place = PROPOSEE.lock();
    let (_, posee) = place.as_ref()?;
    let age = if *posee == 0 { 0 } else { maintenant.saturating_sub(depuis(*posee, montre, maintenant)) };
    let reponse = g::clic(l, h, x, y, age);
    if matches!(reponse, g::Clic::Dehors | g::Clic::Rien) { return Some(reponse == g::Clic::Rien); }
    let p = place.take()?.0;
    drop(place);
    let a = match p { Proposee::Installation(p) => Accord::Installation(p), Proposee::Effacement(e) => Accord::Effacement(e) };
    if reponse == g::Clic::Permettre { accorde(a) } else { a.refuse() }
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
    if code::visible() { return code::dessine(); }
    let question = VUE.lock().question.clone();
    if let Some(q) = question {
        // Une identite pour tous les programmes Windows, mais un seul demande.
        let nom = if q.nom == crate::kernel::security::permissions::WINDOWS { "Un programme Windows" } else { &q.nom };
        return panneau(nom, &alloc::format!("veut {}.", q.permission.verbe()), &q.objet,
            "Vous pourrez changer d'avis dans Permissions.", ["Refuser", "Permettre"]);
    }
    let proposee = PROPOSEE.lock().as_ref().map(|(p, _)| p.clone());
    let Some(proposee) = proposee else {
        let Some(g) = geste::montre() else { return choix::dessine() };
        let (titre, phrase, ligne, note) = geste::textes(&g);
        return panneau(&titre, &phrase, &ligne, note, ["Annuler", "Faire"]);
    };
    let i = match proposee {
        Proposee::Installation(i) => i,
        Proposee::Effacement(e) => {
            let [titre, quoi, note] = e.textes();
            return panneau(&titre, &quoi, "", &note, ["Annuler", "Effacer"]);
        }
    };
    let (titre, version, oui) = match &i.ancienne {
        Some(v) => (alloc::format!("Mettre à jour {} ?", i.nom), alloc::format!("Version {v} → {}, {}. Vos données restent.", i.version, i.editeur()), "Mettre à jour"),
        None => (alloc::format!("Installer {} ?", i.nom), alloc::format!("Version {}, {}.", i.version, i.editeur()), "Installer"),
    };
    panneau(&titre, &version, &i.acces, "Rien ne lui est permis sans votre accord.", ["Annuler", oui]);
}

fn fond(c: g::Cadre) {
    let p = crate::gui::atelier::reglages::palette();
    let r = Rect::new(c.x, c.y, c.w as u32, c.h as u32);
    matiere::ombre_douce(r, 16, g::OMBRE as u32, p.ombre_flottant);
    matiere::pave(r, 16, p.contenu, 0xff);
    matiere::filet(r, 16, p.filet, p.filet_opacite);
    cadenas(c.x + 18, c.y + 18);
}

fn panneau(titre: &str, quoi: &str, objet: &str, note: &str, [non, oui]: [&str; 2]) {
    let p = crate::gui::atelier::reglages::palette();
    let (l, h) = ecran();
    let c = g::cadre(l, h);
    fond(c);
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

/// Ce que la personne accepte, retenu tel qu'elle l'a lu.
#[derive(Clone)]
pub(crate) enum Accord { Permission(Question), Installation(Proposition), Effacement(Effacement), Geste(geste::Geste), Choix(choix::Choisi, u64) }

impl Accord {
    fn fait(self) {
        REPIT.lock().accorde();
        match self {
            Self::Permission(q) => autorisations::decide(q.application, q.permission, true),
            Self::Installation(p) => { installation::accepte(p); }
            Self::Effacement(e) => e.fait(),
            Self::Geste(g) => geste::accepte(&g),
            Self::Choix(c, jeton) => choix::accepte(c, jeton),
        }
    }
    pub(crate) fn refuse(self) {
        note_refus();
        match self {
            Self::Permission(q) => autorisations::decide(q.application, q.permission, false),
            Self::Installation(_) | Self::Effacement(_) => {}
            Self::Geste(_) => geste::refuse(),
            Self::Choix(_, jeton) => choix::refuse(jeton),
        }
    }
    fn dit(&self) -> alloc::string::String {
        use alloc::format;
        match self {
            Self::Permission(q) => format!("{} veut {}. {}", q.nom, q.permission.verbe(), q.objet),
            Self::Installation(p) => format!("Installer {} {}, {}.", p.nom, p.version, p.editeur()),
            Self::Effacement(e) => e.textes()[..2].join(" "),
            Self::Geste(g) => format!("{} : {}", g.dit, g.ligne),
            Self::Choix(c, _) => format!("Donner accès à « {} ».", c.nom),
        }
    }
}

mod code {
    //! Le service qui rapporte les gestes d'une souris sans fil pourrait en inventer. Il
    //! ne lit pas l'ecran : quatre chiffres recopies prouvent que quelqu'un le regarde.
    use super::*;
    use crate::kernel::{sync::SpinLock, timer};
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

    /// Sans reponse, la question s'en va comme un refus.
    const ABANDON_MS: u64 = 60_000;

    struct Pose { code: g::Code, accord: Accord, numero: u64, fin: u64 }
    static POSE: SpinLock<Option<Pose>> = SpinLock::new(None);

    pub fn visible() -> bool { POSE.lock().is_some() }
    pub fn numero() -> Option<u64> { POSE.lock().as_ref().map(|p| p.numero) }

    pub fn demande(accord: Accord, fautes: u8) {
        static NUMERO: AtomicU64 = AtomicU64::new(1);
        let code = g::Code::tire(&crate::net::security::tls::rng::random32(), fautes);
        crate::serial_println!("BOUCHAUD_QUESTION_CODE demande fautes={}", fautes);
        #[cfg(feature = "banc-bureau-hostile")]
        crate::serial_println!("BANC_QUESTION_CODE chiffres={:?} pave={:?}", code.chiffres, code.pave);
        *POSE.lock() = Some(Pose { code, accord, numero: NUMERO.fetch_add(1, Relaxed), fin: timer::monotonic_ms() + ABANDON_MS });
        note_change();
    }

    pub fn avance(maintenant: u64) -> bool {
        if POSE.lock().as_ref().is_none_or(|p| maintenant < p.fin) { return false; }
        conclut(g::Suite::Refuse);
        true
    }

    fn conclut(s: g::Suite) {
        note_change();
        if s == g::Suite::Encore { return; }
        let Some(p) = POSE.lock().take() else { return };
        crate::serial_println!("BOUCHAUD_QUESTION_CODE issue={:?}", s);
        match s {
            g::Suite::Juste => p.accord.fait(),
            g::Suite::Faux => demande(p.accord, p.code.fautes() + 1),
            _ => p.accord.refuse(),
        }
    }

    fn donne(chiffre: u8) {
        let s = POSE.lock().as_mut().map(|p| p.code.donne(chiffre));
        if let Some(s) = s { conclut(s); }
    }

    /// Rend vrai s'il faut repeindre.
    pub fn touche(scancode: u8, etendue: bool) -> bool {
        if scancode == 0x01 && !etendue { conclut(g::Suite::Refuse); return true; }
        let Some(n) = g::chiffre_du_clavier(scancode, etendue) else { return false };
        donne(n);
        true
    }

    /// Tout clic est au panneau.
    pub fn clic(c: g::Cadre, x: i32, y: i32) -> bool {
        if g::annuler_code(c).contient(x, y) { conclut(g::Suite::Refuse); return true; }
        let pave = POSE.lock().as_ref().map(|p| p.code.pave);
        let touche = (0..10).find(|i| g::touche_du_pave(c, *i).contient(x, y));
        if let (Some(p), Some(i)) = (pave, touche) { donne(p[i]); }
        true
    }

    /// Les chiffres ne vont que dans le panneau scelle : l'image du bureau n'en a que la place.
    pub fn dessine() {
        let Some((code, dit)) = POSE.lock().as_ref().map(|p| (p.code.clone(), p.accord.dit())) else { return };
        let (p, (l, h)) = (crate::gui::atelier::reglages::palette(), ecran());
        let c = g::cadre(l, h);
        fond(c);
        let ecrit = |x: i32, y: i32, place: i32, t: &str, couleur: u32, corps: f32, gras: bool| {
            let t = crate::gui::widgets::tronque_a_la_largeur(t, place.max(0) as usize, corps, gras);
            fb::draw_text_prop(x.max(0) as usize, y.max(0) as usize, &t, couleur, corps, gras);
        };
        ecrit(c.x + 76, c.y + 18, c.w - 94, "Recopiez ce code pour accepter", p.encre, 16.0, true);
        ecrit(c.x + 76, c.y + 42, c.w - 94, &dit, p.encre, 13.0, false);
        ecrit(c.x + 76, c.y + 62, c.w - 94, if code.fautes() == 0 { "Au clavier, ou en cliquant les chiffres." } else { "Ce n'était pas le bon code. En voici un autre." }, p.encre_douce, 12.5, false);
        let secret = sceau::en_secret();
        let lu = |n: u8| if secret { alloc::format!("{n}") } else { alloc::string::String::from("·") };
        for (i, n) in code.chiffres.iter().enumerate() {
            let fait = i < code.saisis;
            ecrit(c.x + 76 + i as i32 * 34, c.y + 86, 30, &lu(*n), if fait { p.encre_tenue } else { p.encre }, 24.0, true);
        }
        let bouton = |b: g::Cadre, t: &str| composants::bouton(b.x as usize, b.y as usize, b.w as usize, b.h as usize, t, composants::Style::Normal);
        bouton(g::annuler_code(c), "Annuler");
        for (i, n) in code.pave.iter().enumerate() { bouton(g::touche_du_pave(c, i), &lu(*n)); }
    }
}
