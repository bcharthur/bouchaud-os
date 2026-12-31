//! Reglages Atelier tenus par le bureau (BOUCHAUD_ATELIER_REGLAGES_V1).
//!
//! Un reglage n'existe ici que s'il commande quelque chose de reel. Il se lit
//! au demarrage depuis l'environnement exporte du shell, et se change depuis le
//! centre de controle.
//!
//! * `BO_ATELIER_DIAGNOSTIC=1` : le compteur de trames reste dans la barre du
//!   haut. Par defaut il n'y est pas -- la barre montre l'etat du systeme, pas
//!   ses mesures ; le compteur reste ecrit dans chaque ligne du journal
//!   (`[FPS:...]`) et lisible dans Insights.
//! * `BO_ATELIER_PERF_TRAME=1` : une ligne `BOUCHAUD_PERF_TRAME` par trame
//!   composee (duree, part des fenetres, presentation, E/S). Pour les bancs :
//!   p50/p95/p99 PAR PHASE d'un scenario, que les agregats de 64 trames
//!   melangent. Desactive par defaut (une ligne serie par trame a un cout).
//! * `BO_ATELIER_ANIMATIONS=normales|reduites|aucune` : le mouvement des
//!   fenetres (`atelier::animations::Mode`). « reduites » garde le fondu et
//!   retire tout deplacement ; « aucune » ne lance rien.
//! * `BO_ATELIER_THEME=clair|sombre` : l'apparence d'Atelier 2
//!   (`atelier::theme`). Sombre par defaut ; se change dans le centre.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use super::animations::Mode;
use super::theme::Apparence;

static DIAGNOSTIC: AtomicBool = AtomicBool::new(false);
static PERF_TRAME: AtomicBool = AtomicBool::new(false);
static ANIMATIONS: AtomicU8 = AtomicU8::new(0);
/// BOUCHAUD_ATELIER2_THEME_V1 : 0 claire, 1 sombre.
static THEME: AtomicU8 = AtomicU8::new(1);
/// BOUCHAUD_ATELIER2_REGLAGES_V1 : attenuation de la sortie RGB par le
/// bloc couleur du DCN ou, a defaut, par le compositeur.
static LUMINOSITE_DCN: AtomicBool = AtomicBool::new(false);
static LUMINOSITE: AtomicU8 = AtomicU8::new(100);

/// Luminosite courante, 20..=100.
pub fn luminosite() -> u8 {
    LUMINOSITE.load(Ordering::Relaxed)
}

/// Regle la luminosite ; rend `true` si elle a change.
pub fn regle_luminosite(v: u8) -> bool {
    let v = v.clamp(20, 100);
    if LUMINOSITE.swap(v, Ordering::Relaxed) == v {
        return false;
    }
    let materiel = crate::drivers::dcn_couleur::applique(v);
    LUMINOSITE_DCN.store(materiel, Ordering::Relaxed);
    #[cfg(bureau_ring3)]
    miroir();
    crate::serial_println!("BOUCHAUD_ATELIER_REGLAGE luminosite={} materiel={}", v, materiel);
    true
}

/// Opacite (0..=255) du voile noir pour la luminosite courante.
pub fn opacite_voile() -> u8 {
    if LUMINOSITE_DCN.load(Ordering::Relaxed) { return 0; }
    ((100 - luminosite() as u32) * 255 / 100) as u8
}

/// L'apparence courante.
pub fn apparence() -> Apparence {
    if THEME.load(Ordering::Relaxed) == 1 { Apparence::Sombre } else { Apparence::Claire }
}

/// Les palettes claire et sombre, a l'accent du fond d'ecran.
static PALETTES: crate::kernel::sync::SpinLock<[super::theme::Palette; 2]> =
    crate::kernel::sync::SpinLock::new([super::theme::CLAIRE, super::theme::SOMBRE]);
static ACCENT: AtomicU32 = AtomicU32::new(0);

