//! BOUCHAUD_OUTILS_RING3_V1 -- les commandes de fichiers du shell : `ls`, `cat`,
//! `cp`, `grep`... Un programme ordinaire, avec les droits de la personne : une
//! panne ici arrete une commande, pas la machine.
//!
//! `outils COMMANDE [arguments]`. Construit par `build.rs` et pose dans `/bin` au
//! demarrage : ces commandes existent meme sans disque.
extern crate alloc;

use std::collections::VecDeque;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, IsTerminal, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

mod parcours;

const MORCEAU: usize = 64 * 1024;
const TREE_LIGNES_MAX: usize = 8192;
const FIND_OCTETS_MAX: usize = 1 << 20;
const NOEUDS_MAX: usize = 1 << 18;

/// Ce qu'une commande dit quand elle ne peut pas ; le code 1 suit.
type Fait = Result<i32, String>;

fn raison(e: &io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => "introuvable".into(),
        ErrorKind::PermissionDenied => "permission denied".into(),
        ErrorKind::AlreadyExists => "existe deja".into(),
        ErrorKind::NotADirectory => "pas un dossier".into(),
        ErrorKind::IsADirectory => "dossier".into(),
        ErrorKind::DirectoryNotEmpty => "dossier non vide".into(),
        ErrorKind::ReadOnlyFilesystem => "lecture seule".into(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "plus de place".into(),
        ErrorKind::InvalidFilename => "nom invalide".into(),
        _ => e.to_string(),
    }
}

/// Une sortie fermee (`find / | head`) arrete la commande, sans bruit.
fn dit(o: &mut dyn Write, octets: &[u8]) {
    if let Err(e) = o.write_all(octets) {
        std::process::exit(if e.kind() == ErrorKind::BrokenPipe { 141 } else { 1 });
    }
}

fn ligne(o: &mut dyn Write, octets: &[u8]) {
    dit(o, octets);
    dit(o, b"\n");
}

fn droits(m: &Metadata) -> String {
    let mut s = String::from(if m.is_dir() { "d" } else { "-" });
    for (i, c) in "rwxrwxrwx".chars().enumerate() {
        s.push(if m.mode() & (0o400 >> i) != 0 { c } else { '-' });
    }
    s
}

fn montre(o: &mut dyn Write, nom: &[u8], m: &Metadata, long: bool) {
    if long { dit(o, format!("{} {}:{} {:>4} ", droits(m), m.uid(), m.gid(), m.len()).as_bytes()); }
    dit(o, nom);
    dit(o, if m.is_dir() { b"/\n" } else { b"\n" });
}

fn dernier(chemin: &Path) -> Vec<u8> {
    chemin.file_name().map_or_else(|| b"/".to_vec(), |n| n.as_bytes().to_vec())
}

fn ls(o: &mut dyn Write, mots: &[String]) -> Fait {
    let long = mots.first().is_some_and(|m| m == "-l");
    let noms = &mots[long as usize..];
    if noms.len() > 1 {
        let mut statut = 0;
        for n in noms {
            match fs::symlink_metadata(n) {
                Ok(m) => montre(o, &dernier(Path::new(n)), &m, long),
                Err(e) => { eprintln!("ls: {}: {}", n, raison(&e)); statut = 1; }
            }
        }
        return Ok(statut);
    }
    let chemin = Path::new(noms.first().map_or(".", String::as_str));
    let m = fs::metadata(chemin).map_err(|e| raison(&e))?;
    if !m.is_dir() {
        montre(o, &dernier(chemin), &m, long);
        return Ok(0);
    }
    for e in fs::read_dir(chemin).map_err(|e| raison(&e))? {
        let e = e.map_err(|e| raison(&e))?;
        // Efface entre-temps : il n'est plus la.
        if let Ok(m) = fs::symlink_metadata(e.path()) { montre(o, e.file_name().as_bytes(), &m, long); }
    }
    Ok(0)
}

/// Un instantane de ce qui est sous `depart`, pour `parcours`.
struct Vu { noeuds: Vec<(String, usize, bool, bool)>, depart: usize, coupe: bool }

impl parcours::Arbre for Vu {
    fn taille(&self) -> usize { self.noeuds.len() }
    fn utilise(&self, _: usize) -> bool { true }
    fn parent(&self, i: usize) -> usize { self.noeuds[i].1 }
    fn dossier(&self, i: usize) -> bool { self.noeuds[i].2 }
    fn nom(&self, i: usize) -> &str { &self.noeuds[i].0 }
    fn lisible(&self, i: usize) -> bool { self.noeuds[i].3 }
}

