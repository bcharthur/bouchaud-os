//! La veille (BOUCHAUD_VEILLE_V1).
//!
//! Les applications sont gelees la ou elles en sont, le son se tait, l'image
//! devient noire puis la sortie video s'eteint : l'ecran passe en veille de
//! lui-meme. La memoire reste alimentee et les services du systeme continuent ;
//! rien n'est ecrit, rien n'est ferme.
//!
//! Une touche ou un clic reveille, et le capot d'un portable quand on l'ouvre. Bouger la souris ne suffit pas : une table
//! heurtee ne doit pas rallumer la piece. L'appui qui reveille n'est transmis a
//! personne, et une session protegee est redemandee avant de montrer le bureau.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::drivers::{dcn_mode, keyboard};
use crate::gui::{framebuffer as fb, mouse};
use crate::kernel::sync::reveil::INTERFACE;
use crate::kernel::{sync::SpinLock, task, timer};

static DEMANDE: AtomicBool = AtomicBool::new(false);

/// Le bureau s'endormira a son prochain tour, une fois ses menus refermes.
pub fn demande() {
    DEMANDE.store(true, Ordering::Release);
}
pub fn demandee() -> bool {
    DEMANDE.swap(false, Ordering::AcqRel)
}

fn image_noire() {
    let (w, h) = (fb::width(), fb::height());
    fb::fill_rect(0, 0, w, h, 0);
    fb::present();
}

/// Vide le clavier. `true` : une touche a ete enfoncee.
fn touche_enfoncee() -> bool {
    let mut appui = false;
    while let Some(e) = keyboard::try_key_event() {
        appui |= e.appui;
    }
    appui
}

/// Dort, puis redemande la session si elle est protegee. `clients` : les
/// applications ouvertes sur le bureau.
pub fn dort(clients: Vec<u32>) {
    retient(clients);
    if sommeille() != "arret" {
        crate::gui::verrou::verrouille(crate::gui::verrou::Raison::Veille);
    }
}

/// Ce que gelera une veille commencee sous l'ecran de verrouillage.
static CLIENTS: SpinLock<Vec<u32>> = SpinLock::new(Vec::new());
pub fn retient(clients: Vec<u32>) { *CLIENTS.lock() = clients; }

/// Dort jusqu'a une touche ou un clic. Rend ce qui a reveille.
pub fn sommeille() -> &'static str {
    let clients = CLIENTS.lock().clone();
    let debut = timer::monotonic_ms();
    let geles = task::gele_applications(&clients);
    crate::drivers::ac97::arrete();
    crate::drivers::dcn_curseur::cache();
    image_noire();
    let sortie = dcn_mode::eteint_sortie();
    crate::serial_println!("BOUCHAUD_VEILLE entree clients={} processus_geles={} sortie={}",
        clients.len(), geles, sortie.err().unwrap_or("eteinte"));

    touche_enfoncee();
    let mut clics = mouse::appuis_gauche();
    let mut capot = crate::kernel::portable::capot_ferme();
    let cause = loop {
        let billet = INTERFACE.billet();
        task::note_wm_heartbeat();
        // Un arret demande pendant la veille passe devant elle.
        if crate::gui::power_screen::ecran_demande() { break "arret"; }
        if touche_enfoncee() { break "touche"; }
        // Un portable se reveille quand on l'ouvre.
        let ferme = crate::kernel::portable::capot_ferme();
        if capot && !ferme { break "capot"; }
        capot = ferme;
        // Le bouton de marche reveille celle qui dort ; fermer le capot, non.
        // Consommee ici, la demande ne la rendormira pas.
        if demandee() && !ferme { break "bouton"; }
        if mouse::appuis_gauche() != clics {
            clics = mouse::appuis_gauche();
            break "clic";
        }
        if crate::net::diag_distant::observation::demandee() {
            crate::net::diag_distant::observation::pompe();
        }
        let _ = INTERFACE.attends(billet, timer::monotonic_ns() + 1_000_000_000);
    };
    let _ = clics;

    let reveil = timer::monotonic_ms();
    let rallumee = if sortie.is_ok() { dcn_mode::rallume_sortie() } else { Ok(()) };
    task::degele_applications();
    crate::serial_println!("BOUCHAUD_VEILLE sortie cause={} duree_ms={} rallumage_ms={} ecran={}",
        cause, reveil - debut, timer::monotonic_ms() - reveil, rallumee.err().unwrap_or("ok"));
    cause
}
