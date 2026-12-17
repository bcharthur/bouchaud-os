//! BOUCHAUD_PAQUETS_V1 -- `/bin/bo-pkg`, le gestionnaire de paquets (anneau 3).
//!
//!   bo-pkg installe <fichier.bpkg | https://... | http://...>
//!   bo-pkg retire <id>
//!   bo-pkg liste
//!   bo-pkg recupere
//!
//! Toute la politique est dans `bouchaud-pkg-core` (testee sur l'hote, pannes
//! injectees) ; ce binaire n'y ajoute que le systeme de fichiers reel et le
//! telechargement STRICT (meme pile TLS que `bo-ota`, jamais de repli http
//! depuis https). Une source `http://` reste permise : la decision repose sur la
//! signature du paquet, pas sur le transport.
//!
//! Cles de confiance : `/etc/bouchaud/paquets.cles`, une cle publique Ed25519
//! par ligne (64 hex ; `#` commentaire), dans l'image signee. Aucune cle : tout
//! paquet est refuse.
//!
//! Lignes de journal (une par decision, sur la sortie standard) :
//!   BOUCHAUD_PKG_INSTALLE id= version= octets= signature=fiable charge=valide
//!   BOUCHAUD_PKG_REFUS raison=...
//!   BOUCHAUD_PKG_RETIRE ids=...
//!   BOUCHAUD_PKG_REPRISE ok
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use bouchaud_pkg_core::installateur::{self as inst, Echec, Emplacements, Stockage};
use bouchaud_pkg_core::CleDeConfiance;

#[allow(dead_code)]
#[path = "../../../services/ota/src/natif.rs"]
mod natif;
#[allow(dead_code)]
#[path = "../../../services/ota/src/web.rs"]
mod web;

const RACINE: &str = "/persist/apps";
const ETAT: &str = "/persist/.bouchaud/paquets";
const CLES: &str = "/etc/bouchaud/paquets.cles";
/// Un paquet de plus de 256 Mio n'est pas telecharge.
const TAILLE_MAX: usize = 256 * 1024 * 1024;

struct Disque;

impl Stockage for Disque {
    fn ecrit(&mut self, chemin: &str, octets: &[u8], executable: bool) -> Result<(), ()> {
        if let Some(p) = Path::new(chemin).parent() {
            fs::create_dir_all(p).map_err(|_| ())?;
        }
        let mut f = fs::File::create(chemin).map_err(|_| ())?;
        f.write_all(octets).map_err(|_| ())?;
        let _ = f.set_permissions(fs::Permissions::from_mode(if executable { 0o755 } else { 0o644 }));
        f.sync_all().map_err(|_| ())
    }
    fn lit(&self, chemin: &str) -> Option<Vec<u8>> {
        fs::read(chemin).ok()
    }
    fn renomme(&mut self, de: &str, vers: &str) -> Result<(), ()> {
        if let Some(p) = Path::new(vers).parent() {
            fs::create_dir_all(p).map_err(|_| ())?;
        }
        // Un dossier ne remplace pas un dossier existant (rename POSIX le permet
        // quand il est vide : on le refuse pour garder la meme regle partout).
        if Path::new(de).is_dir() && Path::new(vers).exists() {
            return Err(());
        }
        fs::rename(de, vers).map_err(|_| ())
    }
    fn supprime(&mut self, chemin: &str) -> Result<(), ()> {
        let p = Path::new(chemin);
        let r = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
        match r {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(()),
        }
    }
    fn existe(&self, chemin: &str) -> bool {
        Path::new(chemin).exists()
    }
    fn liste(&self, dossier: &str) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dossier)
            .map(|d| d.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }
    fn synchronise(&mut self) -> Result<(), ()> {
        // Chaque fichier est deja synchronise a l'ecriture ; les dossiers le sont
        // quand le systeme de fichiers le permet.
        for d in [RACINE, "/persist/.bouchaud"] {
            if let Ok(f) = fs::File::open(d) {
                let _ = f.sync_all();
            }
        }
        Ok(())
    }
}