fn releve(chemin: &str) -> Result<(PathBuf, Vu), String> {
    let racine = fs::canonicalize(chemin).map_err(|e| raison(&e))?;
    let mut noeuds = vec![(String::new(), 0, true, true)];
    for c in racine.components().skip(1) {
        noeuds.push((c.as_os_str().to_string_lossy().into_owned(), noeuds.len() - 1, true, true));
    }
    let depart = noeuds.len() - 1;
    noeuds[depart].2 = racine.is_dir();
    let mut coupe = false;
    let mut a_lire = if noeuds[depart].2 { vec![(depart, racine.clone())] } else { Vec::new() };
    while let Some((i, ou)) = a_lire.pop() {
        let Ok(entrees) = fs::read_dir(&ou) else { noeuds[i].3 = false; continue };
        for e in entrees.flatten() {
            if noeuds.len() >= NOEUDS_MAX { coupe = true; a_lire.clear(); break; }
            // Un lien ne se suit pas : il peut remonter.
            let dossier = e.file_type().is_ok_and(|t| t.is_dir());
            noeuds.push((e.file_name().to_string_lossy().into_owned(), i, dossier, true));
            if dossier { a_lire.push((noeuds.len() - 1, e.path())); }
        }
    }
    Ok((racine, Vu { noeuds, depart, coupe }))
}

fn tree(o: &mut dyn Write, mots: &[String]) -> Fait {
    let chemin = mots.first().map_or(".", String::as_str);
    let (racine, vu) = releve(chemin).map_err(|e| format!("{chemin}: {e}"))?;
    let (lignes, tronque) = parcours::lignes_arbre(&vu, vu.depart, TREE_LIGNES_MAX);
    ligne(o, racine.as_os_str().as_bytes());
    let mut refus = false;
    for l in &lignes {
        refus |= l.refuse;
        let nom = if l.refuse { "[permission denied]" } else { &l.nom };
        ligne(o, format!("{}|- {}{}", parcours::prefixe(l.profondeur), nom, if l.dossier { "/" } else { "" }).as_bytes());
    }
    let tronque = tronque || vu.coupe;
    if tronque { ligne(o, format!("tree: sortie tronquee a {} lignes", TREE_LIGNES_MAX).as_bytes()); }
    Ok((refus || tronque) as i32)
}

fn find(o: &mut dyn Write, mots: &[String]) -> Fait {
    let chemin = mots.first().map_or(".", String::as_str);
    let (_, vu) = releve(chemin).map_err(|e| format!("{chemin}: {e}"))?;
    let r = parcours::parcours(&vu, vu.depart, mots.get(1).map(String::as_str), FIND_OCTETS_MAX);
    for c in &r.chemins { ligne(o, c.as_bytes()); }
    for c in &r.refus { ligne(o, format!("find: {c}: permission refusee").as_bytes()); }
    let tronque = r.tronque || vu.coupe;
    if tronque { ligne(o, format!("find: sortie tronquee a {} octets", FIND_OCTETS_MAX).as_bytes()); }
    Ok((!r.refus.is_empty() || tronque) as i32)
}

/// Le fichier nomme, ou ce que l'etage d'avant a ecrit.
fn entree(nom: Option<&String>) -> Result<BufReader<Box<dyn Read>>, String> {
    let Some(nom) = nom else { return Ok(BufReader::new(Box::new(io::stdin()))) };
    let f = File::open(nom).map_err(|e| raison(&e))?;
    if f.metadata().is_ok_and(|m| m.is_dir()) { return Err("pas un fichier".into()); }
    Ok(BufReader::with_capacity(MORCEAU, Box::new(f)))
}

/// Chaque ligne, sans sa fin ; `faux` arrete.
fn lignes(mut r: impl BufRead, mut f: impl FnMut(&[u8]) -> bool) -> Result<(), String> {
    let mut l = Vec::new();
    loop {
        l.clear();
        if r.read_until(b'\n', &mut l).map_err(|e| raison(&e))? == 0 { return Ok(()); }
        if l.last() == Some(&b'\n') { l.pop(); }
        if l.last() == Some(&b'\r') { l.pop(); }
        if !f(&l) { return Ok(()); }
    }
}

