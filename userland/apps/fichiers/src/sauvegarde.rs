//! Sauvegarder Documents et Images sur une cle USB (BOUCHAUD_SAUVEGARDE_V1).
//!
//! Seul ce qui a change est recopie. Rien n'est jamais efface de la cle : un
//! fichier supprime ici y reste, et celui qu'une nouvelle version remplace passe
//! dans `Remplaces/<date>`. Chaque copie arrive sous un nom provisoire puis prend sa
//! place d'un coup : une cle arrachee garde la version precedente, entiere.

use bo::Suivi;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const DOSSIER: &str = "Sauvegarde Bouchaud";
const REMPLACES: &str = "Remplacés";
/// Ce qui a ete copie : `taille TAB date TAB chemin`, une ligne par fichier.
const REGISTRE: &str = "registre.txt";
const PARTIEL: &str = ".partiel";
/// Une cle FAT32 en montre 12 000 ; il faut garder la place de l'existant.
const FICHIERS_MAX: usize = 5_000;
const OCTETS_MAX: u64 = u32::MAX as u64;
/// Ce qui attend en memoire avant que la cle ne l'ait ecrit.
const LOT: u64 = 16 << 20;
const PROFONDEUR_MAX: usize = 20;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bilan {
    pub copies: usize,
    pub a_jour: usize,
    /// Le premier fichier qui n'a pas pu l'etre, pourquoi, et combien en tout.
    pub refus: Option<(String, &'static str)>,
    pub refuses: usize,
}

impl Bilan {
    fn refuse(&mut self, quoi: &str, pourquoi: &'static str) {
        self.refuses += 1;
        self.refus.get_or_insert((quoi.into(), pourquoi));
    }

    pub fn phrase(&self) -> String {
        let s = |n: usize| if n > 1 { "s" } else { "" };
        let mut t = match (self.copies, self.a_jour) {
            (0, 0) => String::from("Rien à sauvegarder"),
            (0, _) => String::from("Sauvegarde déjà à jour"),
            (n, _) => format!("Sauvegarde finie : {n} fichier{} copié{}", s(n), s(n)),
        };
        if let Some((quoi, pourquoi)) = &self.refus {
            t += &format!(" · {} non copié{}, dont « {quoi} » : {pourquoi}", self.refuses, s(self.refuses));
        } else if self.copies > 0 {
            t += " · la clé n'est pas chiffrée";
        }
        t
    }
}

/// La cle ou se trouve `dossier` : `/media/<nom>`.
pub fn cle_de(dossier: &Path, media: &Path) -> Option<PathBuf> {
    Some(media.join(dossier.strip_prefix(media).ok()?.components().next()?))
}

/// Le jour d'aujourd'hui, `AAAA-MM-JJ` (temps universel).
pub fn jour() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    date_civile((s / 86_400) as i64)
}

/// Jours depuis 1970 vers le calendrier (algorithme de Howard Hinnant).
fn date_civile(jours: i64) -> String {
    let z = jours + 719_468;
    let (ere, jde) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let ade = (jde - jde / 1460 + jde / 36_524 - jde / 146_096) / 365;
    let jda = jde - (365 * ade + ade / 4 - ade / 100);
    let mp = (5 * jda + 2) / 153;
    let mois = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{mois:02}-{:02}", ade + ere * 400 + i64::from(mois <= 2), jda - (153 * mp + 2) / 5 + 1)
}

/// FAT32 refuse ces noms ; mieux vaut le dire que de les changer.
fn nom_possible(nom: &str) -> bool {
    !nom.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c)) && !nom.ends_with(['.', ' ']) && nom.encode_utf16().count() <= 200
}

/// Octets libres la ou se trouve `dossier`.
fn libres(dossier: &Path) -> Option<u64> {
    extern "C" { fn statvfs(chemin: *const std::ffi::c_char, sortie: *mut u64) -> i32; }
    let chemin = std::ffi::CString::new(dossier.as_os_str().as_encoded_bytes()).ok()?;
    let mut s = [0u64; 32];
    // SAFETY : `struct statvfs` tient dans 112 octets sur x86_64 ; `chemin` vit pendant l'appel.
    (unsafe { statvfs(chemin.as_ptr(), s.as_mut_ptr()) } == 0).then(|| s[1].saturating_mul(s[4]))
}

