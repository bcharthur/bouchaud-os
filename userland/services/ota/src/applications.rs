//! BOUCHAUD_MAJ_APPLICATIONS_V1 : telecharge les applications qui ont une version
//! plus recente. Le noyau dit lesquelles sont installees, verifie ce qui arrive et
//! l'installe (`src/gui/maj_applications.rs`) ; ici, aucune autorite.
//!
//! L'editeur pose deux fichiers a la meme adresse : `NOM.bo`, et `NOM.bo.version`
//! qui n'en dit que la version. Rien n'est envoye sur la personne ni la machine.

use std::collections::HashMap;
use std::fs;

use bouchaud_update_core::application::plus_recente;

const LISTE: &str = "/proc/bouchaud/maj-applications";
const PREPAREES: &str = "/update/applications";
const APPLICATION_MAX: usize = 64 << 20;
const VERSION_MAX: usize = 64;

struct Suivie<'a> { fichier: &'a str, version: &'a str, tombee: &'a str, adresse: &'a str }

fn lis(ligne: &str) -> Option<Suivie<'_>> {
    let mut c = ligne.split('\t');
    let s = Suivie { fichier: c.next()?, version: c.next()?, tombee: c.next()?, adresse: c.next()? };
    (c.next().is_none() && s.fichier.ends_with(".bo") && !s.fichier.contains('/') && s.adresse.starts_with("https://")).then_some(s)
}

/// La version offerte, si elle vaut d'etre telechargee. `deja` : celle qui l'a ete, et
/// si elle `attend` encore. Disparue sans etre installee, le noyau l'a jetee (l'editeur
/// l'annonce parfois avant d'en poser le fichier) : on reessaie a la visite suivante.
fn offerte(s: &Suivie, lue: &[u8], deja: Option<&String>, attend: bool) -> Option<String> {
    let v = std::str::from_utf8(lue).ok()?.trim();
    (plus_recente(v, s.version) && v != s.tombee && !(attend && deja.map(String::as_str) == Some(v))).then(|| v.into())
}

fn telecharge(s: &Suivie) -> Result<usize, String> {
    let octets = crate::telecharge_avec_reprise(s.adresse, APPLICATION_MAX)?;
    fs::create_dir_all(PREPAREES).map_err(|e| e.to_string())?;
    let (partiel, entier) = (format!("{PREPAREES}/{}.partiel", s.fichier), format!("{PREPAREES}/{}", s.fichier));
    // Sous son nom une fois entier : le noyau peut le lire a tout instant.
    fs::write(&partiel, &octets).and_then(|()| fs::rename(&partiel, entier)).map_err(|e| {
        let _ = fs::remove_file(&partiel);
        e.to_string()
    })?;
    Ok(octets.len())
}

pub fn suit() -> ! {
    let mut deja: HashMap<String, String> = HashMap::new();
    let mut vues = 0;
    loop {
        while !crate::autorite().drapeau("bail_reseau") { crate::dort_s(5); }
        vues = crate::autorite().nombre("verifications_demandees").max(vues);
        let liste = fs::read_to_string(LISTE).unwrap_or_default();
        for s in liste.lines().filter_map(lis) {
            let Ok(lue) = crate::telecharge(&format!("{}.version", s.adresse), VERSION_MAX) else { continue };
            let attend = fs::metadata(format!("{PREPAREES}/{}", s.fichier)).is_ok();
            let Some(version) = offerte(&s, &lue, deja.get(s.fichier), attend) else { continue };
            match telecharge(&s) {
                Ok(octets) => {
                    println!("BOUCHAUD_MAJ_APPLICATION fichier=\"{}\" version={version} suite=telechargee octets={octets}", s.fichier);
                    deja.insert(s.fichier.into(), version);
                }
                Err(raison) => println!("BOUCHAUD_MAJ_APPLICATION fichier=\"{}\" version={version} suite=non-telechargee raison={raison}", s.fichier),
            }
        }
        println!("BOUCHAUD_MAJ_APPLICATIONS suivies={}", liste.lines().count());
        for _ in 0..crate::PERIODE_S / 5 {
            if crate::autorite().nombre("verifications_demandees") != vues { break; }
            crate::dort_s(5);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_ligne_du_noyau() {
        let s = lis("Mes courses.bo\t1.0\t1.1\thttps://x.org/a.bo").unwrap();
        assert_eq!((s.fichier, s.version, s.tombee, s.adresse), ("Mes courses.bo", "1.0", "1.1", "https://x.org/a.bo"));
        for mauvaise in ["", "a.bo\t1\t\thttp://x/a.bo", "../a.bo\t1\t\thttps://x/a.bo", "a\t1\t\thttps://x/a.bo", "a.bo\t1\t\thttps://x/a.bo\t"] {
            assert!(lis(mauvaise).is_none(), "{mauvaise}");
        }
    }

    #[test]
    fn seule_une_version_neuve_se_telecharge() {
        let s = lis("a.bo\t1.0\t1.1\thttps://x.org/a.bo").unwrap();
        assert_eq!(offerte(&s, b"1.2\n", None, false).as_deref(), Some("1.2"));
        assert_eq!(offerte(&s, b"1.2\n", Some(&"1.2".into()), true), None, "telechargee, elle attend");
        assert_eq!(offerte(&s, b"1.2\n", Some(&"1.2".into()), false).as_deref(), Some("1.2"), "jetee par le noyau");
        assert_eq!(offerte(&s, b"1.3\n", Some(&"1.2".into()), true).as_deref(), Some("1.3"), "une plus neuve la remplace");
        for non in [&b"1.0"[..], b"0.9", b"1.1", b"<html>", b"\xff", b""] { assert_eq!(offerte(&s, non, None, false), None, "{non:?}"); }
    }
}
