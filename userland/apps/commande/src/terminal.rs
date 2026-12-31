//! L'etat de la fenetre, et ce que fait chaque geste.
//!
//! Une phrase devient une commande (`agent`), « / » montre toutes les commandes,
//! une question libre part a l'Assistant de cette machine.

use crate::agent::{Agent, Lieu, Suite};
use crate::console::{self, Etat, Genre, Ligne, Liste, Vue};
use crate::mots::{self, Protection};
use crate::travail::{Programme, Systeme};
use crate::BATTEMENT;
use bo::saisie::{Geste, LigneCommande};
use bo::touche;
use bouchaud_agent_core::commandes::{self, Fiche};
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Une case, en pixels.
pub const CASE_L: i32 = 8;
pub const CASE_H: i32 = 18;
pub const MARGE: i32 = 6;
/// Lignes gardees.
const MEMOIRE: usize = 2000;
/// Longueur maximale d'une ligne de commande, en octets.
const LIGNE_MAX: usize = 1000;
const ASSISTANT: &str = "/bin/assistant-gui";
const CHEMINS: &str = "/bin:/usr/bin:/usr/local/bin:/";

/// Ce que l'application demande au bureau.
#[derive(Debug, PartialEq, Eq)]
pub enum Demande {
    Ferme,
    Notes(String),
    Commande(Vec<u8>),
    Interromps,
}

enum Travail {
    /// Une commande du shell. `muette` : le premier echange, qui dit seulement
    /// ou l'on est et avec quelles variables.
    Systeme { s: Systeme, muette: bool },
    Programme(Programme),
    /// Une reponse de l'Assistant ; le programme reste dans `assistant`.
    Question,
}

/// Ou l'on est : ce que l'agent demande au systeme de fichiers.
struct Ici<'a> {
    cwd: &'a Path,
    env: &'a [(String, String)],
}

impl Lieu for Ici<'_> {
    fn interne(&self, nom: &str) -> bool { interne(nom) }
    fn programme(&self, nom: &str) -> bool { self.resout(nom).is_some() }
    fn est_dossier(&self, chemin: &str) -> bool { self.cwd.join(chemin).is_dir() }
    fn note(&self, ligne: &str) { bo::journal(ligne) }
}

impl Ici<'_> {
    /// Le chemin d'un programme nomme. Avec un « / », c'est un chemin ; sinon on
    /// parcourt `PATH`.
    fn resout(&self, nom: &str) -> Option<PathBuf> {
        if nom.contains('/') { return Some(self.cwd.join(nom)).filter(|p| p.is_file()) }
        let chemins = self.env.iter().find(|(k, _)| k == "PATH").map_or(CHEMINS, |(_, v)| v);
        chemins.split(':').filter(|d| !d.is_empty()).map(|d| Path::new(d).join(nom)).find(|p| p.is_file())
    }
}

/// Le registre des commandes est exactement celui du shell
/// (`tools/verifie-commandes-internes.py`), plus celles de cette fenetre.
fn interne(nom: &str) -> bool { commandes::fiche(nom).is_some_and(|f| f.famille != "fenetre") }

pub struct Terminal {
    lignes: Vec<Ligne>,
    saisie: LigneCommande,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    agent: Agent,
    travail: Option<(Travail, Instant)>,
    /// La ligne que le programme n'a pas finie, en octets.
    partiel: Vec<u8>,
    visible: Option<Ligne>,
    assistant: Option<Programme>,
    /// La palette « / », et l'option visee d'une fleche.
    palette: Vec<Fiche>,
    choix: usize,
    pub presse_papiers: Vec<u8>,
    pub demandes: Vec<Demande>,
}

fn premier_mot(s: &str) -> &str { s.split_ascii_whitespace().next().unwrap_or("") }

