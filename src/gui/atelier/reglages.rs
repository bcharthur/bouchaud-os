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

use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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

/// La palette de l'apparence courante : ce que lisent tous les peintres du
/// chrome.
/// Les encres de la barre du haut. Elle n'est presque que du verre : c'est le
/// fond d'ecran, sombre dans les deux apparences, qui decide de la lisibilite.
pub fn palette_barre() -> &'static super::theme::Palette {
    &super::theme::SOMBRE
}

pub fn palette() -> &'static super::theme::Palette {
    super::theme::de(apparence())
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
