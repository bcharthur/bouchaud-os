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
use crate::fs::ramfs::{self, NodeKind};
use alloc::{format, string::{String, ToString}, vec::Vec};
use bouchaud_agent_core::{comprend, Proposition, Reponse, Risque};

/// Ce que le terminal doit faire de la ligne saisie.
pub(crate) enum Suite {
    /// Executer `ligne`, apres avoir affiche `entete` si l'agent l'a traduite.
    Execute { ligne: String, entete: Option<String> },
    /// Afficher ce texte, et rien d'autre.
    Dit(String),
}

/// L'etat d'UN terminal : ce que l'agent attend de son utilisateur.
#[derive(Default)]
pub(crate) struct Agent { attente: Vec<Proposition>, choix: bool }

/// Les commandes dont le nom est aussi un mot courant : « volume a 50 »,
/// « ip de ma machine ». Suivies d'un petit mot, c'est une phrase.
const AUSSI_DES_MOTS: &[&str] = &["ip", "arp", "dns", "ping", "route", "volume", "services", "date", "session",
    "kill", "version", "reboot", "wifi", "bluetooth", "journal"];
const PETITS_MOTS: &[&str] = &["de", "du", "des", "le", "la", "les", "un", "une", "mon", "ma", "mes", "a", "à",
    "est", "sont", "en", "au", "sur", "vers", "the", "my"];

fn est_une_phrase(ligne: &str, cwd: usize) -> bool {
    let mut mots = ligne.split_ascii_whitespace();
    let Some(premier) = mots.next() else { return false };
    if premier.contains(['/', '=', '$']) || ligne.contains(['|', '>', '<', ';', '&']) { return false }
    if super::INTERNES.contains(&premier) {
        return AUSSI_DES_MOTS.contains(&premier) && mots.next().is_some_and(|m| PETITS_MOTS.contains(&m));
    }
    super::commands::resout_programme(premier, cwd).is_none()
}

/// « Montre le contenu de /etc » : la phrase ne dit pas si c'est un fichier ou
/// un dossier, le systeme de fichiers si.
fn ajuste(ligne: String, cwd: usize) -> String {
    let Some(chemin) = ligne.strip_prefix("cat ") else { return ligne };
    let fs = ramfs::fs();
    match fs.resolve(chemin, cwd) {
        Some(i) if fs.nodes[i].kind == NodeKind::Dir => format!("ls -l {}", chemin),
        _ => ligne,
    }
}

impl Agent {
    pub(crate) fn interprete(&mut self, ligne: &str, cwd: usize) -> Suite {
        let ligne = super::trim(ligne);
        let attente = core::mem::take(&mut self.attente);
        if !attente.is_empty() {
            let mot = ligne.to_lowercase();
            if matches!(mot.as_str(), "n" | "non" | "no" | "annule" | "annuler") {
                return Suite::Dit("Annulé, rien n'a été modifié.".to_string());
            }
            if self.choix {
                let i = mot.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                if let Some(p) = i.and_then(|i| attente.get(i)) { return self.propose(p.clone(), cwd) }
                if i.is_some() { return Suite::Dit("Ce numéro n'est pas dans la liste.".to_string()) }
            } else if matches!(mot.as_str(), "o" | "oui" | "y" | "yes" | "ok") {
                return self.execute(attente[0].clone(), cwd);
            }
            // Toute autre ligne abandonne la question et se lit normalement.
        }
        let force = ligne.strip_prefix('?').or_else(|| ligne.strip_prefix("ia "));
        if force.is_none() && ligne != "ia" && !est_une_phrase(ligne, cwd) {
            return Suite::Execute { ligne: ligne.to_string(), entete: None };
        }
        match comprend(force.unwrap_or(if ligne == "ia" { "aide" } else { ligne })) {
            Reponse::Commande(p) => self.propose(p, cwd),
            Reponse::Manque { dit, quoi } => Suite::Dit(format!("{}. {}", dit, quoi)),
            Reponse::Info(dit) => Suite::Dit(dit.to_string()),
            Reponse::Choix(c) => {
                let mut t = String::from("Vous voulez peut-être :");
                for (i, p) in c.iter().enumerate() { t.push_str(&format!("\n  {}. {}  ->  {}", i + 1, p.dit, p.ligne)) }
                t.push_str("\nTapez le numéro.");
                self.attente = c;
                self.choix = true;
                Suite::Dit(t)
            }
            // Un seul mot inconnu est d'abord une commande mal tapee.
            Reponse::HorsSujet if force.is_none() && !ligne.contains(' ') =>
                Suite::Execute { ligne: ligne.to_string(), entete: None },
            Reponse::HorsSujet => Suite::Dit(
                "Je n'ai pas compris. Je réponds aux questions sur cette machine, par exemple :\n  c'est quoi mon ip\n  montre-moi la table arp\n  il reste combien de place".to_string()),
        }
    }

    /// Une lecture part tout de suite ; tout le reste demande un accord.
    fn propose(&mut self, p: Proposition, cwd: usize) -> Suite {
        if p.risque == Risque::Lecture { return self.execute(p, cwd) }
        let mut t = format!("{}\n  $ {}", p.dit, p.ligne);
        if p.risque == Risque::Danger { t.push_str("\nAttention : effet immédiat, sans retour en arrière automatique.") }
        t.push_str("\nJe le fais ? (o/n)");
        self.attente = alloc::vec![p];
        self.choix = false;
        Suite::Dit(t)
    }

    fn execute(&mut self, p: Proposition, cwd: usize) -> Suite {
        let ligne = ajuste(p.ligne, cwd);
        // Le nom de la commande seul : ses valeurs restent chez l'utilisateur.
        crate::serial_println!("BOUCHAUD_AGENT_TERMINAL commande={} risque={:?}",
            ligne.split(' ').next().unwrap_or(""), p.risque);
        Suite::Execute { entete: Some(format!("{}\n  $ {}", p.dit, ligne)), ligne }
    }
}
