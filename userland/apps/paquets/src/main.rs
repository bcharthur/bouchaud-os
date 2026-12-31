//! BOUCHAUD_PAQUETS_V1 -- `/bin/bo-pkg`, le gestionnaire de paquets (anneau 3).
//!
//!   bo-pkg installe <fichier.bpkg | https://... | http://...>
//!   bo-pkg retire <id>
//!   bo-pkg liste
//!   bo-pkg recupere
//!
//! Magasin (catalogue signe d'un depot, `.bidx`) :
//!   bo-pkg actualise <fichier.bidx | url>   verifie et retient le catalogue
//!   bo-pkg catalogue [requete]              id|nom|version|taille|statut|resume
//!   bo-pkg fiche <id>                       la fiche d'une application
//!   bo-pkg installe-id <id>                 telecharge, verifie, installe (+ dependances du catalogue)
//!   bo-pkg mises-a-jour                     id|installee|disponible
//!   bo-pkg espace                           quota, utilise, libre
//!   bo-pkg icone <id>                       telecharge l'icone du catalogue (hash verifie)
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
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use bouchaud_pkg_core::catalogue::{self, Catalogue, ICONE_OCTETS_MAX};
use bouchaud_pkg_core::depot::Statut;
use bouchaud_pkg_core::installateur::{self as inst, Echec, Emplacements, Stockage, QUOTA_OCTETS};
use bouchaud_pkg_core::sha256::sha256;
use bouchaud_pkg_core::CleDeConfiance;

extern crate alloc;

mod icone;
mod net {
    pub mod encoding {
        pub use crate::icone::inflate;
    }
}
#[allow(dead_code)]
#[path = "../../../services/ota/src/natif.rs"]
mod natif;
#[allow(dead_code)]
#[path = "../../../services/ota/src/web.rs"]
mod web;

const RACINE: &str = "/persist/apps";
const ETAT: &str = "/persist/.bouchaud/paquets";
const CLES: &str = "/etc/bouchaud/paquets.cles";
/// Le catalogue retenu (le `.bidx` signe tel quel, reverifie a chaque lecture)
/// et l'adresse dont il vient (pour resoudre les URL relatives).
fn dossier_etat(nom: &str) -> String {
    let (_, etat) = emplacements();
    let parent = Path::new(&etat).parent().map_or("/persist/.bouchaud".to_string(), |p| p.display().to_string());
    format!("{parent}/{nom}")
}
/// Un paquet de plus de 256 Mio n'est pas telecharge.
const TAILLE_MAX: usize = 256 * 1024 * 1024;

struct Disque;