/// Cles de confiance : celles de l'image signee. La feature `banc` (jamais
/// livree) les lit ailleurs, pour les tests.
fn cles() -> Vec<CleDeConfiance> {
    #[cfg(feature = "banc")]
    let chemin = std::env::var("BO_PKG_CLES").unwrap_or_else(|_| "/bin/paquets.cles".into());
    #[cfg(not(feature = "banc"))]
    let chemin = String::from(CLES);
    let texte = fs::read_to_string(chemin).unwrap_or_default();
    texte
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let h = bouchaud_update_core::manifeste::cle_hex(l)?;
            Some(CleDeConfiance { nom: "depot", publique: h, developpement: false })
        })
        .collect()
}

#[cfg(feature = "banc")]
fn emplacements() -> (String, String) {
    (
        std::env::var("BO_PKG_RACINE").unwrap_or_else(|_| RACINE.into()),
        std::env::var("BO_PKG_ETAT").unwrap_or_else(|_| ETAT.into()),
    )
}

#[cfg(not(feature = "banc"))]
fn emplacements() -> (String, String) {
    (RACINE.into(), ETAT.into())
}

/// `/persist` est monte tot, mais pas forcement avant nous : on l'attend (60 s)
/// plutot que d'installer dans une memoire que le montage va ecraser.
fn attend_persist(racine: &str) {
    if !racine.starts_with("/persist") {
        return;
    }
    for _ in 0..600 {
        if Path::new("/persist").is_dir() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn recupere_octets(source: &str) -> Result<Vec<u8>, String> {
    if source.starts_with("https://") || source.starts_with("http://") {
        let r = web::get(source, TAILLE_MAX).map_err(|e| format!("telechargement: {e:?}"))?;
        if r.statut != 200 {
            return Err(format!("statut HTTP {}", r.statut));
        }
        Ok(r.corps)
    } else {
        fs::read(source).map_err(|e| format!("lecture {source}: {e}"))
    }
}

fn refus(raison: impl std::fmt::Display) -> i32 {
    println!("BOUCHAUD_PKG_REFUS raison={raison}");
    1
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (racine, etat) = emplacements();
    attend_persist(&racine);
    let e = Emplacements { racine: &racine, etat: &etat };
    let mut d = Disque;
    let code = match args.get(1).map(String::as_str) {
        Some("installe") if args.len() == 3 => match recupere_octets(&args[2]) {
            Err(m) => refus(m),
            Ok(octets) => match inst::installe(&mut d, &e, &octets, &cles()) {
                Ok(p) => {
                    println!(
                        "BOUCHAUD_PKG_INSTALLE id={} version={} octets={} signature=fiable charge=valide",
                        p.id, p.version_texte, octets.len()
                    );
                    0
                }
                Err(x) => refus(decrit(&x)),
            },
        },
        Some("retire") if args.len() == 3 => match inst::retire(&mut d, &e, &args[2]) {
            Ok(ids) => {
                println!("BOUCHAUD_PKG_RETIRE ids={}", ids.join(","));
                0
            }
            Err(x) => refus(decrit(&x)),
        },
        Some("liste") => match inst::recupere(&mut d, &e).and_then(|_| inst::lit_etat(&d, &e)) {
            Ok(etat) => {
                for i in etat.tous() {
                    let lance = inst::chemin_lancement(&d, &e, &i.id).unwrap_or_else(|| "-".into());
                    println!("{}|{}|{}|{}|{}", i.id, i.version_texte, i.taille, i.explicite as u8, lance);
                }
                println!("BOUCHAUD_PKG_LISTE n={} taille={}", etat.tous().len(), etat.taille_totale());
                0
            }
            Err(x) => refus(decrit(&x)),
        },
        Some("recupere") => match inst::recupere(&mut d, &e) {
            Ok(()) => {
                println!("BOUCHAUD_PKG_REPRISE ok");
                0
            }
            Err(x) => refus(decrit(&x)),
        },
        _ => {
            eprintln!("usage: bo-pkg installe <fichier|url> | retire <id> | liste | recupere");
            2
        }
    };
    std::process::exit(code);
}

fn decrit(e: &Echec) -> String {
    format!("{e:?}").replace(' ', "_")
}
