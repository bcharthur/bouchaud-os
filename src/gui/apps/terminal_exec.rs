//! Exécution non interactive depuis le Terminal graphique du LAB.
//! Le compositeur ne peut pas appeler task::run. Il lit un tube par fenêtre
//! sans attendre le processus. Aucun caractère du clavier global n'est hérité.
use crate::kernel::{
    exec,
    fd::{self, FdKind, FileDesc},
    task,
};
use alloc::{format, string::String, vec::Vec};

pub(crate) struct Commande {
    pid: u32,
    lecteur: FileDesc,
    ligne: Vec<u8>,
}

impl Commande {
    pub(crate) fn lance(cmd: &str, cwd: usize) -> Result<Self, String> {
        let args: Vec<_> = cmd
            .split_ascii_whitespace()
            .skip(1)
            .map(String::from)
            .collect();
        if !matches!(args.first(), Some(p) if p.starts_with('/'))
            || cmd.contains([';', '&', '|', '>', '<', '"', '\'', '\\'])
        {
            return Err(String::from(
                "exec /chemin [arguments simples], sans redirection",
            ));
        }
        let tube = fd::new_pipe();
        let lecteur = FileDesc::new(FdKind::Pipe(tube.clone(), true));
        let mut prepare = |p: &task::Process| {
            let mut sortie = FileDesc::new(FdKind::Pipe(tube.clone(), false));
            sortie.flags = 1; // O_WRONLY
            let anciens = {
                let mut table = p.files.lock();
                [
                    table.set(0, FileDesc::new(FdKind::Null)),
                    table.set(1, sortie.clone()),
                    table.set(2, sortie),
                ]
            };
            fd::ferme_hors_verrou(anciens.into_iter().flatten());
            Vec::new()
        };
        let pid = exec::lance_detache(
            &args[0],
            &args,
            &exec::shell_environment(),
            cwd,
            &mut prepare,
        )?;
        Ok(Self {
            pid,
            lecteur,
            ligne: Vec::new(),
        })
    }

    fn publie(&mut self, sb: &mut Vec<String>) {
        sb.push(String::from_utf8_lossy(&self.ligne).into_owned());
        self.ligne.clear();
    }

    /// Lire aussi les derniers octets après la sortie. Un gros flot de
    /// sortie ne peut pas monopoliser un tour du gestionnaire de fenêtres.
    fn avance(&mut self, sb: &mut Vec<String>) -> (bool, bool) {
        let code = task::code_de_sortie(self.pid);
        let FdKind::Pipe(tube, _) = &self.lecteur.kind else {
            unreachable!()
        };
        let (donnees, vide) = {
            let mut t = tube.lock();
            let n = t.buffer.len().min(4096);
            let donnees: Vec<_> = t.buffer.drain(..n).collect();
            (donnees, t.buffer.is_empty())
        };
        let avant = sb.len();
        if !donnees.is_empty() {
            fd::notifie_cle(fd::cle_de(tube));
            for b in donnees {
                if b == b'\n' {
                    self.publie(sb);
                } else if b != b'\r' {
                    self.ligne.push(b);
                    if self.ligne.len() >= 1024 {
                        self.publie(sb);
                    }
                }
            }
        }
        let fini = code.is_some() && vide;
        if let Some(code) = code.filter(|_| vide) {
            if !self.ligne.is_empty() {
                self.publie(sb);
            }
            sb.push(format!("[pid {} termine, code {}]", self.pid, code));
            crate::kernel::blackbox::terminal_resultat("gui", code);
            crate::serial_println!("TERMINAL_EXEC_FIN pid={} code={}", self.pid, code);
        }
        let change = sb.len() != avant;
        sb.drain(..sb.len().saturating_sub(300));
        (change, fini)
    }
}

impl Drop for Commande {
    fn drop(&mut self) {
        // Même durée de vie que la fenêtre, comme les clients du bureau.
        let arbre = task::arbre_de(self.pid);
        for &pid in &arbre {
            if task::processus_actif(pid) {
                task::tue_processus(pid, 0);
            }
        }
        task::nettoie_zombies();
        for pid in arbre {
            task::collect_child(pid);
        }
    }
}

pub(crate) fn pompe(app: &mut crate::gui::window::App) -> bool {
    let crate::gui::window::App::Terminal { commande, sb, .. } = app else {
        return false;
    };
    let Some(c) = commande else { return false };
    let (change, fini) = c.avance(sb);
    if fini {
        *commande = None;
    }
    change
}
