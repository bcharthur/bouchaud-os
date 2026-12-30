//! Ce que Fichiers fait au disque : lister, copier, deplacer, corbeille.
//!
//! Par les appels ordinaires du systeme, avec les droits de la personne : le
//! noyau verifie chaque acces. Aucune fonction n'ecrase un element existant,
//! et une copie interrompue ne laisse rien derriere elle.

use crate::modele::{self as f, Entree};
use bo::Suivi;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Un dossier plus profond est refuse : il se contient sans doute lui-meme.
const PROFONDEUR_MAX: usize = 64;
const MORCEAU: usize = 256 * 1024;

/// La raison d'un refus, en clair.
pub fn raison(e: &io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => "élément introuvable".into(),
        ErrorKind::PermissionDenied => "permission refusée".into(),
        ErrorKind::AlreadyExists => "un élément de ce nom existe déjà".into(),
        ErrorKind::DirectoryNotEmpty => "le dossier n'est pas vide".into(),
        ErrorKind::ReadOnlyFilesystem => "élément en lecture seule".into(),
        ErrorKind::StorageFull => "plus de place sur le disque".into(),
        ErrorKind::Interrupted => "arrêté".into(),
        _ => e.to_string(),
    }
}

/// Les elements de `dossier`, tries.
pub fn liste(dossier: &Path) -> io::Result<Vec<Entree>> {
    let mut v = Vec::new();
    for e in fs::read_dir(dossier)? {
        let e = e?;
        let nom = e.file_name().to_string_lossy().into_owned();
        // La corbeille s'ouvre par son raccourci, et son fichier des origines ne
        // regarde qu'elle : ni l'un ni l'autre n'est un document a montrer.
        if nom.starts_with(f::NOM_ORIGINES) || nom == f::NOM_CORBEILLE {
            continue;
        }
        // Un element parti entre-temps n'est simplement plus la ; un lien
        // casse se montre quand meme.
        let Ok(m) = fs::metadata(e.path()).or_else(|_| fs::symlink_metadata(e.path())) else { continue };
        v.push(Entree { nom, dossier: m.is_dir(), octets: if m.is_dir() { 0 } else { m.len() as usize } });
    }
    f::trie(&mut v);
    Ok(v)
}

/// Un dossier qu'on peut ouvrir ?
pub fn ouvrable(dossier: &Path) -> bool {
    fs::read_dir(dossier).is_ok()
}

fn noms(dossier: &Path) -> io::Result<Vec<String>> {
    fs::read_dir(dossier)?.map(|e| Ok(e?.file_name().to_string_lossy().into_owned())).collect()
}

/// Un nom libre dans `dossier`, derive de `nom` par `regle`.
fn libre(dossier: &Path, nom: &str, regle: fn(&str, &[&str]) -> String) -> io::Result<String> {
    let pris = noms(dossier)?;
    Ok(regle(nom, &pris.iter().map(String::as_str).collect::<Vec<_>>()))
}

fn nom_de(chemin: &Path) -> io::Result<String> {
    chemin.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or(ErrorKind::InvalidInput.into())
}

pub fn cree(dossier: &Path, est_dossier: bool) -> io::Result<String> {
    let nom = libre(dossier, if est_dossier { "Nouveau dossier" } else { "Nouveau fichier" }, f::nom_libre)?;
    if est_dossier {
        fs::create_dir(dossier.join(&nom))?;
    } else {
        File::create_new(dossier.join(&nom))?;
    }
    Ok(nom)
}

