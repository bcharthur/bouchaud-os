//! Le reseau chiffre d'une application native (`tools/ci/banc_reseau_sur.py`).
//! Chaque serveur du banc est l'une de ses destinations.

use bo::{Courrier, Error, Event, Group, Network, Quoi, Site, Window};
use std::io::{Read, Write};
use std::time::Duration;

bo::application!(@note concat!("api=1.11\nnom=Essai sur\nversion=1.0\nreseau=", env!("ESSAI_BON"), "\nreseau=", env!("ESSAI_INCONNU"),
    "\nreseau=", env!("ESSAI_AUTRE_NOM"), "\nreseau=", env!("ESSAI_PERIME"), "\nreseau=", env!("ESSAI_CLAIR"), "\n"));

fn dis(nom: &str, r: impl std::fmt::Display) { bo::journal(&format!("SONDE_SUR {nom}={r}")); }
fn resume(p: &bo::Reponse) -> String {
    format!("{}:{}:{}", p.statut, p.corps.len(), p.corps.iter().fold(0u32, |s, &o| s.wrapping_mul(31).wrapping_add(o as u32)))
}

/// Session, presentation, application (BOUCHAUD_SITE_V1).
fn site(ou: &str) -> bo::Result<()> {
    let mut s = Site::vers(ou)?.max(1 << 20);
    // Le serveur repond le rang de la connexion.
    let mut rang = |c| s.lis(c).map(|p| String::from_utf8_lossy(&p.corps).into_owned());
    let (a, b, c) = (rang("/s/un")?, rang("/s/un")?, rang("/s/raccroche")?);
    std::thread::sleep(Duration::from_millis(500));
    let d = rang("/s/un")?;
    dis("session", format!("{}:{}", a == b && b == c, c != d));
    dis("comprimee", resume(&s.lis("/s/comprimee")?));
    dis("bombe", format!("{:?}", s.lis("/s/bombe").err()));
    dis("abimee", format!("{:?}", s.lis("/s/abimee").err()));
    let corps: Vec<u8> = (0..50_000u32).map(|i| (i * 3) as u8).collect();
    dis("envoi", s.envoie("/s/recois", "application/octet-stream", &corps)?.corps == corps);
    dis("avale", format!("{:?}", s.envoie("/s/avale", "text/plain", b"une fois").err()));
    Ok(())
}

/// Dix demandes d'une seconde, et la fenetre dans la meme attente (BOUCHAUD_GROUPE_V1).
fn groupe(w: &mut Window, ou: &'static str) -> std::io::Result<()> {
    let mut g = Group::neuf()?;
    for i in 0..10 {
        g.lance(move |p| { p.envoie((i, Site::vers(ou).and_then(|mut s| s.lis("/s/lente")).is_ok_and(|r| r.statut == 200))); })?;
    }
    let (mut faits, mut gestes) = (0u32, 0);
    while faits != (1 << 10) - 1 {
        match w.attend_groupe(&mut g, Some(Duration::from_secs(60))) {
            Quoi::Groupe(Courrier::Message((i, true))) => faits |= 1 << i,
            Quoi::Groupe(_) | Quoi::Fenetre(Event::Delai) => break,
            Quoi::Fenetre(_) => gestes += 1,
        }
    }
    dis("groupe", faits.count_ones());
    dis("gestes", gestes);
    Ok(())
}

fn page(nom: &str, ou: &str, chemin: &str, max: usize) {
    match Site::vers(ou).and_then(|s| s.max(max).lis(chemin)) {
        // Une somme : un octet de travers se verrait.
        Ok(p) => dis(nom, resume(&p)),
        Err(e) => dis(nom, format!("{e:?}")),
    }
}

fn main() {
    let Ok(mut w) = Window::open("Essai sur") else { return dis("fenetre", "echec") };
    let _ = w.presente(|_| ());
    let bon = env!("ESSAI_BON");
    page("page", bon, "/page", 1 << 20);
    page("grande", bon, "/grande", 1 << 20);
    page("morceaux", bon, "/morceaux", 1 << 20);
    page("sans_longueur", bon, "/sans-longueur", 1 << 20);
    page("absente", bon, "/absente", 1 << 20);
    page("trop_grande", bon, "/grande", 1000);
    page("trop_sans_longueur", bon, "/sans-longueur", 3);
    page("coupee", bon, "/coupee", 1 << 20);
    page("coupee_sans_longueur", bon, "/coupee-sans-longueur", 1 << 20);
    page("chemin", bon, "/a b\r\nX: y", 1000);
    page("inconnu", env!("ESSAI_INCONNU"), "/page", 1000);
    page("autre_nom", env!("ESSAI_AUTRE_NOM"), "/page", 1000);
    page("perime", env!("ESSAI_PERIME"), "/page", 1000);
    page("clair", env!("ESSAI_CLAIR"), "/page", 1000);
    // La connexion elle-meme : ecrire beaucoup, relire jusqu'a la fin dite.
    let echo = || -> std::io::Result<bool> {
        let mut s = Network::vers(bon).and_then(|r| r.securise())?;
        let envoi: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
        s.write_all(b"ECHO 100000\r\n\r\n")?;
        s.write_all(&envoi)?;
        let mut retour = Vec::new();
        s.read_to_end(&mut retour)?;
        Ok(retour == envoi)
    };
    dis("echo", echo().map_or_else(|e| format!("{:?}", e.kind()), |b| b.to_string()));
    dis("refus", format!("{:?}", Network::vers("exemple.org:443").err() == Some(Error::Refuse)));
    if let Err(e) = site(bon) { dis("site", format!("{e:?}")); }
    dis("groupe_pret", 1);
    if let Err(e) = groupe(&mut w, bon) { dis("groupe", e); }
    dis("fini", 1);
    loop { std::thread::sleep(Duration::from_secs(60)); }
}
