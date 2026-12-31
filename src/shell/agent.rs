//! L'agent du terminal : une phrase devient une commande.
//!
//! BOUCHAUD_AGENT_TERMINAL_V1. Comprendre est le travail de
//! `system/agent-core` ; ici, la conversation : repondre, demander l'accord,
//! laisser choisir. La commande obtenue est RENDUE au terminal, qui l'execute
//! comme si elle avait ete tapee. L'agent n'a donc aucun droit a lui : la
//! session, les permissions et les refus sont ceux de l'utilisateur.
//!
//! Les scripts (`run_batch`, `run`) ne passent jamais par ici : une faute de
//! frappe dans un script reste une erreur 127.
use alloc::{format, string::{String, ToString}, vec::Vec};
use bouchaud_agent_core::{comprend, Proposition, Reponse, Risque};

/// Ou la ligne est tapee : le shell texte du noyau, ou Bouchaud Commande.
pub(crate) trait Lieu {
    /// Une commande interne du shell porte-t-elle ce nom ?
    fn interne(&self, nom: &str) -> bool;
    fn programme(&self, nom: &str) -> bool;
    fn est_dossier(&self, chemin: &str) -> bool;
    fn note(&self, ligne: &str);
}

/// Ce que le terminal doit faire de la ligne saisie.
pub(crate) enum Suite {
    /// Executer `ligne` ; `dit` : ce qu'elle fait, si l'agent l'a traduite.
    Execute { ligne: String, dit: &'static str },
    /// Afficher ce texte, et rien d'autre.
    Dit(String),
    /// Montrer le choix de [`Agent::question`].
    Choisis,
    /// Une question libre, pour l'Assistant de cette machine.
    Demande(String),
}

/// L'etat d'UN terminal : ce que l'agent attend de son utilisateur.
#[derive(Default)]
pub(crate) struct Agent { attente: Vec<Proposition>, choix: bool }

/// Les commandes dont le nom est aussi un mot courant : « volume a 50 »,
/// « ip de ma machine ». Suivies d'un petit mot, c'est une phrase.
const AUSSI_DES_MOTS: &[&str] = &["ip", "arp", "dns", "ping", "route", "volume", "services", "date",
    "kill", "version", "reboot", "wifi", "bluetooth", "journal",
    "python", "git", "apparence", "session", "permissions", "installer", "run", "type"];
const PETITS_MOTS: &[&str] = &["de", "du", "des", "le", "la", "les", "un", "une", "mon", "ma", "mes", "a", "à",
    "est", "sont", "en", "au", "sur", "vers", "the", "my"];

fn est_une_phrase(ligne: &str, ici: &impl Lieu) -> bool {
    let mut mots = ligne.split_ascii_whitespace();
    let Some(premier) = mots.next() else { return false };
    if premier.contains(['/', '=', '$']) || ligne.contains(['|', '>', '<', ';', '&']) { return false }
    if ici.interne(premier) {
        return AUSSI_DES_MOTS.contains(&premier) && mots.next().is_some_and(|m| PETITS_MOTS.contains(&m));
    }
    !ici.programme(premier)
}

/// « Montre le contenu de /etc » : la phrase ne dit pas si c'est un fichier ou
/// un dossier, le systeme de fichiers si.
fn ajuste(ligne: String, ici: &impl Lieu) -> String {
    match ligne.strip_prefix("cat ") {
        Some(chemin) if ici.est_dossier(chemin) => format!("ls -l {}", chemin),
        _ => ligne,
    }
}

const ANNULE: &str = "Annulé, rien n'a été modifié.";

impl Agent {
    /// La question en suspens : son titre, puis ses reponses. Le refus est
    /// toujours la derniere.
    pub(crate) fn question(&self) -> Option<(Vec<String>, Vec<(String, String)>)> {
        let p = self.attente.first()?;
        if self.choix {
            let mut o: Vec<(String, String)> = self.attente.iter().map(|p| (p.dit.to_string(), p.ligne.clone())).collect();
            o.push(("Rien de tout cela".to_string(), String::new()));
            return Some((alloc::vec!["Vous voulez peut-être :".to_string()], o));
        }
        let mut titre = alloc::vec![format!("{} ?", p.dit), format!("$ {}", p.ligne)];
        if p.risque == Risque::Danger { titre.push("Effet immédiat, sans retour en arrière automatique.".to_string()) }
        Some((titre, alloc::vec![("Oui".to_string(), String::new()), ("Non".to_string(), "ne rien faire".to_string())]))
    }

