//! Ecran de session : on s'identifie avant d'entrer, et on peut se reverrouiller.
//!
//! Modal : il prend le fil du bureau, l'ecran et le clavier, et ne rend la main
//! que sur une ouverture reussie. Les applications continuent de tourner derriere
//! mais rien ne les montre ni ne leur parle (le bureau ne lit plus ses entrees).
//!
//! # Trois facteurs
//!
//! Mot de passe (clavier), code PIN (clavier ou pave a l'ecran), schema (on
//! relie 4 a 9 points d'une grille 3x3, a la souris). Un compte n'offre que les
//! facteurs qu'il a poses. `Tab` ou un clic sur l'onglet passe de l'un a l'autre.
//!
//! # Garde-fous
//!
//! * Le delai apres echecs (`users::verrou::Essais`) est compte PAR COMPTE sur
//!   l'horloge monotone ; pendant le delai, les saisies sont ignorees et ecrites
//!   « Réessayez dans N s ».
//! * Le texte saisi est ecrase avant d'etre libere, jamais journalise. Le journal
//!   serie ne recoit que le compte, le facteur et le resultat.
//! * Aucun facteur n'est pose par defaut : tant qu'aucun compte n'en a, ce module
//!   ne s'affiche pas et la machine reste utilisable comme avant. Poser un facteur
//!   est un acte volontaire (`session` dans le terminal) ; l'oublier de tous est
//!   une perte du systeme installe, d'ou le message qui l'annonce a la pose.

use alloc::string::String;
use alloc::vec::Vec;

use crate::drivers::keyboard;
use crate::gui::atelier::{fond, matiere};
use crate::gui::event::Key;
use crate::gui::framebuffer as fb;
use crate::gui::mouse;
use crate::gui::windowing::Rect;
use crate::users::verrou::{self, Essais, Facteur};
use crate::users::{self, MAX_USERS};

pub mod protege;

const ACCENT: u32 = 0x0a84ff;
const TEXTE: u32 = 0xf5f5f7;
const DISCRET: u32 = 0xb4b4ba;
const ALERTE: u32 = 0xf2555a;
const VERRE: u32 = 0x1c1c1f;

/// Pourquoi l'ecran s'affiche (le texte d'accueil en depend).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Raison {
    Demarrage,
    Verrouillage,
    Inactivite,
    Veille,
}

static mut ESSAIS: [(u16, Essais); MAX_USERS] = [(u16::MAX, Essais::neuf()); MAX_USERS];

fn essais_de(uid: u16) -> &'static mut Essais {
    // SAFETY : fil unique du bureau, comme le reste du module.
    unsafe {
        let t = &mut *core::ptr::addr_of_mut!(ESSAIS);
        if let Some(i) = t.iter().position(|e| e.0 == uid) {
            return &mut t[i].1;
        }
        let i = t.iter().position(|e| e.0 == u16::MAX).unwrap_or(0);
        t[i] = (uid, Essais::neuf());
        &mut t[i].1
    }
}

/// Ecrase un texte secret avant de le liberer.
fn efface(s: &mut String) {
    // SAFETY : on n'ecrit que des zeros, qui sont de l'UTF-8 valide.
    unsafe {
        for b in s.as_bytes_mut() {
            core::ptr::write_volatile(b, 0);
        }
    }
    s.clear();
}

struct Ecran {
    comptes: Vec<u16>,
    choisi: usize,
    mode: Facteur,
    saisie: String,
    points: Vec<u8>,
    trace: bool,
    message: Option<String>,
    secousse: u32,
    verifie: bool,
    raison: Raison,
    depart_ms: u64,
}

impl Ecran {
    fn uid(&self) -> u16 {
        self.comptes[self.choisi]
    }

    fn nom(&self) -> alloc::string::String {
        users::name_of_uid(self.uid())
    }

    fn masque(&self) -> u8 {
        // Un code court se devine hors ligne : seul le mot de passe ouvre le volume.
        if crate::fs::atelier::ferme() { return Facteur::MotDePasse.bit(); }
        users::facteurs_disponibles(&self.nom())
    }