/// La palette de l'apparence courante : ce que lisent tous les peintres du
/// chrome.
pub fn palette() -> super::theme::Palette {
    PALETTES.lock()[THEME.load(Ordering::Relaxed) as usize & 1]
}

/// Le fond d'ecran a change de couleur (`None` : il est gris). Rend `true` si
/// le chrome est a repeindre.
pub fn regle_accent(accent: Option<super::couleur::Couleur>) -> bool {
    let code = accent.map_or(0, |a| a.code() | 1 << 24);
    if ACCENT.swap(code, Ordering::Relaxed) == code || choix().accent.is_some() { return false; }
    refait_palettes();
    true
}

/// Le noyau publie les reglages (`/proc/bouchaud/apparence`) et dessine le mot de passe :
/// il suit les choix que le bureau applique.
#[cfg(bureau_ring3)]
fn miroir() {
    crate::appel::reglages_miroir(personnalisation(), ACCENT.load(Ordering::Relaxed), luminosite());
}

/// Ce que `/bin/bureau` vient d'appliquer.
#[cfg(not(bureau_ring3))]
pub fn suit(texte: &str, accent: u32, luminosite: u8) {
    ACCENT.store(accent, Ordering::Relaxed);
    LUMINOSITE.store(luminosite.clamp(20, 100), Ordering::Relaxed);
    pose_tous(texte);
}

/// Les deux palettes, d'apres le fond et les choix de la personne.
fn refait_palettes() {
    let c = choix();
    let code = c.accent.map_or(ACCENT.load(Ordering::Relaxed), |a| a | 1 << 24);
    let corps = c.verre as f32 / 100.0;
    let neuves = if code != 0 {
        let a = super::couleur::vive(super::couleur::Couleur::de(code & 0xffffff));
        [super::couleur::palette(Apparence::Claire, a, corps), super::couleur::palette(Apparence::Sombre, a, corps)]
    } else {
        // Un fond gris garde ses couleurs ; le corps du verre suit le choix.
        let teinte = |p: super::theme::Palette| {
            let ecart = c.verre as i32 - super::personnalisation::ORIGINE.verre as i32;
            let v = |o: u8| (o as i32 + ecart * 255 / 100).clamp(40, 247) as u8;
            super::theme::Palette { verre_dock: v(p.verre_dock), verre_panneau: v(p.verre_panneau), ..p }
        };
        [teinte(super::theme::CLAIRE), teinte(super::theme::SOMBRE)]
    };
    let neuves = if c.contraste {
        [super::theme::renforcee(neuves[0], Apparence::Claire), super::theme::renforcee(neuves[1], Apparence::Sombre)]
    } else { neuves };
    *PALETTES.lock() = neuves;
    #[cfg(bureau_ring3)]
    miroir();
    crate::serial_println!("BOUCHAUD_ATELIER_ACCENT fond={:06x} clair={:06x} sombre={:06x}",
        code & 0xffffff, neuves[0].accent, neuves[1].accent);
}

// BOUCHAUD_PERSONNALISATION_V1
//
// Les choix de la personne : appliques ici, gardes dans son espace durable et
// publies aux applications. Le format et les bornes sont dans
// `personnalisation`.

static CHOIX: crate::kernel::sync::SpinLock<super::personnalisation::Choix> =
    crate::kernel::sync::SpinLock::new(super::personnalisation::ORIGINE);
/// Date (ms) a laquelle ecrire les choix ; 0 : rien a ecrire.
static A_ECRIRE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static RELUS: AtomicBool = AtomicBool::new(false);

pub fn choix() -> super::personnalisation::Choix { *CHOIX.lock() }

/// L'apparence, le mouvement et les choix, une ligne chacun.
pub fn personnalisation() -> alloc::string::String {
    alloc::format!("sombre={}\nanimations={}\n{}", (apparence() == Apparence::Sombre) as u8, code(animations()),
        choix().texte())
}

