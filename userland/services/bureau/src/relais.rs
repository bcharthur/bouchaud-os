// SPDX-License-Identifier: MIT OR Apache-2.0
//! Les modules de `src/gui` que le noyau garde : questions, mot de passe, avis,
//! installations. Le bureau leur passe le pointeur et le clavier, et leur demande de se
//! dessiner ; leurs regles et leurs reponses ne sortent pas du noyau.

use alloc::{string::String, vec::Vec};

use crate::appel::{self, Cadre, Clip, Demandes, Touche};

fn clip() -> Clip { let (x0, y0, x1, y1) = crate::drivers::gfx::clip_rect(); Clip { x0, y0, x1, y1 } }

/// Ce qu'on demande au bureau, garde jusqu'a ce que chaque interesse le prenne. Un
/// appel par tour suffit : le noyau reveille le bureau a chaque demande.
static ATTENTE: std::sync::Mutex<(u64, Option<Demandes>)> = std::sync::Mutex::new((0, None));
fn demande<R>(prends: impl FnOnce(&mut Demandes) -> R) -> R {
    let t = crate::kernel::timer::monotonic_ms();
    let mut a = ATTENTE.lock().unwrap_or_else(|e| e.into_inner());
    if a.1.is_none() || t != a.0 {
        a.0 = t;
        let n = appel::demandes();
        let d = a.1.get_or_insert_with(Demandes::default);
        macro_rules! garde { ($($c:ident),*) => { $(if n.$c.is_some() { d.$c = n.$c; })* } }
        garde!(application, par_nom, fermeture, dossier, notes, native, document, connexion);
        d.reglages.extend(n.reglages);
    }
    prends(a.1.get_or_insert_with(Demandes::default))
}
pub fn a_ouvrir() -> Option<String> { demande(|d| d.document.take()) }
pub fn application_par_nom() -> Option<usize> { demande(|d| d.par_nom.take()) }
pub fn fermeture() -> Option<String> { demande(|d| d.fermeture.take()) }
pub fn dossier() -> Option<String> { demande(|d| d.dossier.take()) }
pub fn reglages() -> Vec<(crate::gui::reglage_demande::Reglage, &'static str)> {
    demande(|d| core::mem::take(&mut d.reglages)).into_iter()
        .map(|(r, annule)| (r, if annule { crate::kernel::historique::ANNULATION } else { crate::gui::reglage_demande::DEMANDE })).collect()
}

pub mod reglages_disque {
    use alloc::string::String;
    pub fn lus() -> Option<String> { crate::appel::reglages_lus() }
    pub fn ecrits(t: &str) -> bool { crate::appel::reglages_ecrits(t.into()) }
}

pub mod mesures_sortie {
    pub fn journal(n: u64, periode: u64, p95: u64, pertes: u64) { crate::appel::trames_mesurees(n, periode, p95, pertes) }
    pub mod reference { pub fn note(ns: u64, manques: u64) { crate::appel::trame_mesuree(ns, manques) } }
}

/// Ce que le noyau publie du bureau.
pub fn vu() -> appel::Vu {
    use crate::gui::{composition, frame_clock, reveil, window_manager};
    let f = frame_clock::snapshot();
    let (n, paliers) = composition::presentation_stats();
    appel::Vu { actif: f.active, ips_x10: f.fps_x10, utiles: f.frames_useful, ecart_max_ms: f.useful_gap_max_ms, depuis_ms: f.since_useful_ms,
        presentations: (n, paliers), compose_gpu: String::from(composition::presentation_backend()),
        tours: reveil::tours(), entrees: reveil::entrees(), trames: reveil::trames_composees(), inactif_ms: window_manager::inactif_depuis_ms() }
}

pub mod apps {
    use alloc::string::String;
    pub(crate) fn prends_demande_notes() -> Option<String> { super::demande(|d| d.notes.take()) }
    pub(crate) fn prends_demande_native() -> Option<String> { super::demande(|d| d.native.take()) }
    pub(crate) use crate::emprunts::rendu::{draw_app, geste};
}