impl Stockage for Disque {
    fn ecrit(&mut self, chemin: &str, octets: &[u8], executable: bool) -> Result<(), ()> {
        if let Some(p) = Path::new(chemin).parent() {
            fs::create_dir_all(p).map_err(|_| ())?;
        }
        // Le mode se donne A LA CREATION : `chmod`/`fchmod` sont sans effet dans
        // la couche Linux de Bouchaud, seul `open(O_CREAT, mode)` pose les bits.
        let mode = if executable { 0o755 } else { 0o644 };
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(chemin).map_err(|_| ())?;
        f.write_all(octets).map_err(|_| ())?;
        let _ = f.set_permissions(fs::Permissions::from_mode(mode));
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
            Some(CleDeConfiance { nom: "depot", publique: h, quantique: None, developpement: false })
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
                    icone::prepare(&d, &e);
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
                icone::prepare(&d, &e);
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
                icone::prepare(&d, &e);
                println!("BOUCHAUD_PKG_REPRISE ok");
                0
            }
            Err(x) => refus(decrit(&x)),
        },
        Some("actualise") if args.len() == 3 => actualise(&args[2]),
        Some("catalogue") if args.len() <= 3 => with_catalogue(&mut d, &e, |c, etat| {
            for en in c.cherche(args.get(2).map_or("", String::as_str)) {
                let f = c.fiche(etat, &en.id, QUOTA_OCTETS).unwrap();
                println!("{}|{}|{}|{}|{}|{}", en.id, en.nom, en.version_texte, en.taille, statut(f.statut), en.resume);
            }
            println!("BOUCHAUD_PKG_CATALOGUE sequence={} n={}", c.sequence, c.entrees.len());
            0
        }),
        Some("fiche") if args.len() == 3 => with_catalogue(&mut d, &e, |c, etat| match c.fiche(etat, &args[2], QUOTA_OCTETS) {
            None => refus("Inconnu"),
            Some(f) => {
                println!(
                    "BOUCHAUD_PKG_FICHE id={} nom={} version={} statut={} installee={} taille={} octets={} espace_requis={} assez_de_place={} icone={} resume={}",
                    f.entree.id, f.entree.nom.replace(' ', "_"), f.entree.version_texte, statut(f.statut),
                    f.installee.as_deref().unwrap_or("-"), f.entree.taille, f.entree.octets, f.espace_requis,
                    f.assez_de_place as u8, f.entree.icone.is_some() as u8, f.entree.resume.replace(' ', "_")
                );
                0
            }
        }),
        Some("mises-a-jour") => with_catalogue(&mut d, &e, |c, etat| {
            for (id, a, b) in c.mises_a_jour(etat) {
                println!("{id}|{a}|{b}");
            }
            println!("BOUCHAUD_PKG_MAJ n={}", c.mises_a_jour(etat).len());
            0
        }),
        Some("espace") => match inst::recupere(&mut d, &e).and_then(|_| inst::lit_etat(&d, &e)) {
            Ok(etat) => {
                let u = etat.taille_totale();
                println!("BOUCHAUD_PKG_ESPACE quota={} utilise={} libre={}", QUOTA_OCTETS, u, QUOTA_OCTETS.saturating_sub(u));
                0
            }
            Err(x) => refus(decrit(&x)),
        },
        Some("installe-id") if args.len() == 3 => installe_id(&mut d, &e, &args[2]),
        Some("icone") if args.len() == 3 => icone(&mut d, &e, &args[2]),
        _ => {
            eprintln!("usage: bo-pkg installe <fichier|url> | retire <id> | liste | recupere | actualise <idx> | catalogue [q] | fiche <id> | installe-id <id> | mises-a-jour | espace | icone <id>");
            2
        }
    };
    std::process::exit(code);
}

fn decrit(e: &Echec) -> String {
    format!("{e:?}").replace(' ', "_")
}

fn statut(s: Statut) -> &'static str {
    match s {
        Statut::NonInstalle => "non-installe",
        Statut::Installe => "installe",
        Statut::MiseAJourDisponible => "mise-a-jour",
    }
}

/// Le catalogue retenu, reverifie (signature) a chaque lecture : un fichier
/// modifie apres coup sur le disque n'est jamais cru.
fn catalogue_retenu() -> Result<Catalogue, String> {
    let octets = fs::read(dossier_etat("catalogue")).map_err(|_| "aucun_catalogue(bo-pkg_actualise)".to_string())?;
    catalogue::ouvre(&octets, &cles()).map_err(|e| format!("catalogue_{e:?}"))
}

fn with_catalogue(d: &mut Disque, e: &Emplacements, f: impl FnOnce(&Catalogue, &bouchaud_pkg_core::etat::Etat) -> i32) -> i32 {
    let c = match catalogue_retenu() {
        Ok(c) => c,
        Err(m) => return refus(m),
    };
    match inst::recupere(d, e).and_then(|_| inst::lit_etat(d, e)) {
        Ok(etat) => f(&c, &etat),
        Err(x) => refus(decrit(&x)),
    }
}