/// Ce que lit l'application Personnalisation : les choix, puis les applications
/// qu'elle peut mettre dans la barre.
pub fn personnalisation_publiee() -> alloc::vec::Vec<u8> {
    let mut t = personnalisation();
    for (nom, kind) in crate::gui::window::MENU.iter().filter(|e| e.1 < 64) {
        t.push_str(&alloc::format!("app={}:{}\n", kind, nom));
    }
    t.into_bytes()
}

fn pose(cle: &str, valeur: &str) -> bool {
    match (cle, valeur) {
        ("sombre", "0" | "1") => THEME.store((valeur == "1") as u8, Ordering::Relaxed),
        ("animations", "0" | "1" | "2") => ANIMATIONS.store(valeur.as_bytes()[0] - b'0', Ordering::Relaxed),
        _ => return CHOIX.lock().regle(cle, valeur),
    }
    true
}

fn applique_choix() {
    let c = choix();
    super::animations::ALLURE.store(c.allure(), Ordering::Relaxed);
    super::animations::SOUPLE.store(c.souple, Ordering::Relaxed);
    super::loupe::regle(c.zoom);
    refait_palettes();
}

/// Ecrire les choix une seconde apres le dernier : un curseur tire en change
/// cent d'affilee.
/// Prend les reglages d'un texte « cle=valeur ». Rend le nombre de lignes comprises.
pub fn pose_tous(texte: &str) -> usize {
    let lues = texte.lines().filter_map(|l| l.split_once('=')).filter(|(c, v)| pose(c, v)).count();
    applique_choix();
    lues
}

fn retiens() {
    #[cfg(bureau_ring3)]
    miroir();
    A_ECRIRE.store(crate::kernel::timer::monotonic_ms() + 1_000, Ordering::Relaxed);
}

/// Une demande « cle=valeur » de l'application Personnalisation. Vrai : tout
/// l'ecran est a repeindre.
pub fn personnalise(demande: &str) -> bool {
    let fait = if demande == "origine=1" {
        *CHOIX.lock() = super::personnalisation::ORIGINE;
        ANIMATIONS.store(0, Ordering::Relaxed);
        true
    } else {
        demande.split_once('=').is_some_and(|(cle, valeur)| pose(cle, valeur))
    };
    crate::serial_println!("BOUCHAUD_PERSONNALISATION {} ok={}", demande.escape_debug(), fait as u8);
    if fait { applique_choix(); retiens(); }
    fait
}

/// A chaque tour du bureau : relit les choix des que l'espace durable est la,
/// puis ecrit ceux qui ont change. Vrai : tout l'ecran est a repeindre.
pub fn tour_choix(maintenant_ms: u64) -> bool {
    let quand = A_ECRIRE.load(Ordering::Relaxed);
    let a_lire = !RELUS.load(Ordering::Relaxed);
    if !(a_lire || quand != 0 && maintenant_ms >= quand) || !crate::fs::atelier::pret() { return false; }
    if a_lire {
        RELUS.store(true, Ordering::Relaxed);
        let Some(texte) = crate::gui::reglages_disque::lus() else { return false };
        let avant = personnalisation();
        let lues = pose_tous(&texte);
        crate::serial_println!("BOUCHAUD_PERSONNALISATION relue lignes={}", lues);
        return avant != personnalisation();
    }
    A_ECRIRE.store(0, Ordering::Relaxed);
    let ecrit = crate::gui::reglages_disque::ecrits(&personnalisation());
    crate::serial_println!("BOUCHAUD_PERSONNALISATION gardee={}", ecrit as u8);
    false
}

/// L'accent tire du fond, ou `None`.
pub fn accent() -> Option<super::couleur::Couleur> {
    match ACCENT.load(Ordering::Relaxed) { 0 => None, c => Some(super::couleur::Couleur::de(c)) }
}