/// Renomme sans jamais remplacer (`RENAME_NOREPLACE`).
pub fn renomme(de: &Path, vers: &Path) -> io::Result<()> {
    extern "C" {
        fn syscall(numero: i64, ...) -> i64;
    }
    const RENAMEAT2: i64 = 316;
    const AT_FDCWD: i64 = -100;
    let (a, b) = (CString::new(de.as_os_str().as_bytes())?, CString::new(vers.as_os_str().as_bytes())?);
    // SAFETY : deux chaines terminees, vivantes pendant l'appel.
    let r = unsafe { syscall(RENAMEAT2, AT_FDCWD, a.as_ptr(), AT_FDCWD, b.as_ptr(), 1i64) };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// `dossier` est-il `chemin`, ou dedans ?
fn dans(dossier: &Path, chemin: &Path) -> io::Result<bool> {
    Ok(fs::canonicalize(dossier)?.starts_with(fs::canonicalize(chemin)?))
}

fn refuse_dans_lui_meme(src: &Path, dossier: &Path) -> io::Result<()> {
    if fs::symlink_metadata(src)?.is_dir() && dans(dossier, src)? {
        return Err(io::Error::other("un dossier ne peut pas entrer dans lui-même"));
    }
    Ok(())
}

/// Copie `src` et tout ce qu'il contient dans `dossier` ; rend le nom pris.
pub fn copie(src: &Path, dossier: &Path, suivi: &Suivi) -> io::Result<String> {
    refuse_dans_lui_meme(src, dossier)?;
    let nom = libre(dossier, &nom_de(src)?, f::nom_copie)?;
    let cible = dossier.join(&nom);
    // Quelqu'un d'autre a pu prendre ce nom : alors rien n'est a nous.
    if fs::symlink_metadata(&cible).is_ok() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    if let Err(e) = copie_arbre(src, &cible, suivi, 0) {
        if e.kind() != ErrorKind::AlreadyExists {
            let _ = supprime(&cible);
        }
        return Err(e);
    }
    Ok(nom)
}

fn copie_arbre(src: &Path, cible: &Path, suivi: &Suivi, profondeur: usize) -> io::Result<()> {
    if suivi.arrete() {
        return Err(ErrorKind::Interrupted.into());
    }
    if profondeur > PROFONDEUR_MAX {
        return Err(io::Error::other("dossiers trop imbriqués"));
    }
    let m = fs::symlink_metadata(src)?;
    if m.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(src)?, cible);
    }
    if m.is_dir() {
        // Inscriptible le temps de la remplir ; ses vrais droits a la fin.
        fs::DirBuilder::new().mode(0o700).create(cible)?;
        for e in fs::read_dir(src)? {
            let e = e?;
            copie_arbre(&e.path(), &cible.join(e.file_name()), suivi, profondeur + 1)?;
        }
    } else if m.is_file() {
        let mut lu = File::open(src)?;
        let mut ecrit = OpenOptions::new().write(true).create_new(true).mode(0o600).open(cible)?;
        let mut tampon = vec![0u8; MORCEAU];
        loop {
            if suivi.arrete() {
                return Err(ErrorKind::Interrupted.into());
            }
            let n = match lu.read(&mut tampon) {
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if n == 0 {
                break;
            }
            ecrit.write_all(&tampon[..n])?;
            suivi.avance(n as u64);
        }
    } else {
        return Err(io::Error::other("contient un élément qui n'est ni un fichier ni un dossier"));
    }
    fs::set_permissions(cible, fs::Permissions::from_mode(m.permissions().mode() & 0o777))
}

/// Deplace `src` dans `dossier` ; rend le nom pris.
pub fn deplace(src: &Path, dossier: &Path, suivi: &Suivi) -> io::Result<String> {
    refuse_dans_lui_meme(src, dossier)?;
    let nom = libre(dossier, &nom_de(src)?, f::nom_copie)?;
    match renomme(src, &dossier.join(&nom)) {
        Ok(()) => Ok(nom),
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            let nom = copie(src, dossier, suivi)?;
            // L'original ne part qu'une fois la copie entiere sur le disque.
            File::open(dossier.join(&nom))?.sync_all()?;
            supprime(src)?;
            Ok(nom)
        }
        Err(e) => Err(e),
    }
}

/// Supprime `chemin` et tout ce qu'il contient, sans suivre les liens.
pub fn supprime(chemin: &Path) -> io::Result<()> {
    supprime_arbre(chemin, 0)
}

fn supprime_arbre(chemin: &Path, profondeur: usize) -> io::Result<()> {
    if profondeur > PROFONDEUR_MAX {
        return Err(io::Error::other("dossiers trop imbriqués"));
    }
    if !fs::symlink_metadata(chemin)?.is_dir() {
        return fs::remove_file(chemin);
    }
    // La liste entiere d'abord : on ne modifie pas un dossier qu'on lit.
    let contenu: Vec<PathBuf> = fs::read_dir(chemin)?.map(|e| Ok(e?.path())).collect::<io::Result<_>>()?;
    for c in contenu {
        supprime_arbre(&c, profondeur + 1)?;
    }
    fs::remove_dir(chemin)
}

