//! Ce que la fenetre fait tourner : un programme, son fils, relie par un tube ;
//! ou une commande du systeme, dont la reponse arrive par un tube confie au
//! bureau.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};

extern "C" {
    fn fcntl(fd: i32, quoi: i32, ...) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
}
const F_SETFD: i32 = 2;
const FD_CLOEXEC: i32 = 1;
const F_SETFL: i32 = 4;
const O_NONBLOCK: i32 = 0o4000;
const SIGKILL: i32 = 9;

/// Le canal du bureau et la surface sont a cette fenetre, pas aux programmes
/// qu'elle lance : ils pourraient parler au bureau en son nom.
pub fn garde_les_descripteurs() {
    for nom in ["BO_GUI_FD", "BO_SURFACE_FD"] {
        if let Some(fd) = std::env::var(nom).ok().and_then(|v| v.parse::<i32>().ok()) {
            // SAFETY : aucun pointeur ; ce descripteur est a nous.
            unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC); }
        }
    }
}

/// Un bout de tube qui se lit sans attendre.
struct Tube(File);

impl Tube {
    fn neuf(lecture: impl Into<OwnedFd>) -> Self {
        let fd: OwnedFd = lecture.into();
        // SAFETY : aucun pointeur ; ce descripteur est a nous.
        unsafe { fcntl(fd.as_raw_fd(), F_SETFL, O_NONBLOCK); }
        Tube(fd.into())
    }

