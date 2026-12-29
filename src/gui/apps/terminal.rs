//! Bouchaud Commande : le terminal et son agent.
//!
//! Une phrase devient une commande (`shell::agent`), « / » montre toutes les
//! commandes, une question libre part a l'Assistant de cette machine. La mise
//! en page est pure (`atelier::console`) ; ici : les touches, ce qui tourne, et
//! le dessin.
use super::terminal_exec::{self, Commande};
use crate::fs::ramfs;
use crate::gui::atelier::console::{self, Etat, Genre, Ligne, Liste, Ton, Vue};
use crate::gui::atelier::saisie::{Geste, LigneCommande};
use crate::gui::event::{Key, KeyEvent};
use crate::gui::framebuffer as fb;
use crate::gui::window::{App, Win};
use crate::kernel::timer::monotonic_ns;
use crate::shell::agent::{Agent, Suite};
use crate::users;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use bouchaud_agent_core::commandes::{self, Fiche};

/// Une case, en pixels, et le corps de la police qui la remplit.
const CASE_L: usize = 8;
const CASE_H: usize = 18;
const CORPS: i32 = 13;
/// Le nom ne touche pas la barre de titre.
const MARGE: usize = 6;
/// Lignes gardees.
const MEMOIRE: usize = 2000;
/// Longueur maximale d'une ligne de commande, en octets.
const LIGNE_MAX: usize = 1000;
/// Le signe d'activite avance a ce rythme.
const BATTEMENT_NS: u64 = 160_000_000;
const ASSISTANT: &str = "/bin/assistant-gui";

enum Travail {
    /// Une commande du shell, sur son fil.
    Shell(u64),
    Programme(Commande),
    /// Une reponse de l'Assistant ; le programme reste dans `assistant`.
    Question,
}

pub(crate) struct Terminal {
    lignes: Vec<Ligne>,
    saisie: LigneCommande,
    cwd: usize,
    agent: Agent,
    travail: Option<(Travail, u64)>,
    /// La ligne que le programme n'a pas finie, en octets.
    partiel: Vec<u8>,
    visible: Option<Ligne>,
    assistant: Option<Commande>,
    /// La palette « / », et l'option visee d'une fleche.
    palette: Vec<Fiche>,
    choix: usize,
    battement: u64,
}

fn premier_mot(s: &str) -> &str { s.split_ascii_whitespace().next().unwrap_or("") }

/// Ces commandes prendraient le clavier du bureau.
fn du_shell_texte(cmd: &str) -> bool {
    let mut m = cmd.split_ascii_whitespace();
    match m.next().unwrap_or("") {
        "edit" | "nano" | "desktop" | "gui" | "su" | "passwd" | "useradd" | "login" => true,
        "session" => m.next() == Some("pose"),
        "python" | "python3" => m.next().is_none(),
        _ => false,
    }
}

/// Celles-ci restent dans le tour du bureau : elles verrouillent son ecran, ou
/// arretent la machine sous lui.
fn sur_place(cmd: &str) -> bool {
    matches!(premier_mot(cmd), "session" | "reboot" | "poweroff" | "halt" | "shutdown")
}

/// Le programme et ses arguments, si la ligne n'est que cela.
fn programme(cmd: &str, cwd: usize) -> Option<Vec<String>> {
    // Une ligne a operateur ou a variable va au shell ; entre guillemets, c'est
    // du texte (`python3 -c "import os; print(1)"`).
    if crate::shell::octets(cmd).any(|(_, b, p)| match p {
        crate::shell::Protection::Aucune => matches!(b, b';' | b'&' | b'|' | b'>' | b'<' | b'$' | b'\\' | b'`'),
        crate::shell::Protection::Double => b == b'$',
        crate::shell::Protection::Simple => false,
    }) { return None }
    let m = crate::shell::mots_de(cmd);
    let exec = m.first() == Some(&"exec");
    let args = &m[exec as usize..];
    let nom = *args.first()?;
    if !exec && crate::shell::INTERNES.contains(&nom) { return None }
    let chemin = crate::shell::commands::resout_programme(nom, cwd)?;
    let fs = ramfs::fs();
    if !fs.resolve(&chemin, cwd).is_some_and(|i| crate::shell::commands::executable(&fs, i)) { return None }
    let mut v = vec![chemin];
    v.extend(args[1..].iter().map(|a| a.to_string()));
    Some(v)
}