/// Ce que lisent les applications ring 3 (`composants.h::at_debut`) : l'apparence,
/// puis les couleurs dans l'ordre de `struct at_palette`.
pub fn publie() -> alloc::vec::Vec<u8> {
    let p = palette();
    let claire = apparence() == Apparence::Claire;
    let (carte, succes, alerte, violet, cyan) = if claire { (p.lateral, 0x16a34a, 0xb45309, 0x8944ab, 0x0071a4) }
        else { (p.lateral, 0x4ade80, 0xfbbf24, 0xbf5af2, 0x64d2ff) };
    let mut t = alloc::string::String::from(if claire { "claire\n" } else { "sombre\n" });
    for c in [p.encre, p.encre_douce, p.encre_tenue, p.contenu, p.lateral, p.champ, carte, p.survol, p.accent,
        p.danger, succes, alerte, violet, cyan, p.sur_accent] {
        t.push_str(&alloc::format!("{:06x}\n", c));
    }
    t.into_bytes()
}

/// Change l'apparence ; rend `true` si elle a change (tout l'ecran est alors
/// a recomposer, fond compris).
pub fn regle_apparence(a: Apparence) -> bool {
    let code = if a == Apparence::Sombre { 1 } else { 0 };
    if THEME.swap(code, Ordering::Relaxed) == code {
        return false;
    }
    crate::serial_println!("BOUCHAUD_ATELIER_REGLAGE theme={}",
        if code == 1 { "sombre" } else { "clair" });
    retiens();
    true
}

const fn code(mode: Mode) -> u8 {
    match mode {
        Mode::Normal => 0,
        Mode::Reduit => 1,
        Mode::Aucun => 2,
    }
}

/// Le mode de mouvement courant.
pub fn animations() -> Mode {
    match ANIMATIONS.load(Ordering::Relaxed) {
        1 => Mode::Reduit,
        2 => Mode::Aucun,
        _ => Mode::Normal,
    }
}

/// Change le mode de mouvement.
pub fn regle_animations(mode: Mode) {
    if animations() != mode {
        ANIMATIONS.store(code(mode), Ordering::Relaxed);
        retiens();
        crate::serial_println!("BOUCHAUD_ATELIER_REGLAGE animations={:?}", mode);
    }
}

/// Lit les reglages exportes. Appele une fois, au demarrage du bureau.
pub fn charge() {
    for entree in crate::shell::exported().iter() {
        if let Some(v) = entree.strip_prefix("BO_ATELIER_DIAGNOSTIC=") {
            DIAGNOSTIC.store(matches!(v.trim(), "1" | "oui" | "on"), Ordering::Relaxed);
        }
        if let Some(v) = entree.strip_prefix("BO_ATELIER_PERF_TRAME=") {
            PERF_TRAME.store(matches!(v.trim(), "1" | "oui" | "on"), Ordering::Relaxed);
        }
        if let Some(v) = entree.strip_prefix("BO_ATELIER_ANIMATIONS=") {
            let mode = match v.trim() {
                "reduites" | "reduit" => Mode::Reduit,
                "aucune" | "0" | "non" => Mode::Aucun,
                _ => Mode::Normal,
            };
            ANIMATIONS.store(code(mode), Ordering::Relaxed);
        }
        if let Some(v) = entree.strip_prefix("BO_ATELIER_THEME=") {
            let sombre = matches!(v.trim(), "sombre" | "dark" | "nuit");
            THEME.store(sombre as u8, Ordering::Relaxed);
        }
    }
}

/// Une ligne de mesure par trame ? (`BO_ATELIER_PERF_TRAME=1`)
pub fn perf_trame() -> bool {
    PERF_TRAME.load(Ordering::Relaxed)
}

/// Le mode diagnostic est-il actif ?
pub fn diagnostic() -> bool {
    DIAGNOSTIC.load(Ordering::Relaxed)
}

/// Bascule le mode diagnostic ; rend le nouvel etat.
pub fn bascule_diagnostic() -> bool {
    let nouveau = !diagnostic();
    DIAGNOSTIC.store(nouveau, Ordering::Relaxed);
    crate::serial_println!("BOUCHAUD_ATELIER_REGLAGE diagnostic={}", nouveau as u8);
    nouveau
}
