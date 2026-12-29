//! `bo` -- la bibliotheque des applications natives de Bouchaud OS en Rust
//! (BOUCHAUD_BO_V1).
//!
//! * [`Window`] : une fenetre du bureau, ses evenements, sa trame ;
//! * [`Toile`] : dessiner dans cette fenetre, avec la palette et la police
//!   d'Atelier ;
//! * [`Task`] : un travail long hors de la boucle de la fenetre.
//!
//! Le protocole, la palette, la saisie et le decodeur d'images sont les
//! fichiers MEMES du bureau, inclus par leur chemin : une application ne peut
//! pas parler une autre version, ni avoir d'autres couleurs.
//!
//! Aucune dependance hors de la bibliotheque standard.

extern crate alloc;

#[path = "../../../../src/gui/protocole.rs"]
#[allow(dead_code)]
pub mod protocole;
#[path = "../../../../src/gui/atelier/theme.rs"]
#[allow(dead_code)]
pub mod theme;
#[path = "../../../../src/gui/atelier/saisie.rs"]
#[allow(dead_code)]
pub mod saisie;
#[path = "../../../../src/gui/png.rs"]
#[allow(dead_code)]
pub mod png;
#[path = "../../../../src/net/encoding/mod.rs"]
#[allow(dead_code)]
mod encodage;
/// Le chemin par lequel `png.rs` nomme `inflate` dans le noyau.
mod net {
    pub(crate) use crate::encodage as encoding;
}

mod dessin;
mod fenetre;
mod police;
mod tache;
pub mod touche;

pub use dessin::{Boite, Toile};
pub use fenetre::{Event, Window};
pub use police::{Corps, Polices};
pub use tache::{Suivi, Task};

/// Une ligne au journal, en UNE ecriture : `eprintln!` en fait une par morceau,
/// et les lignes du systeme s'y intercalent.
pub fn journal(ligne: &str) {
    use std::io::Write;
    let _ = std::io::stderr().write_all(format!("{ligne}\n").as_bytes());
}