    /// Ce qui est arrive, a peu pres `max` octets. Vrai : plus rien ne viendra.
    fn prend(&mut self, max: usize) -> (Vec<u8>, bool) {
        let mut v = Vec::new();
        let mut o = [0u8; 4096];
        while v.len() < max {
            match self.0.read(&mut o) {
                Ok(0) => return (v, true),
                Ok(n) => v.extend_from_slice(&o[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return (v, e.kind() != ErrorKind::WouldBlock),
            }
        }
        (v, false)
    }
}

// --- Un programme ----------------------------------------------------------------

pub struct Programme {
    fils: Child,
    sortie: Tube,
    entree: Option<File>,
    fini: bool,
}

impl Programme {
    /// `parle` : le programme lit ses questions sur son entree ; sinon elle est vide.
    pub fn lance(args: &[String], cwd: &Path, env: &[(String, String)], parle: bool) -> std::io::Result<Self> {
        let (lecture, ecriture) = std::io::pipe()?;
        let mut c = Command::new(&args[0]);
        c.args(&args[1..]).current_dir(cwd).env_clear().envs(env.iter().map(|(k, v)| (k, v)))
            // Melees, les deux sorties partagent un seul tube, donc un seul ordre.
            .stdout(ecriture.try_clone()?).stderr(ecriture)
            .process_group(0);
        let entree = if parle {
            let (lit, ecrit) = std::io::pipe()?;
            c.stdin(lit);
            Some(File::from(OwnedFd::from(ecrit)))
        } else {
            c.stdin(Stdio::null());
            None
        };
        let fils = c.spawn()?;
        Ok(Programme { fils, sortie: Tube::neuf(lecture), entree, fini: false })
    }

    pub fn fd(&self) -> RawFd { if self.fini { -1 } else { self.sortie.0.as_raw_fd() } }

    pub fn dit(&mut self, octets: &[u8]) -> bool {
        matches!(self.fils.try_wait(), Ok(None)) && self.entree.as_mut().is_some_and(|e| e.write_all(octets).is_ok())
    }

    /// Les octets recus ; puis le code, une fois le programme fini ET son
    /// dernier octet lu. Un petit-fils detache peut garder le tube ouvert : on
    /// ne l'attend pas.
    pub fn releve(&mut self) -> (Vec<u8>, Option<i32>) {
        // Le code d'abord : ce qui a ete ecrit avant la fin est deja dans le tube.
        let code = self.fils.try_wait().ok().flatten().map(|s| s.code().unwrap_or(128 + s.signal().unwrap_or(0)));
        let (octets, fini) = if self.fini { (Vec::new(), true) } else { self.sortie.prend(1 << 16) };
        self.fini = fini;
        let code = code.filter(|_| octets.is_empty());
        if let Some(code) = code {
            bo::journal(&format!("TERMINAL_EXEC_FIN pid={} code={code}", self.fils.id()));
        }
        (octets, code)
    }
}

/// La fenetre ne laisse rien derriere elle : le groupe du programme s'arrete.
impl Drop for Programme {
    fn drop(&mut self) {
        if matches!(self.fils.try_wait(), Ok(None)) {
            // SAFETY : aucun pointeur ; le groupe est celui que `lance` a cree.
            unsafe { kill(-(self.fils.id() as i32), SIGKILL); }
            let _ = self.fils.kill();
            let _ = self.fils.wait();
        }
    }
}

// --- Une commande du systeme --------------------------------------------------------

/// Ce que le bureau rend : la sortie, le code, et ou en est la session.
#[derive(Debug, PartialEq, Eq)]
pub struct Reponse {
    pub sortie: String,
    pub code: i32,
    pub cwd: String,
    pub env: Vec<(String, String)>,
}

pub struct Systeme {
    tube: Tube,
    recu: Vec<u8>,
}

impl Systeme {
    /// La demande a envoyer au bureau, qui prend possession du bout d'ecriture.
    pub fn neuf(cwd: &Path, ligne: &str) -> std::io::Result<(Self, Vec<u8>)> {
        let (lecture, ecriture) = std::io::pipe()?;
        let mut charge = (OwnedFd::from(ecriture).into_raw_fd() as u32).to_le_bytes().to_vec();
        charge.extend(cwd.to_string_lossy().as_bytes());
        charge.push(0);
        charge.extend(ligne.as_bytes());
        Ok((Systeme { tube: Tube::neuf(lecture), recu: Vec::new() }, charge))
    }

    pub fn fd(&self) -> RawFd { self.tube.0.as_raw_fd() }

    /// La reponse entiere. `Some(None)` : le bureau a renonce.
    pub fn releve(&mut self) -> Option<Option<Reponse>> {
        let (octets, fini) = self.tube.prend(usize::MAX);
        self.recu.extend(octets);
        fini.then(|| lit(&self.recu))
    }
}

/// `longueur u32, sortie, code i32, cwd, 0, NOM=valeur, 0, ...`
/// (`terminal_exec::reponse` du noyau).
fn lit(o: &[u8]) -> Option<Reponse> {
    let n = u32::from_le_bytes(o.get(..4)?.try_into().ok()?) as usize;
    let sortie = o.get(4..4usize.checked_add(n)?)?;
    let reste = &o[4 + n..];
    let code = i32::from_le_bytes(reste.get(..4)?.try_into().ok()?);
    let mut champs = reste[4..].split(|&b| b == 0).map(|c| String::from_utf8_lossy(c).into_owned());
    let cwd = champs.next().filter(|c| c.starts_with('/'))?;
    let env = champs.filter_map(|c| c.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))).collect();
    Some(Reponse { sortie: String::from_utf8_lossy(sortie).into_owned(), code, cwd, env })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn finit(p: &mut Programme) -> (String, i32) {
        let mut t = Vec::new();
        for _ in 0..1000 {
            let (o, code) = p.releve();
            t.extend(o);
            if let Some(c) = code { return (String::from_utf8(t).unwrap(), c); }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("ne finit pas");
    }
    fn sh(ligne: &str) -> Vec<String> { ["/bin/sh", "-c", ligne].map(String::from).into() }
    fn chemin() -> [(String, String); 1] { [("PATH".into(), "/bin:/usr/bin".into())] }

    #[test]
    fn un_programme_rend_ses_deux_sorties_et_son_code() {
        let env = [("X".to_string(), "42".to_string())];
        let mut p = Programme::lance(&sh("echo un; echo deux >&2; echo $X; pwd; exit 3"), Path::new("/tmp"), &env, false).unwrap();
        assert_eq!(finit(&mut p), ("un\ndeux\n42\n/tmp\n".into(), 3));
        assert!(Programme::lance(&["/absent".into()], Path::new("/"), &[], false).is_err());
    }

    #[test]
    fn un_petit_fils_detache_ne_retient_pas_la_fenetre() {
        let t = Instant::now();
        let mut p = Programme::lance(&sh("sleep 30 & echo fait"), Path::new("/"), &chemin(), false).unwrap();
        assert_eq!(finit(&mut p), ("fait\n".into(), 0));
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn fermer_arrete_le_programme_et_ses_enfants() {
        let mut p = Programme::lance(&sh("sleep 30 & echo $!; wait"), Path::new("/"), &chemin(), false).unwrap();
        let mut t = Vec::new();
        while !t.ends_with(b"\n") {
            t.extend(p.releve().0);
            std::thread::sleep(Duration::from_millis(5));
        }
        let petit: i32 = String::from_utf8(t).unwrap().trim().parse().unwrap();
        drop(p);
        std::thread::sleep(Duration::from_millis(100));
        let etat = std::fs::read_to_string(format!("/proc/{petit}/stat")).unwrap_or_default();
        assert!(etat.is_empty() || etat.contains(") Z "), "{etat}");
    }

    #[test]
    fn un_programme_lit_ce_qu_on_lui_dit() {
        let mut p = Programme::lance(&sh("read a; echo lu $a"), Path::new("/"), &chemin(), true).unwrap();
        assert!(p.dit(b"bonjour\n"));
        assert_eq!(finit(&mut p), ("lu bonjour\n".into(), 0));
        assert!(!p.dit(b"encore\n"));
    }

    #[test]
    fn la_reponse_du_bureau_se_lit_ou_se_refuse() {
        let mut o = 3u32.to_le_bytes().to_vec();
        o.extend(b"a\0b");
        o.extend(7i32.to_le_bytes());
        o.extend(b"/home\0A=1\0B=x=y\0rien");
        let r = lit(&o).unwrap();
        assert_eq!((r.sortie.as_str(), r.code, r.cwd.as_str()), ("a\0b", 7, "/home"));
        assert_eq!(r.env, [("A".into(), "1".into()), ("B".into(), "x=y".into())]);
        for n in 0..12 { assert_eq!(lit(&o[..n.min(11)]), None, "{n}"); }
        assert_eq!(lit(&u32::MAX.to_le_bytes()), None);
    }
}