fn actualise(source: &str) -> i32 {
    let octets = match recupere_octets(source) {
        Ok(o) => o,
        Err(m) => return refus(m),
    };
    let nouveau = match catalogue::ouvre(&octets, &cles()) {
        Ok(c) => c,
        Err(e) => return refus(format!("catalogue_{e:?}")),
    };
    // La sequence ne recule jamais : un depot ne peut pas nous ramener a une liste plus ancienne.
    if let Ok(c) = catalogue_retenu() {
        if nouveau.sequence < c.sequence {
            return refus(format!("catalogue_recule(sequence {} < {})", nouveau.sequence, c.sequence));
        }
    }
    let _ = fs::create_dir_all(dossier_etat("."));
    let ecrit = |chemin: &str, o: &[u8]| -> bool {
        let tmp = format!("{chemin}.tmp");
        fs::write(&tmp, o).and_then(|_| fs::rename(&tmp, chemin)).is_ok()
    };
    if !ecrit(&dossier_etat("catalogue"), &octets) || !ecrit(&dossier_etat("catalogue.source"), source.as_bytes()) {
        return refus("ecriture_du_catalogue");
    }
    println!("BOUCHAUD_PKG_ACTUALISE sequence={} n={} signature=fiable", nouveau.sequence, nouveau.entrees.len());
    0
}

/// URL d'une entree : absolue telle quelle, sinon relative au dossier de la source du catalogue.
fn resout(url: &str) -> String {
    if url.contains("://") || url.starts_with('/') {
        return url.to_string();
    }
    let source = fs::read_to_string(dossier_etat("catalogue.source")).unwrap_or_default();
    match source.rfind('/') {
        Some(i) => format!("{}/{}", &source[..i], url),
        None => url.to_string(),
    }
}

fn progres(phase: &str, id: &str, pct: u32) {
    println!("BOUCHAUD_PKG_PROGRES id={id} phase={phase} pct={pct}");
}

/// Telecharge, verifie l'empreinte annoncee par le catalogue, puis installe ;
/// une dependance absente et presente au catalogue est installee d'abord.
fn installe_id(d: &mut Disque, e: &Emplacements, id: &str) -> i32 {
    let c = match catalogue_retenu() {
        Ok(c) => c,
        Err(m) => return refus(m),
    };
    let mut pile = vec![id.to_string()];
    let mut tentatives = 0;
    while let Some(courant) = pile.last().cloned() {
        tentatives += 1;
        if tentatives > 16 {
            return refus("dependances_trop_profondes");
        }
        let Some(en) = c.get(&courant) else { return refus(format!("Inconnu({courant})")) };
        progres("telechargement", &courant, 0);
        let octets = match recupere_octets(&resout(&en.url)) {
            Ok(o) => o,
            Err(m) => return refus(m),
        };
        progres("telechargement", &courant, 100);
        progres("verification", &courant, 0);
        if octets.len() as u64 != en.octets || sha256(&octets) != en.sha256 {
            return refus("empreinte_du_catalogue_differente");
        }
        progres("installation", &courant, 0);
        match inst::installe(d, e, &octets, &cles()) {
            Ok(p) => {
                progres("installation", &courant, 100);
                println!("BOUCHAUD_PKG_INSTALLE id={} version={} octets={} signature=fiable charge=valide", p.id, p.version_texte, octets.len());
                pile.pop();
            }
            Err(Echec::Plan(bouchaud_pkg_core::depot::Erreur::Absent(dep))) if c.get(&dep).is_some() && !pile.contains(&dep) => {
                pile.push(dep);
            }
            Err(x) => return refus(decrit(&x)),
        }
    }
    icone::prepare(d, e);
    0
}

fn icone(_d: &mut Disque, _e: &Emplacements, id: &str) -> i32 {
    let c = match catalogue_retenu() {
        Ok(c) => c,
        Err(m) => return refus(m),
    };
    let Some((url, h)) = c.get(id).and_then(|e| e.icone.clone()) else { return refus("pas_d_icone") };
    let octets = match recupere_octets(&resout(&url)) {
        Ok(o) => o,
        Err(m) => return refus(m),
    };
    if octets.len() as u64 > ICONE_OCTETS_MAX || sha256(&octets) != h {
        return refus("icone_empreinte_differente");
    }
    let dossier = dossier_etat("icones");
    let _ = fs::create_dir_all(&dossier);
    let chemin = format!("{dossier}/{id}.png");
    let tmp = format!("{chemin}.tmp");
    if fs::write(&tmp, &octets).and_then(|_| fs::rename(&tmp, &chemin)).is_err() {
        return refus("ecriture_de_l_icone");
    }
    println!("BOUCHAUD_PKG_ICONE id={id} octets={} chemin={chemin}", octets.len());
    0
}
