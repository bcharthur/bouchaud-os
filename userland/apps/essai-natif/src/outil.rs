//! Une petite application que le banc installe puis met a jour
//! (`tools/ci/banc_installation.py`) : elle compte ses ouvertures.
use bo::{Event, Folder, Window};

pub fn joue(version: &str) {
    let Ok(prive) = Folder::prive() else { return eprint!("{}", format!("SONDE_NATIF outil={version} passages=sans-dossier\n")) };
    let avant = prive.lis("passages").ok().and_then(|o| o.first().copied()).unwrap_or(0);
    let ecrit = prive.remplace("passages", &[avant + 1]).is_ok();
    eprint!("{}", format!("SONDE_NATIF outil={version} passages={} ecrit={ecrit}\n", avant + 1));
    let Ok(mut w) = Window::open("Outil") else { return };
    let _ = w.presente(|_| ());
    while w.attend(&[], None) != Event::Fermeture {}
}
