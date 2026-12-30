//! BOUCHAUD_INCIDENT_V1 : une application qui tombe quand on le lui demande
//! (tools/ci/banc_incident.py).
use bo::{Boite, Corps, Event, Window};

bo::application! { nom: "Chute", version: "1.0" }

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Chute")?;
    bo::journal("CHUTE prete");
    loop {
        w.presente(|t| {
            let (l, h, p) = (t.l, t.h, t.palette);
            t.bande(Boite::neuve(0, 0, l, h), p.contenu);
            t.texte_centre(0, l, h / 2, "Appuyez, je tombe.", p.encre, Corps::C16, true);
        })?;
        match w.attend(&[], None) {
            Event::Fermeture => return Ok(()),
            Event::Touche { unicode, .. } => match char::from_u32(unicode) {
                Some('p') => panic!("le panier est vide"),
                // SAFETY : aucune, c'est le but : la page zero n'est a personne.
                Some('s') => unsafe { std::ptr::null_mut::<u8>().write_volatile(1) },
                Some('e') => return Err(std::io::Error::other("rien a lire")),
                Some('f') => return Ok(()),
                _ => {}
            },
            _ => {}
        }
    }
}