struct AFaire { chemin: String, source: PathBuf, octets: u64, date: i64 }

fn releve(source: &Path, chemin: &str, profondeur: usize, vus: &mut HashSet<String>, sortie: &mut Vec<AFaire>, b: &mut Bilan) -> io::Result<()> {
    let mut entrees: Vec<_> = fs::read_dir(source)?.collect::<io::Result<_>>()?;
    entrees.sort_by_key(|e| e.file_name());
    for e in entrees {
        let nom = e.file_name();
        let nom = nom.to_string_lossy();
        let ici = format!("{chemin}/{nom}");
        let m = fs::symlink_metadata(e.path())?;
        // Un lien designe autre chose, qui est sauvegarde s'il est ici.
        if m.is_symlink() { continue; }
        if !nom_possible(&nom) || nom.ends_with(PARTIEL) { b.refuse(&ici, "une clé USB n'accepte pas ce nom"); continue; }
        if !vus.insert(ici.to_lowercase()) { b.refuse(&ici, "un autre ne diffère que par les majuscules"); continue; }
        if m.is_dir() {
            if profondeur == 0 { b.refuse(&ici, "dossiers trop imbriqués"); continue; }
            releve(&e.path(), &ici, profondeur - 1, vus, sortie, b)?;
        } else if m.is_file() {
            if m.len() > OCTETS_MAX { b.refuse(&ici, "plus de 4 Gio"); continue; }
            sortie.push(AFaire { chemin: ici, source: e.path(), octets: m.len(), date: date(&m) });
            if sortie.len() > FICHIERS_MAX { return Err(io::Error::other(format!("plus de {FICHIERS_MAX} fichiers : une clé USB n'en tient pas autant"))); }
        }
    }
    Ok(())
}

fn date(m: &fs::Metadata) -> i64 { m.mtime().wrapping_mul(1_000_000_000).wrapping_add(m.mtime_nsec()) }

fn lit_registre(texte: &str) -> HashMap<String, (u64, i64)> {
    texte.lines().filter_map(|l| {
        let mut c = l.splitn(3, '\t');
        let (octets, date) = (c.next()?.parse().ok()?, c.next()?.parse().ok()?);
        Some((c.next()?.to_string(), (octets, date)))
    }).collect()
}

