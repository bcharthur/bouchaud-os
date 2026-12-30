//! Une mise a jour ratee : elle reecrit ses donnees, puis tombe (BOUCHAUD_EPREUVE_V1).
bo::application!(@note "api=1.11\nnom=Outil\nversion=1.2\n");

fn main() {
    let Ok(prive) = bo::Folder::prive() else { return };
    let gache = prive.remplace("passages", &[99]).is_ok() && prive.remplace("format-neuf", b"illisible").is_ok();
    let mut w = bo::Window::open("Outil").expect("fenetre");
    let _ = w.presente(|_| ());
    eprintln!("SONDE_NATIF outil=1.2 gache={gache}");
    // Au premier signe de la personne : le banc choisit le moment.
    while !matches!(w.attend(&[], None), bo::Event::Touche { .. }) {}
    panic!("la version ratee");
}