    fn modes(&self) -> Vec<Facteur> {
        let m = self.masque();
        [Facteur::MotDePasse, Facteur::Pin, Facteur::Schema]
            .into_iter()
            .filter(|f| m & f.bit() != 0)
            .collect()
    }

    fn reinitialise_saisie(&mut self) {
        efface(&mut self.saisie);
        self.points.clear();
        self.trace = false;
    }

    /// Le premier facteur disponible du compte, le schema d'abord s'il existe :
    /// c'est le plus rapide a l'ecran.
    fn mode_initial(&self) -> Facteur {
        let m = self.masque();
        for f in [Facteur::Pin, Facteur::Schema, Facteur::MotDePasse] {
            if m & f.bit() != 0 {
                return f;
            }
        }
        Facteur::MotDePasse
    }
}

// --- Geometrie ---------------------------------------------------------------

const PLAQUE_L: usize = 440;
const PLAQUE_H: usize = 600;
const TOUCHE: usize = 64;
const ECART: usize = 14;
const PAS_SCHEMA: usize = 84;
const RAYON_POINT: usize = 11;
const RAYON_PRISE: i32 = 32;

fn plaque() -> (usize, usize) {
    let (l, h) = (fb::width(), fb::height());
    ((l.saturating_sub(PLAQUE_L)) / 2, (h.saturating_sub(PLAQUE_H)) / 2)
}

/// Centre de la touche `i` (0..=11) du pave : 1-9, puis effacer, 0, valider.
fn centre_touche(i: usize) -> (i32, i32) {
    let (px, py) = plaque();
    let (col, lig) = (i % 3, i / 3);
    let largeur = 3 * TOUCHE + 2 * ECART;
    let x0 = px + (PLAQUE_L - largeur) / 2 + TOUCHE / 2;
    let y0 = py + 330;
    ((x0 + col * (TOUCHE + ECART)) as i32, (y0 + lig * (TOUCHE + ECART)) as i32)
}

fn centre_point(i: usize) -> (i32, i32) {
    let (px, py) = plaque();
    let x0 = px + PLAQUE_L / 2 - PAS_SCHEMA;
    let y0 = py + 330;
    ((x0 + (i % 3) * PAS_SCHEMA) as i32, (y0 + (i / 3) * PAS_SCHEMA) as i32)
}

fn onglet_rect(rang: usize, total: usize) -> (i32, i32, i32, i32) {
    let (px, py) = plaque();
    let l = 118usize;
    let ecart = 10usize;
    let somme = total * l + total.saturating_sub(1) * ecart;
    let x = px + (PLAQUE_L.saturating_sub(somme)) / 2 + rang * (l + ecart);
    (x as i32, (py + PLAQUE_H - 64) as i32, l as i32, 32)
}

fn dans(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}

fn rect(x: i32, y: i32, l: i32, h: i32) -> Rect {
    Rect::new(x, y, l.max(0) as u32, h.max(0) as u32)
}

fn centre_texte(cx: usize, y: usize, t: &str, couleur: u32, px: f32, gras: bool) {
    let l = fb::text_width(t, px, gras);
    fb::draw_text_prop(cx.saturating_sub(l / 2), y, t, couleur, px, gras);
}

/// Voile uniforme sur tout l'ecran (`blend_rect_rgb` ne peint qu'une ligne).
fn voile(couleur: u32, opacite: u8) {
    let (l, h) = (fb::width(), fb::height());
    for y in 0..h {
        fb::blend_rect_rgb(0, y, l, couleur, opacite);
    }
}

fn disque(cx: i32, cy: i32, r: i32, couleur: u32, opacite: u8) {
    matiere::pave(rect(cx - r, cy - r, 2 * r, 2 * r), r as u32, couleur, opacite);
}

fn trait_entre(a: (i32, i32), b: (i32, i32), couleur: u32, opacite: u8) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let n = (dx.abs().max(dy.abs()) / 3).max(1);
    for i in 0..=n {
        let (x, y) = (a.0 + dx * i / n, a.1 + dy * i / n);
        disque(x, y, 3, couleur, opacite);
    }
}