    /// La reponse visee d'abord : jamais « oui » quand l'effet est sans retour.
    pub(crate) fn prudente(&self) -> usize {
        (!self.choix && self.attente.first().is_some_and(|p| p.risque == Risque::Danger)) as usize
    }

    pub(crate) fn repond(&mut self, i: usize, ici: &impl Lieu) -> Suite {
        let attente = core::mem::take(&mut self.attente);
        match attente.get(i) {
            Some(p) if self.choix => self.propose(p.clone(), ici),
            Some(p) => self.execute(p.clone(), ici),
            None => Suite::Dit(ANNULE.to_string()),
        }
    }

    /// La meme question dans le shell texte, ou l'on repond d'un mot.
    pub(crate) fn question_ecrite(&self) -> String {
        let Some((titre, options)) = self.question() else { return String::new() };
        let mut t = titre.join("\n  ");
        if !self.choix { t.push_str("\n(o/n)"); return t }
        for (i, (nom, ligne)) in options.iter().enumerate() { t.push_str(&format!("\n  {}. {}  {}", i + 1, nom, ligne)) }
        t
    }

    /// La ligne repond-elle a la question en suspens ? Toute autre ligne
    /// l'abandonne et se lit normalement.
    pub(crate) fn reponse_ecrite(&mut self, ligne: &str, ici: &impl Lieu) -> Option<Suite> {
        if self.attente.is_empty() { return None }
        let mot = ligne.trim().to_lowercase();
        let i = match mot.as_str() {
            "n" | "non" | "no" | "annule" | "annuler" => usize::MAX,
            "o" | "oui" | "y" | "yes" | "ok" if !self.choix => 0,
            _ if self.choix => mot.parse::<usize>().ok()?.checked_sub(1)?,
            _ => return None,
        };
        Some(self.repond(i, ici))
    }

    /// Demander l'accord avant cette commande, d'ou qu'elle vienne.
    pub(crate) fn demande_accord(&mut self, ligne: String, dit: &'static str) -> Suite {
        self.attente = alloc::vec![Proposition { ligne, dit, risque: Risque::Danger }];
        self.choix = false;
        Suite::Choisis
    }

    pub(crate) fn interprete(&mut self, ligne: &str, ici: &impl Lieu) -> Suite {
        let ligne = ligne.trim();
        self.attente.clear();
        let force = ligne.strip_prefix('?').or_else(|| ligne.strip_prefix("ia "));
        if force.is_none() && ligne != "ia" && !est_une_phrase(ligne, ici) {
            return Suite::Execute { ligne: ligne.to_string(), dit: "" };
        }
        match comprend(force.unwrap_or(if ligne == "ia" { "aide" } else { ligne })) {
            Reponse::Commande(p) => self.propose(p, ici),
            Reponse::Manque { dit, quoi } => Suite::Dit(format!("{}. {}", dit, quoi)),
            Reponse::Info(dit) => Suite::Dit(dit.to_string()),
            Reponse::Choix(c) => { self.attente = c; self.choix = true; Suite::Choisis }
            // Un seul mot inconnu est d'abord une commande mal tapee.
            Reponse::HorsSujet if force.is_none() && !ligne.contains(' ') =>
                Suite::Execute { ligne: ligne.to_string(), dit: "" },
            Reponse::HorsSujet => Suite::Demande(force.unwrap_or(ligne).trim().to_string()),
        }
    }

    /// Une lecture part tout de suite ; tout le reste demande un accord.
    fn propose(&mut self, p: Proposition, ici: &impl Lieu) -> Suite {
        if p.risque == Risque::Lecture { return self.execute(p, ici) }
        self.attente = alloc::vec![p];
        self.choix = false;
        Suite::Choisis
    }

    fn execute(&mut self, p: Proposition, ici: &impl Lieu) -> Suite {
        let ligne = ajuste(p.ligne, ici);
        // Le nom de la commande seul : ses valeurs restent chez l'utilisateur.
        ici.note(&format!("BOUCHAUD_AGENT_TERMINAL commande={} risque={:?}",
            ligne.split(' ').next().unwrap_or(""), p.risque));
        Suite::Execute { ligne, dit: p.dit }
    }
}
