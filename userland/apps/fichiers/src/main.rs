//! Fichiers (`/bin/fichiers-gui`, BOUCHAUD_FICHIERS_RING3_V1) : le gestionnaire
//! de fichiers de Bouchaud OS, hors du noyau.
//!
//! Il etait dessine et execute par le bureau, dans l'anneau 0 : une faute y
//! arretait la machine et une grande copie y figeait l'ecran. C'est maintenant
//! une application ordinaire : elle lit et ecrit par les appels du systeme, avec
//! les droits de la personne, et le bureau survit a tout ce qui lui arrive.
//!
//! * `modele.rs` : ou est chaque chose, et ce qu'elle designe (pur) ;
//! * `disque.rs` : ce qui touche aux fichiers ;
//! * `sauvegarde.rs` : Documents et Images sur une cle USB ;
//! * `appli.rs` : l'etat de la fenetre et les gestes ;
//! * `vue.rs` : le dessin.
//!
//! Le bureau confie trois variables : `BO_DOSSIER_PERSONNEL`, `BO_DOSSIER` (a
//! ouvrir, facultatif) et `BO_RACINES_DURABLES` (separees par « : »).

extern crate alloc;

mod appli;
mod disque;
#[allow(dead_code)]
mod modele;
#[path = "../../../../src/fs/noms.rs"]
mod noms;
mod sauvegarde;
#[path = "../../../../src/gui/genre_fichier.rs"]
mod genre_fichier;
mod veille;
mod vue;
/// Le nom sous lequel `modele.rs` designe la boite du bureau.
mod dock {
    pub use bo::Boite;
}

use appli::{Appli, Demande};
use bo::protocole::Genre;
use bo::{Event, Window};
use std::time::Duration;

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Fichiers")?;
    let images = vue::Images::charge();
    let mut a = Appli::nouvelle();
    loop {
        if !w.en_attente() {
            w.presente(|t| vue::dessine(t, &a, &images))?;
        }
        // Une tache fait avancer la barre d'etat ; sinon, rien ne reveille.
        let mut fds = vec![a.veille.fd()];
        fds.extend(a.tache.as_ref().map(|t| t.fd()));
        let delai = a.tache.is_some().then_some(Duration::from_millis(250));
        let e = w.attend(&fds, delai);
        let taille = w.taille();
        match e {
            Event::Fermeture => {
                a.termine();
                return Ok(());
            }
            Event::Autre(0) => a.dossier_change(),
            Event::Autre(_) => a.tache_finie(),
            Event::Survol { x, y } => a.survole(w.polices(), taille, x, y),
            Event::Appui { x, y } => a.clic(w.polices(), taille, x, y),
            Event::AppuiDroit { x, y } => a.clic_droit(taille, x, y),
            Event::Molette { delta, .. } => a.molette(taille, delta),
            Event::Touche { code, unicode, modificateurs } => a.touche(taille, code, unicode, modificateurs),
            _ => {}
        }
        for d in std::mem::take(&mut a.demandes) {
            match d {
                Demande::Copie(texte) => w.copie(&texte)?,
                Demande::Notes(chemin) => w.demande(Genre::OuvreDocument, chemin.as_bytes())?,
                Demande::Logiciels => w.demande(Genre::OuvreApplication, "Logiciels".as_bytes())?,
            }
        }
    }
}