// --- Peinture ----------------------------------------------------------------

fn peint(e: &Ecran, maintenant_ms: u64, curseur: (usize, usize)) {
    fb::reset_clip();
    let (l, h) = (fb::width(), fb::height());
    fond::dessine();
    voile(VERRE, 120);

    // Ouverture douce : le rideau noir se leve en 350 ms ; un ecran qui
    // apparait d'un coup est une coupure, un qui se revele est une transition.
    let age = maintenant_ms.saturating_sub(e.depart_ms);

    let (px, py) = plaque();
    // Secousse d'un mauvais essai : decalage horizontal amorti.
    let decalage = if e.secousse > 0 {
        let amp = (e.secousse as i32).min(12);
        if e.secousse % 2 == 0 { amp } else { -amp }
    } else {
        0
    };
    let px_i = px as i32 + decalage;
    matiere::ombre_douce(rect(px_i, py as i32, PLAQUE_L as i32, PLAQUE_H as i32), 28, 36, 90);
    matiere::plaque_verre(rect(px_i, py as i32, PLAQUE_L as i32, PLAQUE_H as i32), 28, 215);

    let cx = (px_i as usize) + PLAQUE_L / 2;
    // Pastille du compte.
    disque(cx as i32, py as i32 + 74, 38, ACCENT, 230);
    let initiale = e.nom().chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('?');
    let mut tmp = [0u8; 4];
    centre_texte(cx, py + 56, initiale.encode_utf8(&mut tmp), 0xffffff, 30.0, true);
    centre_texte(cx, py + 128, &e.nom(), TEXTE, 24.0, true);
    let accueil = match e.raison {
        Raison::Demarrage if crate::fs::atelier::ferme() => "Vos fichiers sont chiffrés",
        Raison::Demarrage => "Bienvenue",
        Raison::Verrouillage => "Session verrouillée",
        Raison::Inactivite => "Verrouillée après inactivité",
        Raison::Veille => "Verrouillée pendant la veille",
    };
    centre_texte(cx, py + 164, accueil, DISCRET, 15.0, false);

    // Autres comptes.
    if e.comptes.len() > 1 {
        let ligne = alloc::format!("< {} / {} >  autre compte : flèches", e.choisi + 1, e.comptes.len());
        centre_texte(cx, py + 186, &ligne, DISCRET, 12.0, false);
    }

    let consigne = match e.mode {
        Facteur::MotDePasse => "Mot de passe",
        Facteur::Pin => "Code PIN",
        Facteur::Schema => "Dessinez votre schéma",
    };
    centre_texte(cx, py + 214, consigne, TEXTE, 16.0, true);

    match e.mode {
        Facteur::MotDePasse => {
            let champ = rect(cx as i32 - 150, py as i32 + 252, 300, 46);
            matiere::pave(champ, 14, 0xffffff, 40);
            matiere::filet(champ, 14, 0xffffff, 90);
            let n = e.saisie.chars().count().min(18);
            let debut = cx as i32 - (n as i32 * 18) / 2 + 9;
            for i in 0..n {
                disque(debut + i as i32 * 18, py as i32 + 275, 5, TEXTE, 255);
            }
            if n == 0 {
                centre_texte(cx, py + 264, "Entrée pour valider", DISCRET, 13.0, false);
            }
        }
        Facteur::Pin => {
            let n = e.saisie.chars().count().min(verrou::PIN_MAX);
            let debut = cx as i32 - (verrou::PIN_MAX as i32 * 22) / 2 + 11;
            for i in 0..verrou::PIN_MAX {
                let plein = i < n;
                disque(debut + i as i32 * 22, py as i32 + 258, 6, if plein { TEXTE } else { 0xffffff },
                       if plein { 255 } else { 60 });
            }
            const LIB: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "<", "0", "OK"];
            for i in 0..12 {
                let (tx, ty) = centre_touche(i);
                let sur = {
                    let (mx, my) = (curseur.0 as i32, curseur.1 as i32);
                    (mx - tx).pow(2) + (my - ty).pow(2) <= (TOUCHE as i32 / 2).pow(2)
                };
                disque(tx, ty, TOUCHE as i32 / 2, if i == 11 { ACCENT } else { 0xffffff }, if sur { 90 } else { 38 });
                centre_texte(tx as usize, (ty - 11) as usize, LIB[i], TEXTE, 22.0, i == 11);
            }
        }
        Facteur::Schema => {
            // Traits d'abord, points par-dessus.
            for w in e.points.windows(2) {
                trait_entre(centre_point(w[0] as usize), centre_point(w[1] as usize), ACCENT, 230);
            }
            if e.trace {
                if let Some(&d) = e.points.last() {
                    trait_entre(centre_point(d as usize), (curseur.0 as i32, curseur.1 as i32), ACCENT, 140);
                }
            }
            for i in 0..9 {
                let (x, y) = centre_point(i);
                let actif = e.points.contains(&(i as u8));
                if actif {
                    disque(x, y, RAYON_POINT as i32 + 9, ACCENT, 70);
                }
                disque(x, y, RAYON_POINT as i32, if actif { ACCENT } else { 0xffffff }, if actif { 255 } else { 150 });
            }
        }
    }

    // Message : erreur, delai restant, verification.
    if let Some(m) = &e.message {
        centre_texte(cx, py + 296, m, ALERTE, 14.0, true);
    } else if e.verifie {
        centre_texte(cx, py + 296, "Vérification…", DISCRET, 14.0, false);
    }

    // Onglets de facteurs.
    let modes = e.modes();
    if modes.len() > 1 {
        for (i, f) in modes.iter().enumerate() {
            let (x, y, w, hh) = onglet_rect(i, modes.len());
            let x = x + decalage;
            let actif = *f == e.mode;
            let r = rect(x, y, w, hh);
            matiere::pave(r, 16, if actif { ACCENT } else { 0xffffff }, if actif { 230 } else { 36 });
            let nom = match f {
                Facteur::MotDePasse => "Mot de passe",
                Facteur::Pin => "PIN",
                Facteur::Schema => "Schéma",
            };
            centre_texte((x + w / 2) as usize, (y + 8) as usize, nom, TEXTE, 13.0, actif);
        }
    }
    centre_texte(cx, py + PLAQUE_H - 22, "Bouchaud OS", DISCRET, 11.0, false);

    if age < 350 {
        let rideau = 255 - (age * 255 / 350) as u32;
        voile(0x000D1117, (rideau.min(255) * 9 / 10) as u8);
    }
    let _ = h;
    crate::gui::widgets::draw_cursor(curseur.0, curseur.1);
    fb::present();
}

