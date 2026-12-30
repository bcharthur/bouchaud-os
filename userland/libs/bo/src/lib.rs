//! `bo` -- la bibliotheque des applications natives de Bouchaud OS en Rust
//! (BOUCHAUD_BO_V1).
//!
//! * [`Window`] : une fenetre du bureau, ses evenements, sa trame ;
//! * [`Toile`] : dessiner dans cette fenetre, avec la palette et la police
//!   d'Atelier ;
//! * [`Task`] : un travail long hors de la boucle de la fenetre ;
//! * [`Group`] : plusieurs travaux, leurs messages dans la boucle de la fenetre ;
//! * [`Folder`] et [`File`] : ses donnees privees, ou ce que la personne accorde ;
//! * [`Document`] : UN fichier que la personne choisit elle-meme ;
//! * [`Network`] : UNE destination annoncee, et les connexions qu'on en tire,
//!   chiffrees avec un serveur verifie ([`Secure`]) ou nues ;
//! * [`Service`] : attendre les appareils du reseau local, sur UN port annonce ;
//! * [`Site`] : lire et envoyer (HTTPS), sur une session qui se garde et se reprend ;
//! * [`Son`] : des notes, un fichier WAV ; plusieurs applications jouent a la fois ;
//! * [`Channel`] : des messages entiers entre processus, poignees comprises ;
//!   [`Channel::vers`] mene a l'application que la personne choisit ;
//! * [`Capability`] : le droit derriere chacun, qu'on peut reduire et preter ;
//! * [`application!`] : le manifeste, qui fait d'un programme une application
//!   native (BOUCHAUD_API_NATIVE_V1). Sans lui, le noyau ne donne rien ci-dessus.
//!
//! Le protocole, la palette, la saisie et le decodeur d'images sont les
//! fichiers MEMES du bureau, inclus par leur chemin : une application ne peut
//! pas parler une autre version, ni avoir d'autres couleurs.
//!
//! Aucune dependance hors de ce depot et de la bibliotheque standard : le
//! chiffrement est celui du systeme, avec les memes autorites.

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

mod abi;
mod canal;
mod capacite;
mod dessin;
mod fenetre;
mod fichier;
mod groupe;
#[doc(hidden)]
pub mod manifeste;
mod reseau;
mod site;
pub mod son;
mod police;
mod tache;
pub mod touche;

pub use abi::types::Rights;
pub use canal::{Channel, Message};
pub use capacite::{version, Capability, Error, Result};
pub use dessin::{Boite, Toile};
pub use fenetre::{Event, Quoi, Window};
pub use fichier::{Document, Entree, File, Folder};
pub use groupe::{Courrier, Group, Poste};
pub use police::{Corps, Polices};
pub use reseau::{hasard, Network, Reponse, Secure, Service, Stream};
pub use site::Site;
pub use son::Son;
pub use tache::{Suivi, Task};

/// Une ligne au journal, en UNE ecriture : `eprintln!` en fait une par morceau,
/// et les lignes du systeme s'y intercalent.
pub fn journal(ligne: &str) {
    use std::io::Write;
    let _ = std::io::stderr().write_all(format!("{ligne}\n").as_bytes());
}