/// La fenetre fermee n'attend plus : ce que sa ligne a lance s'arrete avec elle.
impl Drop for Terminal {
    fn drop(&mut self) {
        if matches!(self.travail, Some((Travail::Shell(_), _))) { terminal_exec::interromps() }
    }
}

impl Terminal {
    pub(crate) fn neuf(cwd: usize) -> Self {
        let mut t = Terminal {
            lignes: Vec::new(), saisie: Default::default(), cwd, agent: Default::default(), travail: None,
            partiel: Vec::new(), visible: None, assistant: None, palette: Vec::new(), choix: 0, battement: 0,
        };
        t.accueil();
        t
    }

    fn accueil(&mut self) {
        for n in 0..console::BANNIERE { self.lignes.push(Ligne::neuve(Genre::Banniere(n), "")) }
        for n in ["",
            "Parlez normalement : « c'est quoi mon ip », « ouvre les réglages », « passe en mode sombre ».",
            "Tapez / pour toutes les commandes. Une question libre part à l'Assistant, sur cette machine."] {
            self.lignes.push(Ligne::neuve(Genre::Note, n));
        }
    }

    fn pousse(&mut self, genre: Genre, texte: &str) {
        for l in texte.lines() { self.lignes.push(Ligne::neuve(genre, l.replace('\t', "    "))) }
        let trop = self.lignes.len().saturating_sub(MEMOIRE);
        self.lignes.drain(..trop);
    }

    // --- Ce que la personne demande ----------------------------------------------

    /// La ligne validee. Rend vrai pour fermer la fenetre.
    fn soumet(&mut self) -> bool {
        let ligne = self.saisie.valide();
        self.palette.clear();
        let cmd = ligne.trim().to_string();
        if cmd.is_empty() { return false }
        self.pousse(Genre::Moi, &cmd);
        if let Some(brut) = cmd.strip_prefix('!') { return self.lance(brut.trim(), "") }
        if let Some(reste) = cmd.strip_prefix('/').filter(|r| !premier_mot(r).contains('/')) {
            let nom = premier_mot(reste);
            if let Some(f) = commandes::fiche(nom) { return self.choisie(f, reste) }
            if crate::shell::commands::resout_programme(&cmd, self.cwd).is_none() {
                let proches: Vec<String> = commandes::cherche(nom).iter().take(4).map(|f| format!("/{}", f.nom)).collect();
                let mut t = format!("Aucune commande /{}.", nom);
                if !proches.is_empty() { t.push_str(&format!(" Peut-être : {}", proches.join("  "))) }
                self.pousse(Genre::Note, &t);
                return false;
            }
        }
        let suite = self.agent.interprete(&cmd, self.cwd);
        self.suit(suite)
    }

    /// Une commande choisie dans la palette, ou tapee avec « / ».
    fn choisie(&mut self, f: Fiche, ligne: &str) -> bool {
        match f.nom {
            "aide" => { let s = self.agent.interprete("ia", self.cwd); return self.suit(s) }
            "assistant" => {
                let q = ligne["assistant".len()..].trim().to_string();
                if q.is_empty() { self.pousse(Genre::Note, "Écrivez la question après : /assistant pourquoi le ciel est bleu") }
                else { self.demande(&q) }
                return false;
            }
            _ => {}
        }
        if f.accord() {
            let s = self.agent.demande_accord(ligne.to_string(), f.dit);
            return self.suit(s);
        }
        self.lance(ligne, f.dit)
    }

    fn suit(&mut self, s: Suite) -> bool {
        match s {
            Suite::Dit(t) => self.pousse(Genre::Note, &t),
            Suite::Execute { ligne, dit } => return self.lance(&ligne, dit),
            Suite::Choisis => self.choix = self.agent.prudente(),
            Suite::Demande(q) => self.demande(&q),
        }
        false
    }

    fn repond(&mut self, i: usize) -> bool {
        let s = self.agent.repond(i, self.cwd);
        self.choix = 0;
        self.suit(s)
    }

    // --- Ce qui tourne -------------------------------------------------------------