// --- Verification ------------------------------------------------------------

/// Presente la saisie au facteur courant. `true` : la session s'ouvre.
fn essaie(e: &mut Ecran) -> bool {
    let nom = &e.nom();
    let uid = e.uid();
    let maintenant = crate::kernel::timer::monotonic_ms();
    if let Err(restant) = essais_de(uid).peut_essayer(maintenant) {
        e.message = Some(alloc::format!("Réessayez dans {} s", restant.div_ceil(1000)));
        e.reinitialise_saisie();
        return false;
    }
    let ok = match e.mode {
        Facteur::MotDePasse | Facteur::Pin => {
            if e.saisie.is_empty() {
                return false;
            }
            if crate::fs::atelier::ferme() {
                match crate::fs::atelier::ouvre(&e.saisie) {
                    Ok(ouvert) => {
                        if ouvert { users::retient(nom, &e.saisie); }
                        ouvert
                    }
                    Err(raison) => {
                        crate::serial_println!("BOUCHAUD_SESSION_VOLUME erreur={}", raison);
                        e.message = Some(String::from("Le disque ne s'ouvre pas ; rien n'y a été changé"));
                        e.reinitialise_saisie();
                        return false;
                    }
                }
            } else {
                users::verifie_facteur(nom, e.mode, &e.saisie)
            }
        }
        Facteur::Schema => {
            if e.points.len() < verrou::SCHEMA_MIN {
                e.message = Some(String::from("Reliez au moins 4 points"));
                e.points.clear();
                return false;
            }
            let mut c = [0u8; verrou::SCHEMA_MAX];
            let n = verrou::schema_canonique(&e.points, &mut c);
            let texte = core::str::from_utf8(&c[..n]).unwrap_or("");
            users::verifie_facteur(nom, Facteur::Schema, texte)
        }
    };
    e.reinitialise_saisie();
    if ok {
        essais_de(uid).succes();
        crate::serial_println!("BOUCHAUD_SESSION_OUVERTE compte={} facteur={}", nom, e.mode.nom());
        users::ouvre_session(uid);
        return true;
    }
    let fin = crate::kernel::timer::monotonic_ms();
    let delai = essais_de(uid).echec(fin);
    let echecs = essais_de(uid).echecs();
    crate::serial_println!("BOUCHAUD_SESSION_ECHEC compte={} facteur={} echecs={} delai_ms={}", nom, e.mode.nom(), echecs, delai);
    e.secousse = 10;
    e.message = Some(if delai > 0 {
        alloc::format!("Incorrect. Réessayez dans {} s", delai.div_ceil(1000))
    } else {
        String::from("Incorrect")
    });
    false
}