pub mod question {
    use super::*;
    use crate::gui::protocole::Rect;
    static VUE: crate::raccords::Relu<(bool, Cadre)> = crate::raccords::Relu::neuf();
    pub fn visible() -> bool { VUE.lit(4, appel::question_vue).0 }
    pub fn zone() -> Cadre { VUE.lit(4, appel::question_vue).1 }
    pub fn avance(_: u64) -> (bool, Option<u64>) { VUE.oublie(); appel::question_avance() }
    /// Le noyau sait ou, et quand.
    pub fn clic(_: i32, _: i32, _: u64) -> bool { VUE.oublie(); appel::question_clic() }
    pub fn souris(x: i32, y: i32, crans: i32) -> (bool, bool) { appel::question_souris(x, y, crans) }
    pub fn touche(e: &crate::drivers::keyboard::KeyEvent, _: u64) -> Option<bool> { VUE.oublie(); appel::question_touche(Touche::de(*e)) }
    pub fn dessine() { appel::question_dessine(clip()) }
}

pub mod notifications {
    use super::*;
    pub use crate::gui::atelier::notification::{Cible, Icone};
    pub fn pose(i: Icone, titre: &str, detail: &str, cible: Cible) { appel::bulle_pose(i, titre.into(), detail.into(), cible) }
    pub fn avance(t: u64) -> (bool, Option<u64>) { appel::bulles_avance(t) }
    pub fn visible() -> bool { appel::bulles_vue(-1, -1).0 }
    pub fn zone() -> Cadre { appel::bulles_vue(-1, -1).1 }
    pub fn sous(x: i32, y: i32) -> bool { appel::bulles_vue(x, y).2 }
    pub fn clic(x: i32, y: i32, t: u64) -> Option<Cible> { appel::bulles_clic(x, y, t) }
    pub fn dessine(t: u64) { appel::bulles_dessine(clip(), t) }
    pub fn annonce_usb<T>(_c: &T) {}
}

pub mod choix {
    pub fn regle_actif(pid: u32) {
        static DIT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(u32::MAX);
        if DIT.swap(pid, core::sync::atomic::Ordering::Relaxed) != pid { crate::appel::choisit_actif(pid) }
    }
}

pub mod installation {
    pub use crate::appel::Ouverture;
    pub fn ouverture(chemin: &str) -> Ouverture { crate::appel::ouverture_native(chemin.into()) }
    pub fn ouverture_ratee(chemin: &str, raison: &str) { crate::appel::ouverture_ratee(chemin.into(), raison.into()) }
}

pub mod verrou {
    use crate::appel;
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Raison { Demarrage, Verrouillage, Inactivite, Veille }
    pub fn verrouille(raison: Raison) -> bool { appel::verrouille(raison == Raison::Inactivite, super::veille::retenus()) }
    /// Demande avec `users::verrou::doit_verrouiller`, en un seul appel.
    pub fn rattrape() -> bool { false }
    use alloc::vec::Vec;
    pub mod protege {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Demande { MotDePasse, Chiffrer, Retirer, Deplacer }
        pub fn montre(d: Demande) { crate::appel::protege(d) }
    }
}

pub mod veille {
    use crate::appel;
    pub fn demande() { appel::veille_demande() }
    pub fn demandee() -> bool { appel::veille_demandee() }
    static CLIENTS: std::sync::Mutex<alloc::vec::Vec<u32>> = std::sync::Mutex::new(alloc::vec::Vec::new());
    pub fn retient(c: alloc::vec::Vec<u32>) { *CLIENTS.lock().unwrap() = c }
    pub fn retenus() -> alloc::vec::Vec<u32> { CLIENTS.lock().unwrap().clone() }
    pub fn dort(c: alloc::vec::Vec<u32>) { appel::veille_dort(c) }
}

