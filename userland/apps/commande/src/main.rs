//! Bouchaud Commande (`/bin/commande-gui`, BOUCHAUD_COMMANDE_RING3_V1) : le
//! terminal et son agent, hors du noyau.
//!
//! Il etait dessine et tenu par le bureau, dans l'anneau 0 : une faute dans la
//! lecture d'une sortie arretait la machine. C'est maintenant une application
//! ordinaire. Un programme y est un vrai fils de cette fenetre ; une commande
//! du systeme est demandee au bureau, qui la refuse a tout autre programme.
//!
//! * `console.rs` : la mise en page, en cases (pur) ;
//! * `agent.rs` (du shell) : une phrase devient une commande ;
//! * `travail.rs` : ce qui tourne ;
//! * `terminal.rs` : les gestes et l'etat ;
//! * `dessin.rs` : les cases a l'ecran.

extern crate alloc;

#[path = "../../../../src/shell/agent.rs"]
#[allow(dead_code)]
mod agent;
mod console;
mod dessin;
#[path = "../../../../src/shell/mots.rs"]
#[allow(dead_code)]
mod mots;
mod terminal;
mod travail;

use bo::protocole::Genre;
use bo::{Event, Window};
use std::time::Duration;
use terminal::{Demande, Terminal};

/// Le signe d'activite avance a ce rythme.
pub(crate) const BATTEMENT: Duration = Duration::from_millis(160);

fn main() -> std::io::Result<()> {
    travail::garde_les_descripteurs();
    let mut w = Window::open("Bouchaud Commande")?;
    let mut t = Terminal::neuf();
    loop {
        for d in std::mem::take(&mut t.demandes) {
            match d {
                Demande::Ferme => return Ok(()),
                Demande::Notes(chemin) => w.demande(Genre::OuvreDocument, chemin.as_bytes())?,
                Demande::Commande(charge) => w.demande(Genre::Commande, &charge)?,
                Demande::Interromps => w.demande(Genre::Commande, &[])?,
            }
        }
        if !w.en_attente() {
            w.presente(|toile| dessin::dessine(toile, &t))?;
        }
        let taille = w.taille();
        match w.attend(&[t.fd()], t.occupe().then_some(BATTEMENT)) {
            Event::Fermeture => return Ok(()),
            Event::Touche { code, unicode, modificateurs } => t.touche(code, unicode, modificateurs),
            Event::Appui { x, y } => t.clic(x, y, taille),
            Event::Molette { delta, .. } => t.molette(delta),
            Event::PressePapiers(octets) => t.presse_papiers = octets,
            _ => {}
        }
        t.pompe();
    }
}