/// `sources` : nom sur la cle, dossier ici. `jour` nomme le dossier des remplaces.
pub fn sauvegarde(sources: &[(&str, PathBuf)], cle: &Path, jour: &str, suivi: &Suivi) -> io::Result<Bilan> {
    let (mut b, mut a_faire) = (Bilan::default(), Vec::new());
    for (nom, source) in sources {
        // Documents peut etre un lien vers le grand volume.
        match fs::canonicalize(source) {
            Ok(vrai) => releve(&vrai, nom, PROFONDEUR_MAX, &mut HashSet::new(), &mut a_faire, &mut b)?,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    if a_faire.is_empty() { return Ok(b); }
    let racine = cle.join(DOSSIER);
    fs::create_dir_all(&racine)?;
    let mut registre = lit_registre(&fs::read_to_string(racine.join(REGISTRE)).unwrap_or_default());
    let faut: u64 = a_faire.iter().filter(|f| !a_jour(f, &racine, &registre)).map(|f| f.octets).sum();
    if let Some(l) = libres(cle).filter(|&l| faut > l) {
        let t = |o: u64| crate::modele::taille_lisible(o as usize);
        return Err(io::Error::other(format!("il faut {} et la clé n'a que {} libres", t(faut), t(l))));
    }
    let fait = copie_tout(&a_faire, &racine, jour, &mut registre, &mut b, suivi);
    // Meme arretee, la prochaine reprend ou celle-ci en etait.
    let mut lignes: Vec<String> = registre.iter().map(|(c, (o, d))| format!("{o}\t{d}\t{c}\n")).collect();
    lignes.sort();
    let note = remplace(&racine.join(REGISTRE), |f| f.write_all(lignes.concat().as_bytes())).and_then(|()| confirme(&racine));
    fait.and(note).map(|()| b)
}

fn a_jour(f: &AFaire, racine: &Path, registre: &HashMap<String, (u64, i64)>) -> bool {
    registre.get(&f.chemin) == Some(&(f.octets, f.date)) && fs::symlink_metadata(racine.join(&f.chemin)).is_ok_and(|m| m.len() == f.octets)
}

fn copie_tout(a_faire: &[AFaire], racine: &Path, jour: &str, registre: &mut HashMap<String, (u64, i64)>, b: &mut Bilan, suivi: &Suivi) -> io::Result<()> {
    let mut en_attente: Vec<(&AFaire, Option<PathBuf>)> = Vec::new();
    let mut octets = 0;
    for f in a_faire {
        if suivi.arrete() { return Err(ErrorKind::Interrupted.into()); }
        if !racine.is_dir() { return Err(io::Error::other("la clé a été retirée")); }
        let cible = racine.join(&f.chemin);
        if a_jour(f, racine, registre) {
            b.a_jour += 1;
            continue;
        }
        degage(racine, jour, &f.chemin)?;
        if let Some(d) = cible.parent() { fs::create_dir_all(d)?; }
        let provisoire = PathBuf::from(format!("{}{PARTIEL}", cible.display()));
        let copie = copie(&f.source, &provisoire, suivi);
        if copie.is_err() { let _ = fs::remove_file(&provisoire); }
        copie?;
        let avant = if fs::symlink_metadata(&cible).is_ok() { Some(range(racine, jour, &f.chemin, &cible)?) } else { None };
        fs::rename(&provisoire, &cible)?;
        en_attente.push((f, avant));
        octets += f.octets;
        if octets >= LOT {
            note(racine, &mut en_attente, registre, b)?;
            octets = 0;
        }
    }
    note(racine, &mut en_attente, registre, b)
}

/// Au registre seulement ce que la cle a confirme ; sinon, chaque version
/// d'avant reprend sa place.
fn note(racine: &Path, en_attente: &mut Vec<(&AFaire, Option<PathBuf>)>, registre: &mut HashMap<String, (u64, i64)>, b: &mut Bilan) -> io::Result<()> {
    if let Err(e) = confirme(racine) {
        for (f, avant) in en_attente.drain(..).rev() {
            let cible = racine.join(&f.chemin);
            let _ = match avant { Some(a) => fs::rename(a, cible), None => fs::remove_file(cible) };
        }
        return Err(e);
    }
    for (f, _) in en_attente.drain(..) {
        registre.insert(f.chemin.clone(), (f.octets, f.date));
        b.copies += 1;
    }
    Ok(())
}

/// La cle porte-t-elle tout ce que ce dossier contient ?
fn confirme(racine: &Path) -> io::Result<()> {
    File::open(racine)?.sync_all().map_err(|_| io::Error::other("la clé n'a pas tout enregistré (pleine, protégée ou retirée)"))
}

/// Un fichier devenu dossier depuis : l'ancien cede la place a ce dossier.
fn degage(racine: &Path, jour: &str, chemin: &str) -> io::Result<()> {
    for (i, _) in chemin.match_indices('/') {
        let ou = racine.join(&chemin[..i]);
        if fs::symlink_metadata(&ou).is_ok_and(|m| !m.is_dir()) { range(racine, jour, &chemin[..i], &ou)?; }
    }
    Ok(())
}

/// La version qu'on remplace, sous le jour de son remplacement.
fn range(racine: &Path, jour: &str, chemin: &str, cible: &Path) -> io::Result<PathBuf> {
    // Le meme jour, un fichier y porte peut-etre le nom d'un de ces dossiers.
    let mut suite = 1;
    let base = loop {
        let jour = if suite == 1 { jour.to_string() } else { format!("{jour} ({suite})") };
        let base = racine.join(REMPLACES).join(jour).join(chemin);
        match base.parent().map_or(Ok(()), fs::create_dir_all) {
            Ok(()) => break base,
            Err(e) if suite < 100 && matches!(e.kind(), ErrorKind::AlreadyExists | ErrorKind::NotADirectory) => suite += 1,
            Err(e) => return Err(e),
        }
    };
    let mut vers = base.clone();
    let mut n = 2;
    while fs::symlink_metadata(&vers).is_ok() {
        vers = PathBuf::from(format!("{} ({n})", base.display()));
        n += 1;
    }
    fs::rename(cible, &vers)?;
    Ok(vers)
}

fn remplace(cible: &Path, ecrit: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let provisoire = PathBuf::from(format!("{}{PARTIEL}", cible.display()));
    ecrit(&mut File::create(&provisoire)?)?;
    fs::rename(&provisoire, cible)
}

fn copie(source: &Path, cible: &Path, suivi: &Suivi) -> io::Result<()> {
    let (mut lu, mut ecrit) = (File::open(source)?, File::create(cible)?);
    let mut tampon = vec![0u8; 256 << 10];
    loop {
        if suivi.arrete() { return Err(ErrorKind::Interrupted.into()); }
        match lu.read(&mut tampon) {
            Ok(0) => return Ok(()),
            Ok(n) => { ecrit.write_all(&tampon[..n])?; suivi.avance(n as u64); }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Essai(PathBuf);
    impl Essai {
        fn neuf(nom: &str) -> Self {
            let d = std::env::temp_dir().join(format!("bo-sauve-{nom}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            for s in ["vrai/Projet", "Images", "cle"] { fs::create_dir_all(d.join(s)).unwrap(); }
            // Comme sur la machine : Documents est un lien.
            std::os::unix::fs::symlink(d.join("vrai"), d.join("Documents")).unwrap();
            Essai(d)
        }
        fn ecrit(&self, chemin: &str, contenu: &str) {
            let ou = self.0.join(chemin);
            fs::create_dir_all(ou.parent().unwrap()).unwrap();
            fs::write(ou, contenu).unwrap();
        }
        fn lit(&self, chemin: &str) -> String { fs::read_to_string(self.0.join("cle").join(DOSSIER).join(chemin)).unwrap_or_else(|e| format!("{e:?}")) }
        fn lance(&self, jour: &str) -> io::Result<Bilan> {
            let (sources, cle, jour) = ([("Documents", self.0.join("Documents")), ("Images", self.0.join("Images"))], self.0.join("cle"), jour.to_string());
            bo::Task::lance(move |s| sauvegarde(&sources, &cle, &jour, s)).unwrap().resultat().unwrap()
        }
    }
    impl Drop for Essai { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn seul_ce_qui_change_se_recopie_et_rien_ne_se_perd() {
        let e = Essai::neuf("suite");
        e.ecrit("vrai/lettre.txt", "un");
        e.ecrit("vrai/Projet/plan.txt", "plan");
        e.ecrit("Images/photo.jpg", "photo");
        let b = e.lance("2026-12-31").unwrap();
        assert_eq!((b.copies, b.a_jour, b.refuses), (3, 0, 0));
        assert_eq!((e.lit("Documents/lettre.txt"), e.lit("Documents/Projet/plan.txt"), e.lit("Images/photo.jpg")), ("un".into(), "plan".into(), "photo".into()));
        assert_eq!(e.lance("2026-12-31").unwrap(), Bilan { a_jour: 3, ..Bilan::default() });
        // Un fichier change, un autre disparait.
        e.ecrit("vrai/lettre.txt", "deux, plus long");
        fs::remove_file(e.0.join("Images/photo.jpg")).unwrap();
        let b = e.lance("2027-01-01").unwrap();
        assert_eq!((b.copies, b.a_jour), (1, 1));
        assert_eq!((e.lit("Documents/lettre.txt"), e.lit("Remplacés/2027-01-01/Documents/lettre.txt")), ("deux, plus long".into(), "un".into()));
        assert_eq!(e.lit("Images/photo.jpg"), "photo", "supprime ici, garde la-bas");
        // Deux remplacements le meme jour gardent les deux versions.
        e.ecrit("vrai/lettre.txt", "trois");
        e.lance("2027-01-01").unwrap();
        assert_eq!((e.lit("Remplacés/2027-01-01/Documents/lettre.txt"), e.lit("Remplacés/2027-01-01/Documents/lettre.txt (2)")), ("un".into(), "deux, plus long".into()));
        // La copie a disparu de la cle : elle revient, registre ou pas.
        fs::remove_file(e.0.join("cle").join(DOSSIER).join("Documents/Projet/plan.txt")).unwrap();
        assert_eq!(e.lance("2027-01-02").unwrap().copies, 1);
        assert_eq!(e.lit("Documents/Projet/plan.txt"), "plan");
    }

    #[test]
    fn un_fichier_devenu_dossier_et_l_inverse() {
        let e = Essai::neuf("change");
        e.ecrit("vrai/truc", "fichier");
        e.lance("2026-12-31").unwrap();
        fs::remove_file(e.0.join("vrai/truc")).unwrap();
        e.ecrit("vrai/truc/dedans.txt", "un");
        assert_eq!(e.lance("2026-12-31").unwrap().copies, 1);
        assert_eq!((e.lit("Documents/truc/dedans.txt"), e.lit("Remplacés/2026-12-31/Documents/truc")), ("un".into(), "fichier".into()));
        // Le meme jour, la suite trouve un fichier la ou il lui faut un dossier.
        e.ecrit("vrai/truc/dedans.txt", "deux, plus long");
        assert_eq!(e.lance("2026-12-31").unwrap().copies, 1);
        assert_eq!(e.lit("Remplacés/2026-12-31 (2)/Documents/truc/dedans.txt"), "un");
        fs::remove_dir_all(e.0.join("vrai/truc")).unwrap();
        e.ecrit("vrai/truc", "de nouveau fichier");
        assert_eq!(e.lance("2027-01-01").unwrap().copies, 1);
        assert_eq!((e.lit("Documents/truc"), e.lit("Remplacés/2027-01-01/Documents/truc/dedans.txt")), ("de nouveau fichier".into(), "deux, plus long".into()));
    }

    #[test]
    fn ce_qu_une_cle_refuse_est_dit_et_n_arrete_pas_le_reste() {
        let e = Essai::neuf("refus");
        for n in ["a:b.txt", "fin.", "Note.txt", "note.txt", "bon.txt"] { e.ecrit(&format!("vrai/{n}"), "x"); }
        std::os::unix::fs::symlink("/etc/passwd", e.0.join("vrai/lien")).unwrap();
        let b = e.lance("j").unwrap();
        assert_eq!((b.copies, b.refuses), (2, 3));
        assert_eq!(b.refus.as_ref().unwrap().0, "Documents/a:b.txt");
        assert!(b.phrase().contains("3 non copiés"), "{}", b.phrase());
        assert!(!e.0.join("cle").join(DOSSIER).join("Documents/lien").exists(), "un lien n'emmene rien d'ailleurs");
    }

    #[test]
    fn une_sauvegarde_ratee_garde_la_version_d_avant_et_reprend() {
        use std::os::unix::fs::PermissionsExt;
        let e = Essai::neuf("reprise");
        e.ecrit("vrai/a.txt", "un");
        e.ecrit("vrai/b.txt", "un");
        e.lance("j").unwrap();
        e.ecrit("vrai/a.txt", "deux !");
        e.ecrit("vrai/b.txt", "deux !");
        let b = e.0.join("vrai/b.txt");
        fs::set_permissions(&b, fs::Permissions::from_mode(0)).unwrap();
        if File::open(&b).is_err() {
            assert!(e.lance("j").is_err());
            assert_eq!((e.lit("Documents/a.txt"), e.lit("Documents/b.txt")), ("deux !".into(), "un".into()));
            assert!(!e.0.join("cle").join(DOSSIER).join("Documents/b.txt.partiel").exists());
        }
        fs::set_permissions(&b, fs::Permissions::from_mode(0o600)).unwrap();
        e.lance("j").unwrap();
        assert_eq!(e.lit("Documents/b.txt"), "deux !");
    }

    #[test]
    fn la_cle_est_le_premier_dossier_sous_media() {
        let m = Path::new("/media");
        assert_eq!(cle_de(Path::new("/media/VACANCES/Photos/ete"), m), Some("/media/VACANCES".into()));
        assert_eq!((cle_de(m, m), cle_de(Path::new("/tmp/x"), m)), (None, None));
        assert_eq!((date_civile(0), date_civile(19_782), date_civile(20_818)), ("1970-01-01".into(), "2024-02-29".into(), "2026-12-31".into()));
        assert_eq!(lit_registre("3\t5\ta\tb\nfaux\n"), HashMap::from([("a\tb".to_string(), (3, 5))]));
    }
}
