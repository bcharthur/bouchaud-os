//! Insights (`/bin/insights-gui`, BOUCHAUD_INSIGHTS_RING3_V1) : l'arbre des
//! services du systeme, leur etat et ce qu'ils consomment.
//!
//! Cette fenetre etait double, et dessinee par le noyau : « Services », et un
//! ecran de compteurs. C'est maintenant une seule application ordinaire, qui
//! lit un instantane une fois par seconde (`/proc/bouchaud/services`).
//!
//! ```text
//!   registre --> instantane --> modele visible --> peinture
//! ```
//!
//! 1. UN NOEUD CHIFFRE : une branche porte la somme de ses feuilles.
//! 2. UNE CELLULE VIDE SE TAIT : un tiret. Zero est une mesure, l'absence de
//!    mesure n'en est pas une.
//! 3. UN ETAT DIT POURQUOI : la raison est a cote.
//! 4. L'ACTION EST CELLE DE LA LIGNE CHOISIE, jamais un bouton d'en-tete.
//!
//! Aucun nom de service n'est ecrit ici : le registre les publie.

extern crate alloc;

#[path = "../../../../src/kernel/services"]
#[allow(dead_code)]
mod services {
    pub mod registre;
    pub mod texte;
    pub mod vue;
}
mod dessin;
mod etat;

use bo::protocole::Genre;
use bo::{Event, Window};
use etat::{Etat, Geste};
use std::time::{Duration, Instant};

const PERIODE: Duration = Duration::from_secs(1);

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Insights")?;
    let mut e = Etat::neuf();
    e.releve();
    bo::journal(&format!("INSIGHTS pret services={}", e.nombre()));
    let mut prochain = Instant::now() + PERIODE;
    loop {
        if !w.en_attente() {
            e.prepare(w.taille());
            w.presente(|t| dessin::dessine(t, &e))?;
        }
        let taille = w.taille();
        let geste = match w.attend(&[], Some(prochain.saturating_duration_since(Instant::now()))) {
            Event::Fermeture => return Ok(()),
            Event::Appui { x, y } => e.clic(taille, x, y),
            Event::Touche { code, .. } => { e.touche(code); None }
            Event::Molette { delta, .. } => { e.defile(-3 * delta.signum()); None }
            Event::Survol { x, y } => { e.survol = (x, y); None }
            _ => None,
        };
        if let Some(Geste::Navigateur { demarre }) = geste {
            w.demande(Genre::Navigateur, if demarre { b"demarre" } else { b"arrete" })?;
        }
        // Un evenement ne retarde pas le releve.
        if Instant::now() >= prochain {
            e.releve();
            prochain = Instant::now() + PERIODE;
        }
    }
}