    fn termine(&mut self, reussi: bool) {
        if let Some(l) = self.lignes.iter_mut().rev().find(|l| matches!(l.genre, Genre::Action(Etat::EnCours))) {
            l.genre = Genre::Action(if reussi { Etat::Reussi } else { Etat::Rate });
            let ms = self.travail.as_ref().map_or(0, |(_, debut)| monotonic_ns().saturating_sub(*debut) / 1_000_000);
            if ms >= 1000 { l.detail.push_str(&format!("  ({} s)", ms / 1000)) }
            // Le nom seul : ses valeurs restent chez l'utilisateur.
            crate::serial_println!("BOUCHAUD_COMMANDE_FIN nom={} reussi={} ms={}", premier_mot(&l.texte), reussi as u8, ms);
        }
        self.travail = None;
        self.visible = None;
        self.partiel.clear();
    }

    fn lance(&mut self, cmd: &str, dit: &str) -> bool {
        let nom = premier_mot(cmd);
        if nom.is_empty() { return false }
        if matches!(cmd, "exit" | "logout") {
            super::journal_gui_special(cmd, self.cwd, 0, Some("fermeture du terminal"));
            return true;
        }
        if cmd == "clear" {
            super::journal_gui_special(cmd, self.cwd, 0, Some("ecran efface"));
            self.lignes.clear();
            return false;
        }
        let detail = if dit.is_empty() { commandes::fiche(nom).map_or("", |f| f.dit) } else { dit };
        self.lignes.push(Ligne { genre: Genre::Action(Etat::EnCours), texte: cmd.to_string(), detail: detail.to_string() });

        // L'editeur plein ecran prendrait le clavier du bureau : Notes ouvre le
        // fichier a sa place, avec les droits de la session.
        if let Some(fichier) = cmd.split_ascii_whitespace().nth(1).filter(|_| matches!(nom, "nano" | "edit")) {
            let trouve = {
                let fs = ramfs::fs();
                fs.resolve_checked(fichier, self.cwd).map(|i| ramfs::path_string(&fs, i))
            };
            let (code, message) = match trouve {
                Ok(chemin) => { let m = format!("{} : ouvert dans Notes", chemin); super::demande_notes(chemin); (0, m) }
                Err(e) => (1, format!("{} : {}", fichier, e)),
            };
            super::journal_gui_special(cmd, self.cwd, code, Some(&message));
            self.pousse(if code == 0 { Genre::Sortie } else { Genre::Erreur }, &message);
            self.termine(code == 0);
            return false;
        }
        if du_shell_texte(cmd) {
            let message = format!("{} attend une saisie que cette fenêtre ne peut pas donner : à lancer depuis le shell texte", nom);
            super::journal_gui_special(cmd, self.cwd, 126, Some(&message));
            self.pousse(Genre::Erreur, &message);
            self.termine(false);
            return false;
        }
        if sur_place(cmd) {
            let mut cwd = self.cwd;
            let sortie = crate::shell::run_capture(cmd, &mut cwd);
            self.pousse(Genre::Sortie, &sortie);
            self.termine(crate::shell::last_status() == 0);
            return false;
        }
        // Un programme de l'anneau 3 : root seulement, comme `exec`.
        if let Some(args) = programme(cmd, self.cwd).filter(|_| users::session().uid() == 0) {
            // Les arguments de Git peuvent contenir des identifiants.
            let chemin = ramfs::path_string(&ramfs::fs(), self.cwd);
            crate::kernel::blackbox::terminal_commande("gui", &chemin, "exec");
            match Commande::lance(&args, self.cwd, false) {
                Ok(c) => self.travail = Some((Travail::Programme(c), monotonic_ns())),
                Err(e) => {
                    crate::kernel::blackbox::terminal_resultat("gui", 126);
                    self.pousse(Genre::Erreur, &e);
                    self.termine(false);
                }
            }
            return false;
        }
        match terminal_exec::lance_shell(cmd, self.cwd) {
            Some(n) => self.travail = Some((Travail::Shell(n), monotonic_ns())),
            None => {
                self.pousse(Genre::Erreur, "Une autre fenêtre exécute déjà une commande.");
                self.termine(false);
            }
        }
        false
    }

