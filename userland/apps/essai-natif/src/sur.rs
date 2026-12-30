//! Le reseau chiffre d'une application native (`tools/ci/banc_reseau_sur.py`).
//! Chaque serveur du banc est l'une de ses destinations.

use bo::{Error, Network, Window};
use std::io::{Read, Write};

bo::application!(@note concat!("api=1.11\nnom=Essai sur\nversion=1.0\nreseau=", env!("ESSAI_BON"), "\nreseau=", env!("ESSAI_INCONNU"),
    "\nreseau=", env!("ESSAI_AUTRE_NOM"), "\nreseau=", env!("ESSAI_PERIME"), "\nreseau=", env!("ESSAI_CLAIR"), "\n"));

fn dis(nom: &str, r: impl std::fmt::Display) { bo::journal(&format!("SONDE_SUR {nom}={r}")); }
fn page(nom: &str, ou: &str, chemin: &str, max: usize) {
    match Network::vers(ou).and_then(|r| r.page(chemin, max)) {
        // Une somme : un octet de travers se verrait.
        Ok(p) => dis(nom, format!("{}:{}:{}", p.statut, p.corps.len(), p.corps.iter().fold(0u32, |s, &o| s.wrapping_mul(31).wrapping_add(o as u32)))),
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
    dis("fini", 1);
    loop { std::thread::sleep(std::time::Duration::from_secs(60)); }
}