fn cat(o: &mut dyn Write, mots: &[String]) -> Fait {
    // Sur un ecran, l'invite ne se colle pas a la derniere ligne. Vers un tube ou un
    // fichier, pas un octet de plus.
    let ecran = io::stdout().is_terminal();
    let mut copie = |mut r: Box<dyn Read>| -> Result<(), String> {
        let mut tampon = vec![0u8; MORCEAU];
        let mut fin = b'\n';
        loop {
            let n = match r.read(&mut tampon[..MORCEAU - 1]) {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                lu => lu.map_err(|e| raison(&e))?,
            };
            if n == 0 { break; }
            fin = tampon[n - 1];
            dit(o, &tampon[..n]);
        }
        if ecran && fin != b'\n' { dit(o, b"\n"); }
        // Dans l'ordre des noms, avec ce qui se dit de travers.
        let _ = o.flush();
        Ok(())
    };
    if mots.is_empty() {
        copie(Box::new(io::stdin()))?;
        return Ok(0);
    }
    chacun("cat", mots, |nom| {
        let f = File::open(nom).map_err(|e| raison(&e))?;
        if f.metadata().is_ok_and(|m| m.is_dir()) { return Err("dossier".into()); }
        copie(Box::new(f))
    })
}

/// La meme chose pour chaque nom : ceux qui restent sont faits quand l'un manque.
fn chacun(commande: &str, noms: &[String], mut f: impl FnMut(&String) -> Result<(), String>) -> Fait {
    if noms.is_empty() { return Err("il manque un nom".into()); }
    if let Some(option) = noms.iter().find(|n| n.len() > 1 && n.starts_with('-') && noms.len() > 1) {
        return Err(format!("option inconnue : {option}"));
    }
    let mut statut = 0;
    for n in noms {
        if let Err(e) = f(n) {
            if noms.len() > 1 { eprintln!("{commande}: {n}: {e}") } else { eprintln!("{commande}: {e}") }
            statut = 1;
        }
    }
    Ok(statut)
}

fn touch(nom: &String) -> Result<(), String> {
    let f = OpenOptions::new().append(true).create(true).open(nom).map_err(|e| raison(&e))?;
    let _ = f.set_modified(std::time::SystemTime::now());
    Ok(())
}

fn rm(nom: &String) -> Result<(), String> {
    if fs::symlink_metadata(nom).map_err(|e| raison(&e))?.is_dir() { return Err("pas un fichier".into()); }
    fs::remove_file(nom).map_err(|e| raison(&e))
}

fn rmdir(nom: &String) -> Result<(), String> { fs::remove_dir(nom).map_err(|e| raison(&e)) }

/// `write` remplace, `append` ajoute ; le fichier existe deja.
fn ecrit(mots: &[String], ajoute: bool) -> Fait {
    let [nom, texte] = mots else { return Err("un fichier, puis un texte".into()) };
    let mut f = OpenOptions::new().write(true).append(ajoute).truncate(!ajoute).open(nom).map_err(|e| raison(&e))?;
    f.write_all(texte.as_bytes()).map_err(|e| raison(&e))?;
    Ok(0)
}

fn deux(mots: &[String]) -> Result<(&Path, PathBuf), String> {
    let [de, vers] = mots else { return Err("une source et une destination, rien de plus".into()) };
    let (de, vers) = (Path::new(de), Path::new(vers));
    // Vers un dossier : sous le meme nom, dedans.
    let vers = match de.file_name() {
        Some(nom) if vers.is_dir() => vers.join(nom),
        _ => vers.to_path_buf(),
    };
    Ok((de, vers))
}

fn le_meme(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

fn copie(de: &Path, vers: &Path) -> Result<(), String> {
    let mut lu = File::open(de).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => "permission denied (source)".into(),
        _ => raison(&e),
    })?;
    let m = lu.metadata().map_err(|e| raison(&e))?;
    if !m.is_file() { return Err("source invalide".into()); }
    if le_meme(de, vers) { return Err("source et destination sont le meme fichier".into()); }
    let neuf = fs::symlink_metadata(vers).is_err();
    let mut options = OpenOptions::new();
    options.write(true).mode(0o600);
    if neuf { options.create_new(true); } else { options.truncate(true); }
    let mut ecrit = options.open(vers).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => "permission denied (destination)".into(),
        _ => raison(&e),
    })?;
    let fait = io::copy(&mut lu, &mut ecrit).map_err(|e| raison(&e)).and_then(|n| {
        if n < m.len() { return Err("lecture incomplete".into()); }
        if neuf { ecrit.set_permissions(fs::Permissions::from_mode(m.mode() & 0o777)).map_err(|e| raison(&e))?; }
        Ok(())
    });
    // Une moitie de copie ne passe pas pour le fichier.
    if fait.is_err() && neuf { let _ = fs::remove_file(vers); }
    fait
}