pub mod power_screen {
    use crate::appel;
    pub fn ecran_demande() -> bool { appel::arret_ecran() }
    pub fn cede() -> ! {
        appel::arret_cede();
        loop { std::thread::sleep(core::time::Duration::from_secs(60)) }
    }
    pub fn begin() { appel::arret_commence() }
    pub fn bureau_peint(oui: bool) { appel::arret_bureau_peint(oui) }
}

pub mod connexion {
    use alloc::string::String;
    pub const FONDS: &str = "Fonds d'écran";
    pub fn prend() -> Option<(String, String)> { super::demande(|d| d.connexion.take()) }
}

pub mod bibliotheque {
    use crate::appel;
    use alloc::{string::String, vec::Vec};
    use core::sync::atomic::{AtomicPtr, Ordering::*};
    pub use crate::appel::Installee;
    pub const CHEMIN_BIBLIOTHEQUE: &str = "/bin/bibliotheque-gui";
    pub const NATIVE: &str = ".bo";
    static LISTE: AtomicPtr<Vec<Installee>> = AtomicPtr::new(core::ptr::null_mut());
    /// Une liste relue remplace la precedente, qui reste lisible (`&'static`) : ce sont
    /// quelques kilo-octets, a l'ouverture du lanceur.
    pub fn liste() -> &'static [Installee] { unsafe { LISTE.load(Acquire).as_ref() }.map_or(&[], |v| v.as_slice()) }
    pub fn rafraichit() { LISTE.store(Box::leak(Box::new(appel::bibliotheque())), Release) }
    pub fn connait(exec: &str) { if exec.ends_with(NATIVE) && !liste().iter().any(|a| a.exec == exec) { rafraichit() } }
    pub fn programme(exec: &str) -> Option<String> { appel::programme(exec.into()) }
    pub fn image(exec: &str) -> &str {
        if exec.ends_with(NATIVE) { return exec; }
        liste().iter().find(|a| a.exec == exec).map_or("", |a| &a.image)
    }
    pub fn nom_natif(chemin: &str) -> &str { let nom = chemin.rsplit('/').next().unwrap_or(chemin); nom.strip_suffix(NATIVE).unwrap_or(nom) }
    pub fn prend_demande() -> Option<(String, String, String)> { super::demande(|d| d.application.take()) }
}

/// BOUCHAUD_BUREAU_RELEVE_V1 : un bureau qui repart retrouve les applications, que le
/// noyau a gardees ouvertes.
pub mod reprise {
    use alloc::{boxed::Box, string::String, vec::Vec};
    use crate::appel;
    use crate::gui::client::{Client, CHEMIN_NAVIGATEUR};
    use crate::gui::window::{App, Win};
    use crate::gui::windowing::WindowFlags;

    pub fn confie<A, B, C>(_f: &mut A, _w: &mut B, _b: &mut C) {}

    pub fn prends() -> Option<(Vec<Win>, String)> {
        let (gardees, cause) = appel::clients_ouverts();
        if cause.is_empty() { return None; }
        let mut wins = Vec::new();
        for g in gardees {
            // La barre, les widgets et le fond repartent avec le bureau.
            let Some(p) = g.place else {
                appel::client_termine(g.fiche.pid);
                appel::client_oublie(g.fiche.pid);
                continue;
            };
            let Ok(client) = Client::de(g.fiche, &g.chemin, &p.titre) else { continue };
            let client = Box::new(client);
            let app = match g.chemin.as_str() {
                CHEMIN_NAVIGATEUR => App::Navigateur { client },
                "/doom" => App::Doom { client },
                _ => App::Application { client },
            };
            let mut w = Win::new(p.titre, p.x, p.y, p.l, p.h, WindowFlags::STANDARD, app);
            w.min = p.reduite;
            wins.push(w);
        }
        Some((wins, cause))
    }
}