    /// Une question libre : l'Assistant repond ici, avec son modele, ses fiches
    /// et ses permissions a lui. Il reste eveille quelques minutes pour la suite.
    fn demande(&mut self, question: &str) {
        self.lignes.push(Ligne { genre: Genre::Action(Etat::EnCours), texte: "Assistant".to_string(),
            detail: "Le modèle qui tourne sur cette machine".to_string() });
        let question = format!("{}\n", question.replace(['\n', '\r'], " "));
        if !self.assistant.as_ref().is_some_and(|a| a.dit(&question)) {
            self.assistant = None;
            let args = [ASSISTANT.to_string(), "--terminal".to_string()];
            match Commande::lance(&args, self.cwd, true) {
                Ok(c) => { c.dit(&question); self.assistant = Some(c); }
                Err(e) => {
                    self.pousse(Genre::Erreur, &format!("L'Assistant n'est pas disponible : {}", e));
                    self.pousse(Genre::Note, "Je réponds sans lui aux questions sur cette machine. Tapez / pour voir ce que je sais faire.");
                    self.termine(false);
                    return;
                }
            }
        }
        crate::serial_println!("BOUCHAUD_COMMANDE_QUESTION octets={}", question.len());
        self.travail = Some((Travail::Question, monotonic_ns()));
    }

    fn interromps(&mut self) {
        match self.travail.as_ref().map(|t| &t.0) {
            None => return,
            Some(Travail::Shell(_)) => {
                // Un programme meurt ; une commande du shell finit, sans la suite de la ligne.
                terminal_exec::interromps();
                return;
            }
            // Le programme meurt avec sa `Commande`.
            Some(Travail::Question) => self.assistant = None,
            Some(Travail::Programme(_)) => {}
        }
        self.pousse(Genre::Note, "Interrompu.");
        self.termine(false);
    }

    /// Les octets d'un programme. 02 en tete de ligne : une precision de
    /// l'Assistant ; 04 : sa reponse est finie.
    fn recoit(&mut self, octets: &[u8], genre: Genre) -> bool {
        let mut fini = false;
        for &b in octets {
            match b {
                4 if genre == Genre::Reponse => fini = true,
                b'\n' => self.publie(genre),
                b'\r' => {}
                _ => {
                    self.partiel.push(b);
                    if self.partiel.len() >= 4096 { self.publie(genre) }
                }
            }
        }
        self.visible = (!self.partiel.is_empty()).then(|| self.ligne_recue(genre));
        fini
    }

    fn ligne_recue(&self, genre: Genre) -> Ligne {
        let (genre, octets) = match self.partiel.split_first() { Some((2, r)) => (Genre::Note, r), _ => (genre, &self.partiel[..]) };
        // Les couleurs d'un vrai terminal ne se dessinent pas : on les saute.
        let mut t = String::new();
        let mut dans = false;
        for c in String::from_utf8_lossy(octets).chars() {
            match c {
                '\u{1b}' => dans = true,
                _ if dans => dans = !(c.is_ascii_alphabetic() || c == '~'),
                '\t' => t.push_str("    "),
                c if c.is_control() => {}
                c => t.push(c),
            }
        }
        Ligne::neuve(genre, t)
    }

    fn publie(&mut self, genre: Genre) {
        let l = self.ligne_recue(genre);
        self.partiel.clear();
        self.lignes.push(l);
        let trop = self.lignes.len().saturating_sub(MEMOIRE);
        self.lignes.drain(..trop);
    }

    /// Un tour du bureau : ce qui est arrive. Rend vrai s'il faut redessiner.
    pub(crate) fn pompe(&mut self) -> bool {
        let Some((travail, debut)) = &self.travail else { return false };
        let battement = monotonic_ns().saturating_sub(*debut) / BATTEMENT_NS;
        let bat = core::mem::replace(&mut self.battement, battement) != battement;
        match travail {
            Travail::Shell(n) => {
                let Some(r) = terminal_exec::resultat(*n) else { return bat };
                self.cwd = r.cwd;
                self.recoit(r.sortie.as_bytes(), Genre::Sortie);
                if !self.partiel.is_empty() { self.publie(Genre::Sortie) }
                self.termine(r.code == 0);
                true
            }
            Travail::Programme(c) => {
                let (octets, code) = c.releve();
                let change = !octets.is_empty();
                self.recoit(&octets, Genre::Sortie);
                let Some(code) = code else { return bat || change };
                if !self.partiel.is_empty() { self.publie(Genre::Sortie) }
                if code != 0 { self.pousse(Genre::Erreur, &format!("code de sortie {}", code)) }
                self.termine(code == 0);
                true
            }
            Travail::Question => {
                let Some(a) = &self.assistant else { self.termine(false); return true };
                let (octets, code) = a.releve();
                let change = !octets.is_empty();
                let fini = self.recoit(&octets, Genre::Reponse);
                if !fini && code.is_none() { return bat || change }
                if !self.partiel.is_empty() { self.publie(Genre::Reponse) }
                if code.is_some() { self.assistant = None }
                self.termine(fini);
                true
            }
        }
    }