fn mv(mots: &[String]) -> Fait {
    let (de, vers) = deux(mots)?;
    fs::symlink_metadata(de).map_err(|e| raison(&e))?;
    if fs::symlink_metadata(&vers).is_ok() { return Err("destination existe deja".into()); }
    match fs::rename(de, &vers) {
        // Un autre volume : copier, puis retirer l'original.
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            copie(de, &vers)?;
            fs::remove_file(de).map_err(|e| raison(&e))?;
        }
        r => r.map_err(|e| raison(&e))?,
    }
    Ok(0)
}

fn stat(o: &mut dyn Write, mots: &[String]) -> Fait {
    let nom = mots.first().ok_or("il manque un nom")?;
    let m = fs::metadata(nom).map_err(|e| raison(&e))?;
    let chemin = fs::canonicalize(nom).map_err(|e| raison(&e))?;
    dit(o, b"path: ");
    ligne(o, chemin.as_os_str().as_bytes());
    dit(o, format!("type: {}\nmode: {}  octal={:o}\nuid: {}\ngid: {}\nsize: {}\n", if m.is_dir() { "directory" } else { "file" },
        droits(&m), m.mode() & 0o7777, m.uid(), m.gid(), m.len()).as_bytes());
    Ok(0)
}

/// `755`, ou `u+w`, `go-r`, `+x`, `a=rx`.
fn mode(avant: u32, voulu: &str) -> Option<u32> {
    if !voulu.is_empty() && voulu.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return u32::from_str_radix(voulu, 8).ok().filter(|m| *m <= 0o7777);
    }
    let i = voulu.find(['+', '-', '='])?;
    let mut groupes = 0;
    for c in voulu[..i].chars() {
        groupes |= match c { 'u' => 0o700, 'g' => 0o070, 'o' => 0o007, 'a' => 0o777, _ => return None };
    }
    if groupes == 0 { groupes = 0o777; }
    let mut droits = 0;
    for c in voulu[i + 1..].chars() {
        droits |= match c { 'r' => 0o444, 'w' => 0o222, 'x' => 0o111, _ => return None };
    }
    Some(match voulu.as_bytes()[i] {
        b'+' => avant | droits & groupes,
        b'-' => avant & !(droits & groupes),
        _ => avant & !groupes | droits & groupes,
    })
}

fn chmod(mots: &[String]) -> Fait {
    let [voulu, nom] = mots else { return Err("usage: chmod <octal|+x|u+w|go-r|...> <path>".into()) };
    let m = fs::metadata(nom).map_err(|e| raison(&e))?;
    let neuf = mode(m.mode() & 0o7777, voulu).ok_or("mode invalide")?;
    fs::set_permissions(nom, fs::Permissions::from_mode(neuf)).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => "operation non permise".into(),
        _ => raison(&e),
    })?;
    Ok(0)
}

fn grep(o: &mut dyn Write, mots: &[String]) -> Fait {
    let motif = mots.first().ok_or("usage: grep <motif> [fichier]")?.as_bytes();
    let mut trouve = false;
    lignes(entree(mots.get(1))?, |l| {
        if motif.is_empty() || l.windows(motif.len()).any(|w| w == motif) { ligne(o, l); trouve = true; }
        true
    })?;
    Ok(!trouve as i32)
}

fn wc(o: &mut dyn Write, mots: &[String]) -> Fait {
    let mut r = entree(mots.first())?;
    let (mut nb_lignes, mut nb_mots, mut octets, mut fin, mut blanc) = (0u64, 0u64, 0u64, b'\n', true);
    loop {
        let t = r.fill_buf().map_err(|e| raison(&e))?;
        let Some(&dernier) = t.last() else { break };
        for b in t {
            nb_lignes += (*b == b'\n') as u64;
            let vide = b.is_ascii_whitespace();
            nb_mots += (blanc && !vide) as u64;
            blanc = vide;
        }
        (fin, octets) = (dernier, octets + t.len() as u64);
        let n = t.len();
        r.consume(n);
    }
    ligne(o, format!("{:>6} {:>6} {:>6}", nb_lignes + (fin != b'\n') as u64, nb_mots, octets).as_bytes());
    Ok(0)
}

/// `-n N`, puis le fichier.
fn combien(mots: &[String]) -> Result<(usize, Option<&String>), String> {
    if mots.first().is_some_and(|m| m == "-n") {
        let n = mots.get(1).and_then(|n| n.parse().ok()).ok_or("-n : un nombre de lignes")?;
        return Ok((n, mots.get(2)));
    }
    Ok((10, mots.first()))
}

