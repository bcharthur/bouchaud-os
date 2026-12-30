//! BOUCHAUD_INCIDENT_V1 : une application qui tombe quand on le lui demande
//! (tools/ci/banc_incident.py), et previent quand on l'oublie (BOUCHAUD_AVIS_V1).
use bo::{Boite, Corps, Event, Window};

bo::application! { nom: "Chute", version: "1.0", api: "1.12" }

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
                Some('n') => w.previens("devant, je me tais")?,
                // Le temps que la personne passe a autre chose.
                Some('t') => {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    w.previens("Le the\u{202e} est pret\nligne cachee")?;
                    for i in 0..5 { w.previens(&format!("encore {i}"))?; }
                }
                _ => {}
            },
            _ => {}
        }
    }
}
