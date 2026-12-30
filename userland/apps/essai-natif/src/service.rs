//! Une application que les appareils du reseau local joignent
//! (`tools/ci/banc_service.py`). Elle rend a chacun ce qu'il envoie.

use bo::{Event, Group, Quoi, Service, Stream, Window};
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

bo::application! { nom: "Essai service", version: "1.0", api: "1.14", ecoute: 8080 }

fn dis(nom: &str, r: impl std::fmt::Display) { bo::journal(&format!("SONDE_SERVICE {nom}={r}")); }

/// La taille sur quatre octets, puis autant d'octets, rendus a l'envers.
fn rend(mut s: Stream) -> std::io::Result<usize> {
    let mut n = [0; 4];
    s.read_exact(&mut n)?;
    let mut o = vec![0; u32::from_be_bytes(n) as usize];
    s.read_exact(&mut o)?;
    o.reverse();
    s.write_all(&o)?;
    Ok(o.len())
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Essai service")?;
    let _ = w.presente(|_| ());
    dis("autre_port", format!("{:?}", Service::ouvre(8081).err()));
    let service = match Service::ouvre(8080) { Ok(s) => Arc::new(s), Err(e) => { dis("ouvre", format!("{e:?}")); return Ok(()) } };
    dis("deux_fois", format!("{:?}", Service::ouvre(8080).err()));
    dis("adresse", service.adresse()?);
    let mut g: Group<String> = Group::neuf()?;
    // Le guichet accueille, quatre autres servent.
    let (vers, clients) = std::sync::mpsc::channel::<Stream>();
    let clients = Arc::new(std::sync::Mutex::new(clients));
    for _ in 0..4 {
        let clients = clients.clone();
        g.lance(move |p| while let Ok(c) = { let r = clients.lock().unwrap().recv(); r } {
            p.envoie(match rend(c) { Ok(n) => format!("servi={n}"), Err(e) => format!("perdu={:?}", e.kind()) });
        })?;
    }
    g.lance(move |p| while !p.arrete() {
        match service.accueille(Duration::from_millis(500)) {
            Ok(c) => { let _ = vers.send(c); }
            Err(bo::Error::Delai) => {}
            Err(e) => { p.envoie(format!("guichet={e:?}")); return; }
        }
    })?;
    dis("pret", 1);
    loop {
        match w.attend_groupe(&mut g, None) {
            Quoi::Groupe(bo::Courrier::Message(m)) => bo::journal(&format!("SONDE_SERVICE {m}")),
            Quoi::Fenetre(Event::Fermeture) => return Ok(()),
            _ => {}
        }
    }
}