fn head(o: &mut dyn Write, mots: &[String]) -> Fait {
    let (n, fichier) = combien(mots)?;
    let mut vues = 0;
    lignes(entree(fichier)?, |l| {
        if vues < n { ligne(o, l); }
        vues += 1;
        vues < n
    })?;
    Ok(0)
}

fn tail(o: &mut dyn Write, mots: &[String]) -> Fait {
    let (n, fichier) = combien(mots)?;
    let mut fin: VecDeque<Vec<u8>> = VecDeque::new();
    lignes(entree(fichier)?, |l| {
        fin.push_back(l.to_vec());
        if fin.len() > n { fin.pop_front(); }
        true
    })?;
    for l in &fin { ligne(o, l); }
    Ok(0)
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn les_droits_se_disent_en_chiffres_ou_en_lettres() {
        assert_eq!(mode(0o644, "755"), Some(0o755));
        assert_eq!(mode(0o644, "+x"), Some(0o755));
        assert_eq!(mode(0o755, "go-rx"), Some(0o700));
        assert_eq!(mode(0o777, "o=r"), Some(0o774));
        assert_eq!(mode(0o644, "a=rw"), Some(0o666));
        for faux in ["", "x", "z+x", "+q", "77777", "999"] { assert_eq!(mode(0o644, faux), None, "{faux}"); }
    }

    #[test]
    fn une_copie_ratee_ou_sur_elle_meme_ne_detruit_rien() {
        let d = std::env::temp_dir().join(format!("outils-{}", std::process::id()));
        fs::create_dir_all(d.join("dedans")).unwrap();
        let (a, b) = (d.join("a"), d.join("b"));
        fs::write(&a, vec![7u8; 300_000]).unwrap();
        assert!(copie(&a, &a).is_err() && fs::metadata(&a).unwrap().len() == 300_000);
        copie(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), vec![7u8; 300_000]);
        fs::write(&a, b"court").unwrap();
        copie(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"court");
        assert!(copie(&d.join("dedans"), &d.join("c")).is_err() && !d.join("c").exists());
        let noms = [a.to_str().unwrap().to_string(), b.to_str().unwrap().to_string()];
        assert!(mv(&noms).is_err(), "une destination prise n'est pas ecrasee");
        mv(&[noms[0].clone(), d.join("dedans").to_str().unwrap().into()]).unwrap();
        assert!(!a.exists() && d.join("dedans/a").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn les_lignes_perdent_leur_fin_et_rien_d_autre() {
        let mut vues = Vec::new();
        lignes(&b"un\r\n\n trois"[..], |l| { vues.push(l.to_vec()); true }).unwrap();
        assert_eq!(vues, [&b"un"[..], b"", b" trois"]);
    }
}

fn main() {
    // Des noms qui ne sont pas de l'UTF-8 arrivent quand meme, comme `ls` les montre.
    let mots: Vec<String> = std::env::args_os().skip(1).map(|m| m.to_string_lossy().into_owned()).collect();
    let Some((nom, mots)) = mots.split_first() else {
        eprintln!("outils COMMANDE [arguments]");
        std::process::exit(2)
    };
    let sortie = io::stdout();
    let mut o = io::BufWriter::with_capacity(MORCEAU, sortie.lock());
    let fait = match nom.as_str() {
        "ls" => ls(&mut o, mots),
        "tree" => tree(&mut o, mots),
        "find" => find(&mut o, mots),
        "cat" => cat(&mut o, mots),
        "touch" => chacun(nom, mots, touch),
        "mkdir" => chacun(nom, mots, |n| fs::create_dir(n).map_err(|e| raison(&e))),
        "rm" => chacun(nom, mots, rm),
        "rmdir" => chacun(nom, mots, rmdir),
        "write" => ecrit(mots, false),
        "append" => ecrit(mots, true),
        "cp" => deux(mots).and_then(|(de, vers)| copie(de, &vers).map(|()| 0)),
        "mv" => mv(mots),
        "stat" => stat(&mut o, mots),
        "chmod" => chmod(mots),
        "grep" => grep(&mut o, mots),
        "wc" => wc(&mut o, mots),
        "head" => head(&mut o, mots),
        "tail" => tail(&mut o, mots),
        _ => Err("commande inconnue".into()),
    };
    if let Err(e) = o.flush() {
        std::process::exit(if e.kind() == ErrorKind::BrokenPipe { 141 } else { 1 });
    }
    std::process::exit(fait.unwrap_or_else(|e| {
        eprintln!("{nom}: {e}");
        if nom == "grep" { 2 } else { 1 }
    }))
}