// --- Boucle ------------------------------------------------------------------

/// Affiche l'ecran et ne rend la main qu'une fois la session ouverte.
pub fn demande(raison: Raison) {
    EN_COURS.store(true, Relaxed);
    tient(raison);
    EN_COURS.store(false, Relaxed);
}

/// L'ecran du mot de passe est affiche.
static EN_COURS: AtomicBool = AtomicBool::new(false);
pub fn en_cours() -> bool { EN_COURS.load(Relaxed) }

/// BOUCHAUD_BUREAU_RELEVE_V1 : une session protegee revient verrouillee.
pub fn apres_une_releve() {
    if en_cours() { demande(Raison::Verrouillage); } else { verrouille(Raison::Verrouillage); }
}

fn tient(raison: Raison) {
    let mut comptes_buf = [0u16; MAX_USERS];
    let mut n = users::comptes_proteges(&mut comptes_buf);
    // Le volume ferme suit le mot de passe de root, et n'attend personne d'autre.
    if crate::fs::atelier::ferme() { (comptes_buf[0], n) = (0, 1); }
    if n == 0 || fb::width() == 0 {
        return;
    }
    let comptes: Vec<u16> = comptes_buf[..n].to_vec();
    let courant = users::session().uid();
    let choisi = comptes.iter().position(|&u| u == courant).unwrap_or(0);
    let mut e = Ecran {
        comptes,
        choisi,
        mode: Facteur::MotDePasse,
        saisie: String::new(),
        points: Vec::new(),
        trace: false,
        message: None,
        secousse: 0,
        verifie: false,
        raison,
        depart_ms: crate::kernel::timer::monotonic_ms(),
    };
    e.mode = e.mode_initial();
    crate::serial_println!("BOUCHAUD_SESSION_ECRAN raison={} comptes={}", match raison {
        Raison::Demarrage => "demarrage",
        Raison::Verrouillage => "verrouillage",
        Raison::Inactivite => "inactivite",
        Raison::Veille => "veille",
    }, n);
    fb::enter();

    let mut gauche_avant = mouse::left_down();
    let mut dernier = (usize::MAX, usize::MAX);
    let mut sale = true;
    // Verrouillee pour inactivite, la session etait deja delaissee avant.
    let deja = if raison == Raison::Inactivite { users::identifiants::inactivite_s() as u64 * 1000 } else { 0 };
    let mut delaissee = e.depart_ms.saturating_sub(deja);
    loop {
        let maintenant = crate::kernel::timer::monotonic_ms();
        let (mx, my) = mouse::pos();
        let gauche = mouse::left_down();
        let (mxi, myi) = (mx as i32, my as i32);

        // Delai en cours : le message se met a jour seul, a la seconde.
        if let Err(restant) = essais_de(e.uid()).peut_essayer(maintenant) {
            let m = alloc::format!("Réessayez dans {} s", restant.div_ceil(1000));
            if e.message.as_deref() != Some(m.as_str()) {
                e.message = Some(m);
                sale = true;
            }
        } else if e.message.as_deref().map_or(false, |m| m.starts_with("Réessayez") || m.starts_with("Incorrect. ")) {
            e.message = None;
            sale = true;
        }

        // Clavier.
        while let Some(ev) = keyboard::try_key_event() {
            delaissee = maintenant;
            if !ev.appui {
                continue;
            }
            let delai_actif = essais_de(e.uid()).peut_essayer(maintenant).is_err();
            sale = true;
            e.message = if delai_actif { e.message.take() } else { None };
            match ev.logique {
                Key::Tab => {
                    let modes = e.modes();
                    if modes.len() > 1 {
                        let i = modes.iter().position(|f| *f == e.mode).unwrap_or(0);
                        e.mode = modes[(i + 1) % modes.len()];
                        e.reinitialise_saisie();
                    }
                }
                Key::Left | Key::Right if e.saisie.is_empty() && e.comptes.len() > 1 => {
                    let n = e.comptes.len();
                    e.choisi = if ev.logique == Key::Right { (e.choisi + 1) % n } else { (e.choisi + n - 1) % n };
                    e.mode = e.mode_initial();
                    e.reinitialise_saisie();
                }
                _ if delai_actif => {}
                Key::Enter => {
                    if matches!(e.mode, Facteur::MotDePasse | Facteur::Pin) {
                        e.verifie = true;
                        peint(&e, maintenant, (mx, my));
                        let ok = essaie(&mut e);
                        e.verifie = false;
                        if ok {
                            return;
                        }
                    }
                }
                Key::Backspace => {
                    if let Some(c) = e.saisie.pop() {
                        let _ = c;
                    }
                }
                Key::Char(c) if c >= 32 && c != 127 => {
                    let ch = c as char;
                    let admis = match e.mode {
                        Facteur::MotDePasse => e.saisie.chars().count() < 64,
                        Facteur::Pin => ch.is_ascii_digit() && e.saisie.chars().count() < verrou::PIN_MAX,
                        Facteur::Schema => false,
                    };
                    if admis {
                        e.saisie.push(ch);
                    }
                }
                _ => {}
            }
        }

        let delai_actif = essais_de(e.uid()).peut_essayer(maintenant).is_err();
        let front = gauche && !gauche_avant;
        let relache = !gauche && gauche_avant;

        // Souris : onglets, pave PIN, schema.
        if !delai_actif {
            if front {
                let modes = e.modes();
                for (i, f) in modes.iter().enumerate() {
                    if dans(mxi, myi, onglet_rect(i, modes.len())) && modes.len() > 1 {
                        e.mode = *f;
                        e.reinitialise_saisie();
                        e.message = None;
                        sale = true;
                    }
                }
                if e.mode == Facteur::Pin {
                    for i in 0..12 {
                        let (tx, ty) = centre_touche(i);
                        if (mxi - tx).pow(2) + (myi - ty).pow(2) > (TOUCHE as i32 / 2).pow(2) {
                            continue;
                        }
                        sale = true;
                        e.message = None;
                        match i {
                            9 => { e.saisie.pop(); }
                            11 => {
                                e.verifie = true;
                                peint(&e, maintenant, (mx, my));
                                let ok = essaie(&mut e);
                                e.verifie = false;
                                if ok {
                                    return;
                                }
                            }
                            _ => {
                                if e.saisie.chars().count() < verrou::PIN_MAX {
                                    e.saisie.push(if i == 10 { '0' } else { (b'1' + i as u8) as char });
                                }
                            }
                        }
                    }
                }
                if e.mode == Facteur::Schema {
                    e.points.clear();
                    e.trace = true;
                    sale = true;
                }
            }
            if e.mode == Facteur::Schema && e.trace && gauche {
                for i in 0..9usize {
                    let (x, y) = centre_point(i);
                    if (mxi - x).pow(2) + (myi - y).pow(2) <= RAYON_PRISE * RAYON_PRISE
                        && !e.points.contains(&(i as u8))
                        && e.points.len() < verrou::SCHEMA_MAX
                    {
                        e.points.push(i as u8);
                        sale = true;
                    }
                }
            }
            if e.mode == Facteur::Schema && e.trace && relache {
                e.trace = false;
                sale = true;
                if !e.points.is_empty() {
                    e.verifie = true;
                    peint(&e, maintenant, (mx, my));
                    let ok = essaie(&mut e);
                    e.verifie = false;
                    if ok {
                        return;
                    }
                }
            }
        }
        gauche_avant = gauche;

        if e.secousse > 0 {
            e.secousse -= 1;
            sale = true;
        }
        if maintenant.saturating_sub(e.depart_ms) < 380 || (mx, my) != dernier {
            sale = true;
        }
        // La premiere position n'est pas un mouvement.
        if gauche || ((mx, my) != dernier && dernier.0 != usize::MAX) { delaissee = maintenant; }
        dernier = (mx, my);
        // BOUCHAUD_VEILLE_V1 : verrouillee, la machine s'endort aussi.
        let seule = crate::gui::atelier::reglages::choix()
            .doit_dormir(maintenant.saturating_sub(delaissee), !crate::drivers::ac97::vide());
        if crate::gui::veille::demandee() || seule {
            e.reinitialise_saisie();
            if crate::gui::veille::sommeille() == "arret" { return; }
            delaissee = crate::kernel::timer::monotonic_ms();
            gauche_avant = mouse::left_down();
            sale = true;
            continue;
        }
        if sale {
            peint(&e, maintenant, (mx, my));
            sale = false;
        }
        crate::kernel::task::sleep_ticks(16);
    }
}