    // --- Clavier et souris -----------------------------------------------------------

    fn cherche(&mut self) {
        self.choix = 0;
        self.palette = match self.saisie.saisie.texte().strip_prefix('/') {
            Some(d) if !d.contains([' ', '/']) => commandes::cherche(d),
            _ => Vec::new(),
        };
    }

    fn remplace(&mut self, texte: &str) {
        self.saisie.saisie.prend();
        self.saisie.saisie.insere(texte, LIGNE_MAX);
    }

    /// L'option visee de la palette : lancee, ou completee s'il lui faut un mot.
    fn prend_palette(&mut self, i: usize, lance: bool) -> bool {
        let Some(f) = self.palette.get(i).copied() else { return false };
        self.remplace(&format!("/{}{}", f.nom, if f.exige() || !lance { " " } else { "" }));
        self.palette.clear();
        if f.exige() || !lance { return false }
        self.soumet()
    }

    fn deplace(&mut self, n: usize, haut: bool) {
        if n > 0 { self.choix = if haut { (self.choix + n - 1) % n } else { (self.choix + 1) % n } }
    }

    /// Rend vrai si la fenetre doit se fermer.
    pub(crate) fn touche(&mut self, k: Key, e: &KeyEvent) -> bool {
        let ctrl = e.modificateurs.ctrl;
        self.saisie.defil = match k {
            Key::PageUp => { self.saisie.defil = (self.saisie.defil + 10).min(self.lignes.len() * 2); return false }
            Key::PageDown => { self.saisie.defil = self.saisie.defil.saturating_sub(10); return false }
            _ => 0,
        };
        if let Some((_, options)) = self.agent.question() {
            let n = options.len();
            match k {
                Key::Up => self.deplace(n, true),
                Key::Down | Key::Tab => self.deplace(n, false),
                Key::Enter => return self.repond(self.choix),
                Key::Char(b'c' | b'C') if ctrl => return self.repond(n),
                Key::Char(b'o' | b'O' | b'y' | b'Y') if n == 2 => return self.repond(0),
                Key::Char(b'n' | b'N') => return self.repond(n),
                Key::Char(c @ b'1'..=b'9') if ((c - b'1') as usize) < n => return self.repond((c - b'1') as usize),
                _ => {}
            }
            return false;
        }
        let palette = self.palette.len();
        match k {
            Key::Enter if self.travail.is_some() => {}
            Key::Enter if palette > 0 => return self.prend_palette(self.choix, true),
            Key::Enter => return self.soumet(),
            Key::Tab if palette > 0 => { self.prend_palette(self.choix, false); }
            Key::Tab => self.complete(),
            Key::Up if palette > 0 => self.deplace(palette, true),
            Key::Down if palette > 0 => self.deplace(palette, false),
            Key::Up | Key::Down => self.saisie.remonte(k == Key::Up),
            // Ctrl+C interrompt ou abandonne la ligne, Ctrl+L efface, Ctrl+V colle.
            Key::Char(b'c' | b'C') if ctrl => {
                if self.travail.is_some() { self.interromps() } else { self.saisie.saisie.prend(); self.cherche() }
            }
            Key::Char(b'l' | b'L') if ctrl => self.lignes.retain(|l| matches!(l.genre, Genre::Action(Etat::EnCours))),
            Key::Char(b'v' | b'V') if ctrl => {
                let (octets, _) = crate::gui::presse_papiers::lit();
                self.saisie.saisie.insere(&String::from_utf8_lossy(&octets), LIGNE_MAX);
                self.cherche();
            }
            _ => if let Some(g) = super::geste(e) {
                if self.saisie.saisie.geste(g, ctrl, LIGNE_MAX) || matches!(g, Geste::Caractere(_)) { self.cherche() }
            },
        }
        false
    }

