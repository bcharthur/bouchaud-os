//! BOUCHAUD_SON_NATIF_V1 : ce qu'une application joue, seule ou avec d'autres
//! (tools/ci/banc_son.py ecoute la carte de l'emulateur).
use bo::{Boite, Corps, Event, Son, Task, Window};
use std::time::Duration;

bo::application!(@note "api=1.16\nnom=Son\nversion=1.0\n");

fn joue(hertz: f32, duree: u64) -> bo::Result<()> {
    let s = Son::ouvre()?;
    s.note(hertz, Duration::from_millis(duree), 0.3)?;
    s.termine()
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Son")?;
    bo::journal("SON pret");
    let mut taches: Vec<Task<bo::Result<()>>> = Vec::new();
    loop {
        w.presente(|t| {
            let (l, h, p) = (t.l, t.h, t.palette);
            t.bande(Boite::neuve(0, 0, l, h), p.contenu);
            t.texte_centre(0, l, h / 2, "u : une note. d : deux a la fois. l : une longue.", p.encre, Corps::C14, true);
        })?;
        let fds: Vec<_> = taches.iter().map(Task::fd).collect();
        match w.attend(&fds, None) {
            Event::Fermeture => return Ok(()),
            Event::Autre(i) => {
                let r = taches.remove(i.min(taches.len() - 1)).resultat();
                bo::journal(&format!("SON fini={r:?}"));
            }
            Event::Touche { unicode, .. } => for (hertz, duree) in match char::from_u32(unicode) {
                Some('u') => vec![(440.0, 1_000)],
                Some('d') => vec![(600.0, 1_500), (1_500.0, 1_500)],
                Some('l') => vec![(800.0, 20_000)],
                _ => vec![],
            } { taches.extend(Task::lance(move |_| joue(hertz, duree)).ok()); },
            _ => {}
        }
    }
}