/// Supprime un fichier ou un dossier VIDE.
pub fn supprime_un(chemin: &Path) -> io::Result<()> {
    if fs::symlink_metadata(chemin)?.is_dir() { fs::remove_dir(chemin) } else { fs::remove_file(chemin) }
}

// ─── Corbeille ─────────────────────────────────────────────────────────────

/// La corbeille d'un compte : le dossier `.corbeille` de son dossier
/// personnel. Le fichier `.origines` y retient d'ou vient chaque element.
pub struct Corbeille {
    accueil: PathBuf,
    pub dossier: PathBuf,
}

impl Corbeille {
    pub fn de(accueil: &Path) -> Self {
        Self { accueil: accueil.into(), dossier: accueil.join(f::NOM_CORBEILLE) }
    }

    fn origines(&self) -> io::Result<String> {
        match fs::read(self.dossier.join(f::NOM_ORIGINES)) {
            Ok(o) => Ok(String::from_utf8_lossy(&o).into_owned()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(e),
        }
    }

    /// Le nouveau texte remplace l'ancien d'un coup : jamais a moitie ecrit.
    fn ecris_origines(&self, texte: &str) -> io::Result<()> {
        let neuf = self.dossier.join(format!("{}.neuf", f::NOM_ORIGINES));
        fs::write(&neuf, texte)?;
        fs::rename(neuf, self.dossier.join(f::NOM_ORIGINES))
    }

    pub fn jette(&self, chemin: &Path) -> io::Result<()> {
        match fs::DirBuilder::new().mode(0o700).create(&self.dossier) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        refuse_dans_lui_meme(chemin, &self.dossier)?;
        let nom = libre(&self.dossier, &nom_de(chemin)?, f::nom_copie)?;
        // L'origine d'abord : interrompu entre les deux, il reste une ligne de
        // trop, jamais un element dont on ne sait plus d'ou il vient.
        self.ecris_origines(&f::origines_note(&self.origines()?, &nom, &chemin.to_string_lossy()))?;
        match renomme(chemin, &self.dossier.join(&nom)) {
            Err(e) if e.kind() == ErrorKind::CrossesDevices =>
                Err(io::Error::other("cet élément est sur un autre disque : supprimez-le définitivement")),
            r => r,
        }
    }

    /// Remet `nom` ou il etait. Rend le nom repris, et si l'origine avait
    /// disparu (il revient alors a l'accueil).
    pub fn restaure(&self, nom: &str) -> io::Result<(String, bool)> {
        let origines = self.origines()?;
        let (dossier, nom_origine) = f::origine_de(&origines, nom).map(f::dossier_et_nom)
            .unwrap_or((self.accueil.to_str().unwrap_or("/"), nom));
        let existe = Path::new(dossier).is_dir();
        let dossier = if existe { Path::new(dossier) } else { &self.accueil };
        let cible = libre(dossier, nom_origine, f::nom_copie)?;
        renomme(&self.dossier.join(nom), &dossier.join(&cible))?;
        self.ecris_origines(&f::origines_oublie(&origines, nom))?;
        Ok((cible, !existe))
    }

    /// Supprime tout le contenu : (supprimes, refuses).
    pub fn vide(&self, suivi: &Suivi) -> io::Result<(usize, usize)> {
        let mut origines = self.origines()?;
        let (mut supprimes, mut refuses) = (0, 0);
        for e in liste(&self.dossier)? {
            if suivi.arrete() {
                break;
            }
            if supprime(&self.dossier.join(&e.nom)).is_ok() {
                supprimes += 1;
                origines = f::origines_oublie(&origines, &e.nom);
            } else {
                refuses += 1;
            }
        }
        self.ecris_origines(&origines)?;
        Ok((supprimes, refuses))
    }
}

/// BOUCHAUD_AVANT_V1 : recopie `src`, un element d'un etat d'avant, a `cible`, ou
/// il etait. Ce qui s'y trouve aujourd'hui va d'abord a la corbeille : remettre se
/// defait aussi. Une copie qui echoue le ramene.
pub fn remet(src: &Path, cible: &Path, corbeille: &Corbeille, suivi: &Suivi) -> io::Result<bool> {
    let dossier = cible.parent().ok_or(ErrorKind::NotFound)?;
    fs::create_dir_all(dossier)?;
    // D'abord a cote, sous un nom libre : rien ne bouge si la copie echoue.
    let neuf = dossier.join(copie(src, dossier, suivi)?);
    if neuf == cible {
        return Ok(false);
    }
    corbeille.jette(cible).and_then(|()| renomme(&neuf, cible)).inspect_err(|_| { let _ = supprime(&neuf); })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un dossier d'essai neuf, retire a la fin.
    struct Essai(PathBuf);
    impl Essai {
        fn neuf(nom: &str) -> Essai {
            let d = std::env::temp_dir().join(format!("fichiers-{nom}-{}", std::process::id()));
            let _ = supprime(&d);
            fs::create_dir(&d).unwrap();
            Essai(d)
        }
        fn fichier(&self, chemin: &str, contenu: &str) -> PathBuf {
            let p = self.0.join(chemin);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, contenu).unwrap();
            p
        }
        fn noms(&self, dossier: &str) -> Vec<String> {
            liste(&self.0.join(dossier)).unwrap().into_iter().map(|e| e.nom).collect()
        }
    }
    impl Drop for Essai {
        fn drop(&mut self) { let _ = supprime(&self.0); }
    }