    /// Tab : le nom de la commande, ou le chemin.
    fn complete(&mut self) {
        let avant = self.saisie.saisie.avant().to_string();
        if avant.is_empty() { return }
        let (suite, reponses) = crate::shell::complements(&avant, self.cwd);
        if !suite.is_empty() { self.saisie.saisie.insere(&suite, LIGNE_MAX) }
        else if reponses.len() > 1 {
            let mut t = reponses.iter().take(40).map(|r| r.as_str()).collect::<Vec<_>>().join("  ");
            if reponses.len() > 40 { t.push_str(" …") }
            self.pousse(Genre::Note, &t);
        }
    }

    /// Echap abandonne ce qui est en cours ; il ne ferme jamais la fenetre.
    pub(crate) fn echap(&mut self) {
        if self.agent.question().is_some() { self.repond(usize::MAX); }
        else if !self.palette.is_empty() { self.saisie.saisie.prend(); self.palette.clear() }
        else if self.travail.is_some() { self.interromps() }
        else { self.saisie.saisie.prend(); }
    }

    pub(crate) fn molette(&mut self, delta: i32) {
        self.saisie.defil = (self.saisie.defil as i32 + delta * 3).clamp(0, self.lignes.len() as i32 * 2) as usize;
    }

    /// Un clic sur une option la choisit.
    pub(crate) fn clic(&mut self, x: i32, y: i32, l: i32, h: i32) {
        if x < 0 || y < 0 { return }
        let image = self.compose(l.max(0) as usize, h.max(0) as usize);
        let Some(&(_, i)) = image.cibles.iter().find(|(r, _)| *r == (y as usize).saturating_sub(MARGE) / CASE_H) else { return };
        if self.agent.question().is_some() { self.repond(i); }
        else if self.travail.is_none() { self.prend_palette(i, true); }
    }

    // --- Dessin ------------------------------------------------------------------------

    fn compose(&self, l: usize, h: usize) -> console::Image {
        let question = self.agent.question();
        let palette: Vec<(String, String)> = self.palette.iter()
            .map(|f| (format!("/{} {}", f.nom, f.arguments), f.dit.to_string())).collect();
        let quoi = self.travail.as_ref().map(|(t, debut)| {
            let s = monotonic_ns().saturating_sub(*debut) / 1_000_000_000;
            match t {
                Travail::Shell(_) | Travail::Programme(_) => format!("Exécution… ({} s · Échap pour interrompre)", s),
                Travail::Question => format!("Réflexion… ({} s · Échap pour interrompre)", s),
            }
        });
        let gauche = format!("{} · {}", users::session().username(), ramfs::path_string(&ramfs::fs(), self.cwd));
        let vue = Vue {
            lignes: &self.lignes,
            partiel: self.visible.as_ref(),
            occupe: quoi.as_deref().map(|q| (q, self.battement)),
            question: question.as_ref().map(|(titre, options)| Liste { titre, options, choix: self.choix }),
            avant: self.saisie.saisie.avant(),
            texte: self.saisie.saisie.texte(),
            invite: "Demandez quelque chose, ou tapez une commande",
            palette: (!palette.is_empty()).then_some(Liste { titre: &[], options: &palette, choix: self.choix }),
            gauche: &gauche,
            droite: "/ commandes · Tab complète · Assistant local",
            defil: self.saisie.defil,
        };
        console::compose(&vue, l / CASE_L, h.saturating_sub(MARGE) / CASE_H)
    }

    pub(crate) fn dessine(&self, bx: usize, by: usize, bw: usize, bh: usize) {
        let image = self.compose(bw, bh);
        let by = by + MARGE;
        for (r, rang) in image.rangs.iter().enumerate() {
            let y = by + r * CASE_H;
            for b in rang { ecrit(bx + b.col * CASE_L, y, b, bw / CASE_L) }
        }
        if let Some((x, y)) = image.curseur {
            fb::fill_rect_rgb(bx + x * CASE_L, by + y * CASE_H + 2, 2, CASE_H - 4, couleur(Ton::Fort));
        }
    }
}

/// Le prochain battement du signe d'activite, s'il y en a un a l'ecran.
pub(crate) fn echeance_ns(wins: &[Win]) -> Option<u64> {
    wins.iter().filter(|w| !w.min).filter_map(|w| match &w.app {
        App::Terminal(t) => t.travail.as_ref().map(|(_, debut)| debut + (t.battement + 1) * BATTEMENT_NS),
        _ => None,
    }).min()
}