impl Terminal {
    pub fn neuf() -> Self {
        // La ou le bureau l'a ouverte.
        let mut t = Self::vide(std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")));
        t.accueil();
        t.systeme("", true);
        t
    }

    fn vide(cwd: PathBuf) -> Self {
        Terminal {
            lignes: Vec::new(), saisie: Default::default(), cwd, env: Vec::new(), agent: Default::default(), travail: None,
            partiel: Vec::new(), visible: None, assistant: None, palette: Vec::new(), choix: 0,
            presse_papiers: Vec::new(), demandes: Vec::new(),
        }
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
        self.borne();
    }

    fn borne(&mut self) {
        let trop = self.lignes.len().saturating_sub(MEMOIRE);
        self.lignes.drain(..trop);
    }

    // --- Ce que la personne demande ----------------------------------------------

    fn soumet(&mut self) {
        let ligne = self.saisie.valide();
        self.palette.clear();
        let cmd = ligne.trim().to_string();
        if cmd.is_empty() { return }
        self.pousse(Genre::Moi, &cmd);
        if let Some(brut) = cmd.strip_prefix('!') { return self.lance(brut.trim(), "") }
        if let Some(reste) = cmd.strip_prefix('/').filter(|r| !premier_mot(r).contains('/')) {
            let nom = premier_mot(reste);
            if let Some(f) = commandes::fiche(nom) { return self.choisie(f, reste) }
            if self.ici().resout(&cmd).is_none() {
                let proches: Vec<String> = commandes::cherche(nom).iter().take(4).map(|f| format!("/{}", f.nom)).collect();
                let mut t = format!("Aucune commande /{nom}.");
                if !proches.is_empty() { t += &format!(" Peut-être : {}", proches.join("  ")) }
                return self.pousse(Genre::Note, &t);
            }
        }
        self.interprete(&cmd);
    }

    fn ici(&self) -> Ici<'_> { Ici { cwd: &self.cwd, env: &self.env } }

    fn interprete(&mut self, cmd: &str) {
        let s = self.agent.interprete(cmd, &Ici { cwd: &self.cwd, env: &self.env });
        self.suit(s);
    }

    /// Une commande choisie dans la palette, ou tapee avec « / ».
    fn choisie(&mut self, f: Fiche, ligne: &str) {
        match f.nom {
            "aide" => return self.interprete("ia"),
            "assistant" => {
                let q = ligne["assistant".len()..].trim().to_string();
                if q.is_empty() { self.pousse(Genre::Note, "Écrivez la question après : /assistant pourquoi le ciel est bleu") }
                else { self.demande(&q) }
                return;
            }
            _ => {}
        }
        if f.accord() {
            let s = self.agent.demande_accord(ligne.to_string(), f.dit);
            return self.suit(s);
        }
        self.lance(ligne, f.dit)
    }

    fn suit(&mut self, s: Suite) {
        match s {
            Suite::Dit(t) => self.pousse(Genre::Note, &t),
            Suite::Execute { ligne, dit } => self.lance(&ligne, dit),
            Suite::Choisis => self.choix = self.agent.prudente(),
            Suite::Demande(q) => self.demande(&q),
        }
    }

    fn repond(&mut self, i: usize) {
        let s = self.agent.repond(i, &Ici { cwd: &self.cwd, env: &self.env });
        self.choix = 0;
        self.suit(s);
    }

    // --- Ce qui tourne -------------------------------------------------------------

    pub fn occupe(&self) -> bool { self.travail.is_some() }

    /// Ce qui reveille la fenetre quand il y a du nouveau ; -1 sinon.
    pub fn fd(&self) -> RawFd {
        match self.travail.as_ref().map(|t| &t.0) {
            Some(Travail::Systeme { s, .. }) => s.fd(),
            Some(Travail::Programme(p)) => p.fd(),
            Some(Travail::Question) => self.assistant.as_ref().map_or(-1, |a| a.fd()),
            None => -1,
        }
    }

    fn termine(&mut self, reussi: bool) {
        if let Some(l) = self.lignes.iter_mut().rev().find(|l| matches!(l.genre, Genre::Action(Etat::EnCours))) {
            l.genre = Genre::Action(if reussi { Etat::Reussi } else { Etat::Rate });
            let ms = self.travail.as_ref().map_or(0, |(_, debut)| debut.elapsed().as_millis());
            if ms >= 1000 { l.detail += &format!("  ({} s)", ms / 1000) }
            // Le nom seul : ses valeurs restent chez l'utilisateur.
            bo::journal(&format!("BOUCHAUD_COMMANDE_FIN nom={} reussi={} ms={ms}", premier_mot(&l.texte), reussi as u8));
        }
        self.travail = None;
        self.visible = None;
        self.partiel.clear();
    }

    /// Demande au bureau d'executer `ligne`.
    fn systeme(&mut self, ligne: &str, muette: bool) {
        match Systeme::neuf(&self.cwd, ligne) {
            Ok((s, charge)) => {
                self.travail = Some((Travail::Systeme { s, muette }, Instant::now()));
                self.demandes.push(Demande::Commande(charge));
            }
            Err(e) => {
                self.pousse(Genre::Erreur, &e.to_string());
                self.termine(false);
            }
        }
    }

    /// Le programme et ses arguments, si la ligne n'est que cela.
    fn programme(&self, cmd: &str) -> Option<Vec<String>> {
        // Une ligne a operateur, a variable ou a etoile va au shell ; entre
        // guillemets, c'est du texte (`python3 -c "import os; print(1)"`).
        if mots::octets(cmd).any(|(_, b, p)| match p {
            Protection::Aucune => matches!(b, b';' | b'&' | b'|' | b'>' | b'<' | b'$' | b'\\' | b'`' | b'*' | b'?'),
            Protection::Double => b == b'$',
            Protection::Simple => false,
        }) { return None }
        let m = mots::mots(cmd);
        let exec = m.first() == Some(&"exec");
        let args = &m[exec as usize..];
        let nom = *args.first()?;
        if !exec && interne(nom) { return None }
        let chemin = self.ici().resout(nom)?;
        if std::fs::metadata(&chemin).ok()?.permissions().mode() & 0o111 == 0 { return None }
        let mut v = vec![chemin.to_string_lossy().into_owned()];
        v.extend(args[1..].iter().map(|a| a.to_string()));
        Some(v)
    }

    fn lance(&mut self, cmd: &str, dit: &str) {
        let nom = premier_mot(cmd);
        if nom.is_empty() { return }
        if matches!(cmd, "exit" | "logout") { return self.demandes.push(Demande::Ferme) }
        if cmd == "clear" { return self.lignes.clear() }
        let detail = if dit.is_empty() { commandes::fiche(nom).map_or("", |f| f.dit) } else { dit };
        self.lignes.push(Ligne { genre: Genre::Action(Etat::EnCours), texte: cmd.to_string(), detail: detail.to_string() });

        // L'editeur plein ecran prendrait le clavier du bureau : Notes ouvre le
        // fichier a sa place.
        if let Some(fichier) = cmd.split_ascii_whitespace().nth(1).filter(|_| matches!(nom, "nano" | "edit")) {
            let trouve = std::fs::canonicalize(self.cwd.join(fichier));
            let message = match &trouve {
                Ok(c) => format!("{} : ouvert dans Notes", c.display()),
                Err(_) => format!("{fichier} : fichier introuvable"),
            };
            self.pousse(if trouve.is_ok() { Genre::Sortie } else { Genre::Erreur }, &message);
            self.termine(trouve.is_ok());
            if let Ok(c) = trouve { self.demandes.push(Demande::Notes(c.to_string_lossy().into_owned())) }
            return;
        }
        if let Some(args) = self.programme(cmd) {
            match Programme::lance(&args, &self.cwd, &self.env, false) {
                Ok(p) => self.travail = Some((Travail::Programme(p), Instant::now())),
                Err(e) => {
                    self.pousse(Genre::Erreur, &format!("{} : {e}", args[0]));
                    self.termine(false);
                }
            }
            return;
        }
        self.systeme(cmd, false);
    }

    /// Une question libre : l'Assistant repond ici, avec son modele, ses fiches
    /// et ses permissions a lui. Il reste eveille quelques minutes pour la suite.
    fn demande(&mut self, question: &str) {
        self.lignes.push(Ligne { genre: Genre::Action(Etat::EnCours), texte: "Assistant".to_string(),
            detail: "Le modèle qui tourne sur cette machine".to_string() });
        let question = format!("{}\n", question.replace(['\n', '\r'], " "));
        if !self.assistant.as_mut().is_some_and(|a| a.dit(question.as_bytes())) {
            self.assistant = None;
            match Programme::lance(&[ASSISTANT.to_string(), "--terminal".to_string()], &self.cwd, &self.env, true) {
                Ok(mut c) => { c.dit(question.as_bytes()); self.assistant = Some(c); }
                Err(e) => {
                    self.pousse(Genre::Erreur, &format!("L'Assistant n'est pas disponible : {e}"));
                    self.pousse(Genre::Note, "Je réponds sans lui aux questions sur cette machine. Tapez / pour voir ce que je sais faire.");
                    return self.termine(false);
                }
            }
        }
        bo::journal(&format!("BOUCHAUD_COMMANDE_QUESTION octets={}", question.len()));
        self.travail = Some((Travail::Question, Instant::now()));
    }

    fn interromps(&mut self) {
        match self.travail.as_ref().map(|t| &t.0) {
            None => return,
            // Un programme meurt ; une commande du shell finit, sans la suite de la ligne.
            Some(Travail::Systeme { muette, .. }) => {
                if !muette { self.demandes.push(Demande::Interromps) }
                return;
            }
            // Le programme meurt avec son `Programme`.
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
        self.borne();
    }

    fn finit_la_ligne(&mut self, genre: Genre) { if !self.partiel.is_empty() { self.publie(genre) } }

    /// Ce qui est arrive depuis la derniere fois.
    pub fn pompe(&mut self) {
        match self.travail.as_mut().map(|t| &mut t.0) {
            None => {}
            Some(Travail::Systeme { s, muette }) => {
                let (muette, Some(r)) = (*muette, s.releve()) else { return };
                if let Some(r) = &r {
                    self.cwd = r.cwd.clone().into();
                    self.env = r.env.clone();
                }
                if muette { self.travail = None; return }
                match r {
                    Some(r) => {
                        self.recoit(r.sortie.as_bytes(), Genre::Sortie);
                        self.finit_la_ligne(Genre::Sortie);
                        self.termine(r.code == 0);
                    }
                    None => {
                        self.pousse(Genre::Erreur, "Le système n'a pas répondu.");
                        self.termine(false);
                    }
                }
            }
            Some(Travail::Programme(p)) => {
                let (octets, code) = p.releve();
                self.recoit(&octets, Genre::Sortie);
                let Some(code) = code else { return };
                self.finit_la_ligne(Genre::Sortie);
                if code != 0 { self.pousse(Genre::Erreur, &format!("code de sortie {code}")) }
                self.termine(code == 0);
            }
            Some(Travail::Question) => {
                let Some(a) = &mut self.assistant else { return self.termine(false) };
                let (octets, code) = a.releve();
                let fini = self.recoit(&octets, Genre::Reponse);
                if !fini && code.is_none() { return }
                self.finit_la_ligne(Genre::Reponse);
                if code.is_some() { self.assistant = None }
                self.termine(fini);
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
    fn prend_palette(&mut self, i: usize, lance: bool) {
        let Some(f) = self.palette.get(i).copied() else { return };
        self.remplace(&format!("/{}{}", f.nom, if f.exige() || !lance { " " } else { "" }));
        self.palette.clear();
        if lance && !f.exige() { self.soumet() }
    }

    fn deplace(&mut self, n: usize, haut: bool) {
        if n > 0 { self.choix = if haut { (self.choix + n - 1) % n } else { (self.choix + 1) % n } }
    }

    pub fn touche(&mut self, code: u32, unicode: u32, modificateurs: u32) {
        let ctrl = modificateurs & touche::CTRL != 0;
        let lettre = (code == touche::CARACTERE).then(|| char::from_u32(unicode)).flatten().map(|c| c.to_ascii_lowercase());
        self.saisie.defil = match code {
            touche::PAGE_HAUT => { self.saisie.defil = (self.saisie.defil + 10).min(self.lignes.len() * 2); return }
            touche::PAGE_BAS => { self.saisie.defil = self.saisie.defil.saturating_sub(10); return }
            _ => 0,
        };
        if code == touche::ECHAP { return self.echap() }
        if let Some((_, options)) = self.agent.question() {
            let n = options.len();
            return match (code, lettre) {
                (touche::HAUT, _) => self.deplace(n, true),
                (touche::BAS | touche::TABULATION, _) => self.deplace(n, false),
                (touche::ENTREE, _) => self.repond(self.choix),
                (_, Some('c')) if ctrl => self.repond(n),
                (_, Some('o' | 'y')) if n == 2 => self.repond(0),
                (_, Some('n')) => self.repond(n),
                (_, Some(c @ '1'..='9')) if (c as usize - '1' as usize) < n => self.repond(c as usize - '1' as usize),
                _ => {}
            };
        }
        let palette = self.palette.len();
        match (code, lettre) {
            (touche::ENTREE, _) if self.occupe() => {}
            (touche::ENTREE, _) if palette > 0 => self.prend_palette(self.choix, true),
            (touche::ENTREE, _) => self.soumet(),
            (touche::TABULATION, _) if palette > 0 => self.prend_palette(self.choix, false),
            (touche::TABULATION, _) => self.complete(),
            (touche::HAUT, _) if palette > 0 => self.deplace(palette, true),
            (touche::BAS, _) if palette > 0 => self.deplace(palette, false),
            (touche::HAUT | touche::BAS, _) => self.saisie.remonte(code == touche::HAUT),
            // Ctrl+C interrompt ou abandonne la ligne, Ctrl+L efface, Ctrl+V colle.
            (_, Some('c')) if ctrl => {
                if self.occupe() { self.interromps() } else { self.saisie.saisie.prend(); self.cherche() }
            }
            (_, Some('l')) if ctrl => self.lignes.retain(|l| matches!(l.genre, Genre::Action(Etat::EnCours))),
            (_, Some('v')) if ctrl => {
                self.saisie.saisie.insere(&String::from_utf8_lossy(&self.presse_papiers), LIGNE_MAX);
                self.cherche();
            }
            _ => if let Some(g) = touche::geste(code, unicode) {
                if self.saisie.saisie.geste(g, ctrl, LIGNE_MAX) || matches!(g, Geste::Caractere(_)) { self.cherche() }
            },
        }
    }

    /// Tab : le nom de la commande, ou le chemin.
    fn complete(&mut self) {
        let avant = self.saisie.saisie.avant().to_string();
        if avant.is_empty() { return }
        let (suite, reponses) = complements(&avant, &self.cwd);
        if !suite.is_empty() { self.saisie.saisie.insere(&suite, LIGNE_MAX) }
        else if reponses.len() > 1 {
            let mut t = reponses.iter().take(40).map(|r| r.as_str()).collect::<Vec<_>>().join("  ");
            if reponses.len() > 40 { t.push_str(" …") }
            self.pousse(Genre::Note, &t);
        }
    }

    /// Echap abandonne ce qui est en cours ; il ne ferme jamais la fenetre.
    fn echap(&mut self) {
        if self.agent.question().is_some() { self.repond(usize::MAX) }
        else if !self.palette.is_empty() { self.saisie.saisie.prend(); self.palette.clear() }
        else if self.occupe() { self.interromps() }
        else { self.saisie.saisie.prend(); }
    }

    pub fn molette(&mut self, delta: i32) {
        self.saisie.defil = (self.saisie.defil as i32 + delta * 3).clamp(0, self.lignes.len() as i32 * 2) as usize;
    }

    /// Un clic sur une option la choisit.
    pub fn clic(&mut self, x: i32, y: i32, (l, h): (i32, i32)) {
        if x < 0 || y < MARGE { return }
        let image = self.compose(l, h);
        let Some(&(_, i)) = image.cibles.iter().find(|(r, _)| *r == ((y - MARGE) / CASE_H) as usize) else { return };
        if self.agent.question().is_some() { self.repond(i) }
        else if !self.occupe() { self.prend_palette(i, true) }
    }

    // --- Mise en page --------------------------------------------------------------------

    pub fn compose(&self, l: i32, h: i32) -> console::Image {
        let question = self.agent.question();
        let palette: Vec<(String, String)> = self.palette.iter()
            .map(|f| (format!("/{} {}", f.nom, f.arguments), f.dit.to_string())).collect();
        let quoi = self.travail.as_ref().filter(|(t, _)| !matches!(t, Travail::Systeme { muette: true, .. })).map(|(t, debut)| {
            let verbe = if matches!(t, Travail::Question) { "Réflexion" } else { "Exécution" };
            let e = debut.elapsed();
            (format!("{verbe}… ({} s · Échap pour interrompre)", e.as_secs()), (e.as_millis() / BATTEMENT.as_millis()) as u64)
        });
        let nom = self.env.iter().find(|(k, _)| k == "USER").map_or("", |(_, v)| v);
        let gauche = if nom.is_empty() { self.cwd.display().to_string() } else { format!("{nom} · {}", self.cwd.display()) };
        let vue = Vue {
            lignes: &self.lignes,
            partiel: self.visible.as_ref(),
            occupe: quoi.as_ref().map(|(q, b)| (q.as_str(), *b)),
            question: question.as_ref().map(|(titre, options)| Liste { titre, options, choix: self.choix }),
            avant: self.saisie.saisie.avant(),
            texte: self.saisie.saisie.texte(),
            invite: "Demandez quelque chose, ou tapez une commande",
            palette: (!palette.is_empty()).then_some(Liste { titre: &[], options: &palette, choix: self.choix }),
            gauche: &gauche,
            droite: "/ commandes · Tab complète · Assistant local",
            defil: self.saisie.defil,
        };
        console::compose(&vue, ((l - 2 * MARGE).max(0) / CASE_L) as usize, ((h - 2 * MARGE).max(0) / CASE_H) as usize)
    }
}

/// Ce que Tab ajoute, et toutes les reponses possibles : le premier mot est une
/// commande, les suivants des chemins.
fn complements(texte: &str, cwd: &Path) -> (String, Vec<String>) {
    let debut = texte.rfind(' ').map_or(0, |i| i + 1);
    let prefixe = &texte[debut..];
    let mut c: Vec<String> = if debut == 0 && !prefixe.contains('/') {
        commandes::registre().filter(|f| f.famille != "fenetre" && f.nom.starts_with(prefixe)).map(|f| f.nom.to_string()).collect()
    } else {
        let (dossier, base) = prefixe.rfind('/').map_or(("", prefixe), |i| prefixe.split_at(i + 1));
        std::fs::read_dir(cwd.join(dossier)).into_iter().flatten().flatten()
            .filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with(base))
            .map(|n| format!("{dossier}{n}")).collect()
    };
    c.sort();
    let commun = c.iter().skip(1).fold(c.first().map_or("", |s| s.as_str()), |p, s| {
        let n = p.char_indices().zip(s.chars()).find(|((_, a), b)| a != b).map_or(p.len().min(s.len()), |((i, _), _)| i);
        &p[..n]
    });
    (commun.get(prefixe.len()..).unwrap_or("").to_string(), c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::time::Duration;

    fn essai(nom: &str) -> (PathBuf, Terminal) {
        let d = std::env::temp_dir().join(format!("commande-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("dossier")).unwrap();
        std::fs::write(d.join("note.txt"), "x").unwrap();
        let mut t = Terminal::vide(d.clone());
        t.env = vec![("PATH".into(), "/bin:/usr/bin".into())];
        (d, t)
    }
    fn tape(t: &mut Terminal, s: &str) { for c in s.chars() { t.touche(touche::CARACTERE, c as u32, 0) } }
    fn entre(t: &mut Terminal, s: &str) { tape(t, s); t.touche(touche::ENTREE, 0, 0) }
    fn attend(t: &mut Terminal) {
        for _ in 0..1000 {
            if !t.occupe() { return }
            t.pompe();
            std::thread::sleep(Duration::from_millis(3));
        }
        panic!("n'a pas fini");
    }
    fn dernier(t: &Terminal) -> (Genre, &str) { let l = t.lignes.last().unwrap(); (l.genre, &l.texte) }
    /// Ce qui est demande au bureau, et le bout du tube qu'on lui confie.
    fn demandee(t: &mut Terminal) -> (Vec<u8>, std::fs::File) {
        let Some(Demande::Commande(c)) = t.demandes.pop() else { panic!("rien demande") };
        // SAFETY : ce bout du tube nous est cede par `Systeme::neuf`.
        let f = unsafe { std::fs::File::from_raw_fd(i32::from_le_bytes(c[..4].try_into().unwrap())) };
        (c[4..].to_vec(), f)
    }

    #[test]
    fn un_programme_tourne_ici_une_commande_part_au_bureau() {
        let (d, mut t) = essai("lance");
        entre(&mut t, "/bin/echo bonjour \"a;b\"");
        assert!(t.demandes.is_empty(), "un programme ne passe pas par le bureau");
        attend(&mut t);
        assert_eq!(dernier(&t), (Genre::Sortie, "bonjour a;b"));
        assert_eq!(t.lignes[t.lignes.len() - 2].genre, Genre::Action(Etat::Reussi));

        entre(&mut t, "pwd ; ls");
        let (c, mut bureau) = demandee(&mut t);
        assert_eq!(c, [d.to_str().unwrap().as_bytes(), b"\0pwd ; ls"].concat());
        let mut r = 5u32.to_le_bytes().to_vec();
        r.extend(b"/tmp\n");
        r.extend(0i32.to_le_bytes());
        r.extend(b"/tmp\0PATH=/bin\0X=1");
        bureau.write_all(&r).unwrap();
        t.pompe();
        assert!(t.occupe(), "la reponse n'est entiere qu'une fois le tube ferme");
        drop(bureau);
        attend(&mut t);
        assert_eq!((dernier(&t), t.cwd.as_path()), ((Genre::Sortie, "/tmp"), Path::new("/tmp")));
        assert_eq!(t.env[1], ("X".into(), "1".into()));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn le_bureau_qui_renonce_n_arrete_pas_la_fenetre() {
        let (d, mut t) = essai("renonce");
        entre(&mut t, "uptime");
        drop(demandee(&mut t));
        attend(&mut t);
        assert_eq!(dernier(&t).0, Genre::Erreur);
        // Le premier echange, lui, n'affiche rien.
        let n = t.lignes.len();
        t.systeme("", true);
        drop(demandee(&mut t));
        attend(&mut t);
        assert_eq!(t.lignes.len(), n);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn echap_interrompt_un_programme_et_refuse_un_accord() {
        let (d, mut t) = essai("echap");
        entre(&mut t, "/bin/sleep 30");
        assert!(t.occupe());
        t.touche(touche::ECHAP, 0, 0);
        assert!(!t.occupe());
        assert_eq!(dernier(&t), (Genre::Note, "Interrompu."));
        // Un accord grave vise « non » d'abord : Entree ne lance rien.
        entre(&mut t, "/poweroff");
        assert_eq!((t.agent.question().is_some(), t.choix), (true, 1));
        t.touche(touche::ENTREE, 0, 0);
        assert!(t.agent.question().is_none() && t.demandes.is_empty() && !t.occupe());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn tab_complete_commandes_et_chemins() {
        let (d, mut t) = essai("tab");
        assert_eq!(complements("upti", &d), ("me".into(), vec!["uptime".into()]));
        assert_eq!(complements("cat no", &d).0, "te.txt");
        assert_eq!(complements("ls ./do", &d).0, "ssier");
        assert_eq!(complements("cat ", &d), (String::new(), vec!["dossier".into(), "note.txt".into()]));
        tape(&mut t, "cat n");
        t.touche(touche::TABULATION, 0, 0);
        assert_eq!(t.saisie.saisie.texte(), "cat note.txt");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn la_palette_filtre_et_nano_ouvre_notes() {
        let (d, mut t) = essai("palette");
        tape(&mut t, "/upt");
        assert_eq!(t.palette.first().map(|f| f.nom), Some("uptime"));
        t.touche(touche::ENTREE, 0, 0);
        assert!(demandee(&mut t).0.ends_with(b"\0uptime"));
        attend(&mut t);
        entre(&mut t, "nano note.txt");
        let vrai = std::fs::canonicalize(d.join("note.txt")).unwrap();
        assert_eq!(t.demandes.pop(), Some(Demande::Notes(vrai.to_string_lossy().into_owned())));
        entre(&mut t, "exit");
        assert_eq!(t.demandes.pop(), Some(Demande::Ferme));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn les_couleurs_d_un_terminal_ne_s_affichent_pas() {
        let (d, mut t) = essai("couleurs");
        t.recoit(b"\x1b[31mrouge\x1b[0m\tsuite\r\nfin", Genre::Sortie);
        assert_eq!(dernier(&t), (Genre::Sortie, "rouge    suite"));
        assert_eq!(t.visible.as_ref().unwrap().texte, "fin");
        std::fs::remove_dir_all(d).unwrap();
    }
}
