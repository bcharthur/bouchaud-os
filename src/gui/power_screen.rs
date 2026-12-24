//! UI owned by the WM during voluntary shutdown; never by a concurrent painter.
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use crate::gui::{accueil, framebuffer as fb};
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Ou en est la jauge, en milliemes : elle n'avance que dans un sens.
static JAUGE: AtomicU32 = AtomicU32::new(0);
/// Phases annoncees par `kernel::power` et `kernel::fermeture`.
const PHASES: u32 = 7;

// BOUCHAUD_ARRET_UN_SEUL_PEINTRE_V1
//
// Un arret demande a distance, par le terminal ou par une mise a jour part
// d'un autre fil que le bureau : celui-ci continuait de peindre son fond anime
// par-dessus la marque et la jauge (video du 24 decembre 2026). Le bureau rend
// donc l'ecran avant la premiere image de l'arret.

/// Le fil du bureau pendant sa boucle ; 0 quand aucun bureau ne peint.
static BUREAU: AtomicUsize = AtomicUsize::new(0);
static CEDE: AtomicBool = AtomicBool::new(false);
/// Une trame normale en prend moins de vingt ; au-dela, l'arret passe devant.
const ATTENTE_BUREAU_MS: u64 = 1_000;

fn fil_courant() -> usize {
    crate::kernel::task::try_current().map_or(0, |t| t as *const _ as usize)
}

/// Le bureau commence (ou cesse) de peindre.
pub fn bureau_peint(oui: bool) {
    BUREAU.store(if oui { fil_courant() } else { 0 }, Ordering::Release);
}

/// En tete de boucle du bureau : un autre fil veut-il l'ecran pour l'arret ?
pub fn ecran_demande() -> bool { ACTIVE.load(Ordering::Acquire) }

/// Le bureau ne peint plus jamais. Il ne tient aucun verrou ici.
pub fn cede() -> ! {
    CEDE.store(true, Ordering::Release);
    loop {
        crate::kernel::task::note_wm_heartbeat();
        crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(100).max(1));
    }
}

fn attend_le_bureau() {
    let bureau = BUREAU.load(Ordering::Acquire);
    let moi = fil_courant();
    if bureau == 0 || moi == 0 || moi == bureau { return; }
    let debut = crate::kernel::timer::monotonic_ms();
    while !CEDE.load(Ordering::Acquire) && BUREAU.load(Ordering::Acquire) != 0
        && crate::kernel::timer::monotonic_ms().saturating_sub(debut) < ATTENTE_BUREAU_MS
    {
        crate::kernel::sync::reveil::INTERFACE.signale(crate::kernel::sync::reveil::Source::Explicite);
        crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(4).max(1));
    }
    crate::serial_println!("BOUCHAUD_ARRET_ECRAN cede={} attente_ms={}",
        CEDE.load(Ordering::Acquire) as u8, crate::kernel::timer::monotonic_ms().saturating_sub(debut));
}

/// L'ecran d'arret, si un bureau est affiche : sans lui, rien a remplacer.
pub fn begin_si_bureau() {
    if BUREAU.load(Ordering::Acquire) != 0 { begin(); }
}

pub fn begin() {
    if ACTIVE.swap(true, Ordering::AcqRel) { return; }
    attend_le_bureau();
    JAUGE.store(0, Ordering::Release);
    crate::drivers::dcn_curseur::cache();
    accueil::depart();
    progress("Fermeture des services", 1);
}
pub fn progress(label: &str, phase: usize) {
    if !ACTIVE.load(Ordering::Acquire) { return; }
    let cible = phase as u32 * 1000 / PHASES;
    let avant = JAUGE.fetch_max(cible, Ordering::AcqRel);
    accueil::etape(label, avant, cible.max(avant));
}
pub fn finish(ok: bool) {
    progress(if ok { "Tout est enregistré" } else { "Sauvegarde incomplète" }, PHASES as usize);
    if !ACTIVE.load(Ordering::Acquire) { return; }
    if ok {
        accueil::noir();
    } else if crate::kernel::task::try_current().is_some() {
        // An error must remain readable before power is removed.
        crate::kernel::task::sleep_ticks(2_000);
    }
}

// ===========================================================================
// BOUCHAUD_ECHEC_QUI_SE_LIT_V1 : « consulter les logs » etait un piege
// ===========================================================================
//
// L'ecran disait « Sauvegarde incomplete : consulter les logs ». Or les logs
// en question sont EXACTEMENT ceux qui viennent de ne pas etre sauves. Le
// message renvoyait donc l'utilisateur vers le fichier dont il annoncait
// l'absence, et la machine s'eteignait sur cette phrase.
//
// Ce qui manquait n'etait pas un fichier, c'etait la raison. Elle tient en
// quelques lignes, elle est connue au moment ou l'on echoue, et l'ecran est
// le SEUL endroit qui reste quand le support ne repond plus. Elle s'affiche
// donc la : la couche, l'etape, l'etat du support, le dernier enregistrement
// reellement pose et depuis quand plus rien ne passe.

/// Affiche le detail d'un echec de sauvegarde. Les lignes sont deja formatees
/// par l'appelant, qui seul connait les compteurs de sa couche.
pub fn detail_echec(titre: &str, lignes: &[&str]) {
    if !ACTIVE.load(Ordering::Acquire) { return; }
    let largeur = fb::width();
    let hauteur = fb::height();
    let x = largeur.saturating_sub(820) / 2;
    let mut y = hauteur / 2 + 116;
    // Tout ce qui suit doit tenir a l'ecran : une ligne peinte hors du cadre
    // est une ligne perdue, et c'est celle qu'on cherchait.
    let fin = hauteur.saturating_sub(24);
    if y + 24 >= fin { return; }
    fb::reset_clip();
    accueil::efface(x, y, 820.min(largeur.saturating_sub(x)), fin.saturating_sub(y));
    fb::draw_text_prop(x, y, titre, 0xf2555a, 17.0, true);
    y += 30;
    for ligne in lignes {
        if y + 20 >= fin { break; }
        fb::draw_text_prop(x, y, ligne, 0xb4b4ba, 14.0, false);
        y += 20;
    }
    fb::present();
}