fn couleur(t: Ton) -> u32 {
    match t {
        Ton::Texte => 0xc9d1dd,
        Ton::Discret => 0x7f8a9c,
        Ton::Fort => 0xf4f7fb,
        Ton::Accent => 0x7db2ff,
        Ton::Vert => 0x5bda8b,
        Ton::Rouge => 0xff7a7a,
        Ton::Ambre => 0xf5c063,
        Ton::Banniere => 0x5a9bff,
        Ton::Cadre => 0x46536a,
    }
}

/// Le nom va du bleu au rouge en passant par le blanc.
fn degrade(i: usize, n: usize) -> u32 {
    const ETAPES: [u32; 3] = [0x3d8bff, 0xf4f7fb, 0xff5566];
    let p = i.min(n) * 512 / n.max(1);
    let (a, b, f) = if p < 256 { (ETAPES[0], ETAPES[1], p) } else { (ETAPES[1], ETAPES[2], p - 256) };
    [16, 8, 0].iter().fold(0, |c, d| {
        let (x, y) = ((a >> d & 0xff) as usize, (b >> d & 0xff) as usize);
        c | (((x * (256 - f) + y * f) / 256) as u32) << d
    })
}

fn ecrit(x: usize, y: usize, b: &console::Bout, cols: usize) {
    let gras = b.ton == Ton::Fort;
    let n = 76.min(cols);
    for (i, c) in b.texte.chars().enumerate() {
        if c == ' ' { continue }
        let teinte = if b.ton == Ton::Banniere { degrade(i, n) } else { couleur(b.ton) };
        let cx = x + i * CASE_L;
        if !trait_de_cadre(c, cx, y, teinte) { crate::gui::font::draw_mono(cx as i32, y as i32 + 1, c, teinte, CORPS, gras) }
    }
}

/// Les traits et les paves se dessinent a la case pres : la police laisserait
/// un jour entre deux rangs.
fn trait_de_cadre(c: char, x: usize, y: usize, rgb: u32) -> bool {
    let (l, h) = (CASE_L, CASE_H);
    let pave = |a: usize, b: usize, l: usize, h: usize| fb::fill_rect_rgb(x + a, y + b, l, h, rgb);
    let (mx, my) = (l / 2 - 1, h / 2 - 1);
    // Doubles traits : colonnes a et b, rangs d et e.
    let (a, b, d, e) = (2, 5, 6, 11);
    match c {
        '█' => pave(0, 0, l, h),
        '⎿' => { pave(mx, 0, 1, my); pave(mx, my, l - mx, 1) }
        '─' => pave(0, my, l, 1),
        '│' => pave(mx, 0, 1, h),
        '╭' => { pave(mx + 2, my, l - mx - 2, 1); pave(mx + 1, my + 1, 1, 1); pave(mx, my + 2, 1, h - my - 2) }
        '╮' => { pave(0, my, mx - 1, 1); pave(mx - 1, my + 1, 1, 1); pave(mx, my + 2, 1, h - my - 2) }
        '╰' => { pave(mx + 2, my, l - mx - 2, 1); pave(mx + 1, my - 1, 1, 1); pave(mx, 0, 1, my - 1) }
        '╯' => { pave(0, my, mx - 1, 1); pave(mx - 1, my - 1, 1, 1); pave(mx, 0, 1, my - 1) }
        '═' => { pave(0, d, l, 1); pave(0, e, l, 1) }
        '║' => { pave(a, 0, 1, h); pave(b, 0, 1, h) }
        '╔' => { pave(a, d, l - a, 1); pave(a, d, 1, h - d); pave(b, e, l - b, 1); pave(b, e, 1, h - e) }
        '╗' => { pave(0, d, b + 1, 1); pave(b, d, 1, h - d); pave(0, e, a + 1, 1); pave(a, e, 1, h - e) }
        '╚' => { pave(a, 0, 1, e + 1); pave(a, e, l - a, 1); pave(b, 0, 1, d + 1); pave(b, d, l - b, 1) }
        '╝' => { pave(b, 0, 1, e + 1); pave(0, e, b + 1, 1); pave(a, 0, 1, d + 1); pave(0, d, a + 1, 1) }
        _ => return false,
    }
    true
}