/// Au demarrage du bureau : relit les identifiants, puis demande la session si
/// un compte en protege une.
pub fn avant_le_bureau() {
    // Sur un systeme installe, un fil monte `/persist` : sans l'attendre, il n'y
    // aurait aucun mot de passe a demander, et la session s'ouvrirait.
    let fin = crate::kernel::timer::monotonic_ms() + PATIENCE_MS;
    while !comptes_lisibles() && crate::kernel::timer::monotonic_ms() < fin { crate::kernel::task::sleep_ticks(4); }
    A_RATTRAPER.store(!comptes_lisibles(), Relaxed);
    ouvre_ou_demande();
}

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
const PATIENCE_MS: u64 = 15_000;
static A_RATTRAPER: AtomicBool = AtomicBool::new(false);

fn comptes_lisibles() -> bool { !crate::platform::pc::installation::montage_en_cours() || crate::fs::atelier::connu() }

/// Le disque a repondu apres l'arrivee du bureau : le mot de passe se demande
/// maintenant. Vrai : l'ecran est a repeindre.
pub fn rattrape() -> bool {
    if !A_RATTRAPER.load(Relaxed) || !comptes_lisibles() { return false; }
    A_RATTRAPER.store(false, Relaxed);
    ouvre_ou_demande();
    true
}

fn ouvre_ou_demande() {
    match users::identifiants::charge() {
        Ok(n) => crate::serial_println!("BOUCHAUD_SESSION_IDENTIFIANTS restaures={}", n),
        Err(e) => crate::serial_println!("BOUCHAUD_SESSION_IDENTIFIANTS erreur={}", e),
    }
    if users::une_session_est_protegee() || crate::fs::atelier::ferme() {
        demande(Raison::Demarrage);
    } else {
        crate::gui::accueil::a_lever();
    }
}

/// Verrouille maintenant. `false` si la session n'est protegee par aucun facteur
/// (on ne verrouille pas une session qu'on ne saurait pas rouvrir).
pub fn verrouille(raison: Raison) -> bool {
    if users::facteurs_disponibles(&users::session().username()) == 0 {
        return false;
    }
    demande(raison);
    true
}
