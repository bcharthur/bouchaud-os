//! Le bureau tenu par un fil du noyau : quand `/bin/bureau` manque ou ne tient pas.

use crate::kernel::task;

/// Lance le bureau (bloquant jusqu'a Quitter).
pub fn run() {
    // Le desktop est un vrai fil noyau. Le faire tourner directement depuis
    // le fil de boot laisse CURRENT=NO_TASK et rend toute WaitQueue illegale.
    // BOUCHAUD_COMPOSITORD_PRESENTATION_V1 : l'ecran est au bureau noyau ;
    // `bo_display_present` le refuse desormais (un seul compositeur ecrit).
    // BOUCHAUD_BUREAU_RING3_2A : et il ne demarre pas si l'ecran est deja au
    // compositeur ring 3 -- jamais deux compositeurs sur le meme ecran.
    if !crate::kernel::native::affichage::bureau_noyau_demarre() {
        return;
    }
    task::run_noyau(fil_bureau, "desktop");
}

/// Corps du fil noyau du bureau.
fn fil_bureau() -> ! {
    task::declare_bureau();
    crate::platform::pc::ecran_faute::point_silencieux("bureau-entree");
    #[cfg(feature = "reference-desktop")]
    crate::serial_println!("BOUCHAUD_STAGE2_DESKTOP_TASK_ENTER");

    #[cfg(feature = "installateur")]
    crate::gui::installateur::avant_le_bureau();
    crate::drivers::dcn_mode::avant_le_bureau();
    crate::gui::verrou::avant_le_bureau();
    crate::drivers::dcn_mode::delai_depuis_le_bureau();
    vit()
}

fn vit() -> ! {
    // BOUCHAUD_BUREAU_RING3_V1 : dans son programme ; sans lui, sur ce fil.
    if matches!(crate::kernel::bureau::tient(), crate::kernel::bureau::Fin::Impossible) {
        crate::gui::reprise::admis();
        crate::gui::window_manager::boucle();
    }
    crate::gui::reprise::rend();
    task::bureau_parti();
    crate::drivers::dcn_curseur::cache();
    task::exit_current(0)
}

/// BOUCHAUD_BUREAU_RELEVE_V1 : le meme fil, apres une panique. Le mot de passe
/// d'abord, s'il y en a un.
pub fn fil_bureau_releve() -> ! {
    crate::kernel::bureau::congedie();
    crate::gui::atelier::effets::reprend();
    crate::gui::verrou::apres_une_releve();
    vit()
}