    #[test]
    fn une_copie_reprend_tout_l_arbre_et_ne_remplace_rien() {
        let e = Essai::neuf("copie");
        e.fichier("a/b/c.txt", "trois");
        let script = e.fichier("a/outil.sh", "x");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o750)).unwrap();
        std::os::unix::fs::symlink("b/c.txt", e.0.join("a/lien")).unwrap();
        let s = Suivi::default();
        assert_eq!(copie(&e.0.join("a"), &e.0, &s).unwrap(), "a (copie)");
        assert_eq!(copie(&e.0.join("a"), &e.0, &s).unwrap(), "a (copie 2)");
        assert_eq!(e.noms("a (copie)"), ["b", "lien", "outil.sh"]);
        assert_eq!(fs::read_to_string(e.0.join("a (copie)/b/c.txt")).unwrap(), "trois");
        assert_eq!(fs::read_link(e.0.join("a (copie)/lien")).unwrap(), Path::new("b/c.txt"));
        assert_eq!(fs::metadata(e.0.join("a (copie)/outil.sh")).unwrap().permissions().mode() & 0o777, 0o750);
        assert_eq!(s.fait(), 12);
    }

    #[test]
    fn un_dossier_n_entre_pas_dans_lui_meme() {
        let e = Essai::neuf("boucle");
        e.fichier("a/b/c.txt", "x");
        for operation in [copie, deplace] {
            assert!(operation(&e.0.join("a"), &e.0.join("a/b"), &Suivi::default()).is_err());
            assert!(operation(&e.0.join("a"), &e.0.join("a"), &Suivi::default()).is_err());
        }
        assert_eq!(e.noms("a/b"), ["c.txt"]);
    }

    #[test]
    fn une_copie_arretee_ou_refusee_ne_laisse_rien() {
        let e = Essai::neuf("arret");
        e.fichier("a/b.txt", "x");
        // Un tube nomme n'est ni un fichier ni un dossier : la copie echoue
        // apres avoir commence.
        let _ecoute = std::os::unix::net::UnixListener::bind(e.0.join("a/z")).unwrap();
        fs::create_dir(e.0.join("cible")).unwrap();
        assert!(copie(&e.0.join("a"), &e.0.join("cible"), &Suivi::default()).is_err());
        assert!(e.noms("cible").is_empty());

        let t = bo::Task::lance({
            let (a, c) = (e.0.join("a/b.txt"), e.0.join("cible"));
            move |s| { while !s.arrete() { std::thread::yield_now(); } copie(&a, &c, s).map_err(|e| e.kind()) }
        }).unwrap();
        t.arrete();
        assert_eq!(t.resultat(), Some(Err(ErrorKind::Interrupted)));
        assert!(e.noms("cible").is_empty());
    }

    #[test]
    fn renommer_ne_remplace_jamais_un_autre_element() {
        let e = Essai::neuf("renomme");
        let (a, b) = (e.fichier("a", "A"), e.fichier("b", "B"));
        assert_eq!(renomme(&a, &b).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");
        renomme(&a, &e.0.join("c")).unwrap();
        assert_eq!(e.noms(""), ["b", "c"]);
    }

    #[test]
    fn la_corbeille_rend_chaque_element_a_sa_place() {
        let e = Essai::neuf("corbeille");
        let c = Corbeille::de(&e.0);
        c.jette(&e.fichier("d/note.txt", "un")).unwrap();
        c.jette(&e.fichier("d/note.txt", "deux")).unwrap();
        assert_eq!(e.noms(f::NOM_CORBEILLE), ["note.txt", "note.txt (copie)"], "les origines restent cachees");
        assert_eq!(fs::metadata(&c.dossier).unwrap().permissions().mode() & 0o777, 0o700);

        assert_eq!(c.restaure("note.txt (copie)").unwrap(), ("note.txt".into(), false));
        assert_eq!(fs::read_to_string(e.0.join("d/note.txt")).unwrap(), "deux");
        supprime(&e.0.join("d")).unwrap();
        assert_eq!(c.restaure("note.txt").unwrap(), ("note.txt".into(), true), "origine disparue : l'accueil");
        assert_eq!(fs::read_to_string(e.0.join("note.txt")).unwrap(), "un");

        c.jette(&e.0.join("note.txt")).unwrap();
        assert!(c.jette(&c.dossier).is_err(), "la corbeille ne se jette pas elle-meme");
        assert_eq!(c.vide(&Suivi::default()).unwrap(), (1, 0));
        assert!(e.noms(f::NOM_CORBEILLE).is_empty());
        assert_eq!(c.origines().unwrap(), "");
    }

    #[test]
    fn remettre_un_etat_d_avant_se_defait_a_la_corbeille() {
        let e = Essai::neuf("avant");
        let c = Corbeille::de(&e.0);
        let (src, suivi) = (e.fichier("jour/projet/note.txt", "hier"), Suivi::default());
        let cible = e.0.join("projet/note.txt");
        // Tout avait disparu, dossier compris.
        assert!(!remet(&src, &cible, &c, &suivi).unwrap());
        assert_eq!(fs::read_to_string(&cible).unwrap(), "hier");
        fs::write(&cible, "aujourd'hui").unwrap();
        assert!(remet(&src, &cible, &c, &suivi).unwrap());
        assert_eq!(fs::read_to_string(&cible).unwrap(), "hier");
        assert_eq!(e.noms("projet"), ["note.txt"], "aucune copie ne traine");
        assert_eq!(fs::read_to_string(c.dossier.join("note.txt")).unwrap(), "aujourd'hui");
        // Un dossier entier, pareil.
        assert!(remet(&e.0.join("jour/projet"), &e.0.join("projet"), &c, &suivi).unwrap());
        assert_eq!(fs::read_to_string(c.dossier.join("projet/note.txt")).unwrap(), "hier");
        // Une source illisible ne coute rien a ce qui est en place.
        assert!(remet(&e.0.join("jour/absent"), &cible, &c, &suivi).is_err());
        assert_eq!(fs::read_to_string(&cible).unwrap(), "hier");
    }

    #[test]
    fn supprimer_un_lien_ne_touche_pas_ce_qu_il_designe() {
        let e = Essai::neuf("lien");
        e.fichier("vrai/a.txt", "x");
        std::os::unix::fs::symlink(e.0.join("vrai"), e.0.join("lien")).unwrap();
        supprime(&e.0.join("lien")).unwrap();
        assert_eq!(e.noms(""), ["vrai"]);
        assert_eq!(e.noms("vrai"), ["a.txt"]);
        assert_eq!(supprime_un(&e.0.join("vrai")).unwrap_err().kind(), ErrorKind::DirectoryNotEmpty);
    }
}
