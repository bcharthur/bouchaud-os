//! BOUCHAUD_INCIDENT_V1 -- une application s'est arretee toute seule : le dire,
//! dire pourquoi avec des mots, et garder ce qu'il faut pour la reparer.
//!
//! Pur : le noyau constate, ce module juge, range et raconte. Rien ne quitte la
//! machine. Les dernieres lignes de l'application vont au recit que la personne
//! demande, jamais a la notification.
use alloc::{format, string::String, vec::Vec};

/// Ce que le noyau sait d'une fin.
#[derive(Clone, Copy, Debug)]
pub struct Fin {
    /// Code de sortie, ou 128 + signal.
    pub code: i32,
    /// Le systeme l'a arretee faute de memoire.
    pub memoire: bool,
    /// Une application native : elle ne rend un code d'erreur que si elle a
    /// echoue. Un programme d'un autre systeme en rend pour toutes sortes de raisons.
    pub native: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incident {
    /// Secondes depuis 1970, heure universelle ; 0 : horloge absente.
    pub quand_s: i64,
    pub application: String,
    pub cause: String,
    /// Combien de temps elle etait restee ouverte.
    pub duree_s: u64,
    /// Ce qu'elle a ecrit en dernier.
    pub trace: String,
}

const SIGINT: i32 = 130;
const SIGKILL: i32 = 137;
const SIGPIPE: i32 = 141;
const SIGTERM: i32 = 143;

/// Pourquoi, avec des mots ; `None` : ce n'est pas un incident. Finie d'elle-meme,
/// ou arretee par quelqu'un, une application n'a rien a expliquer.
pub fn cause(fin: Fin) -> Option<String> {
    Some(match fin.code {
        SIGKILL if fin.memoire => "la machine n'avait plus assez de mémoire".into(),
        0 | SIGINT | SIGKILL | SIGPIPE | SIGTERM => return None,
        135 | 139 => "elle a touché à une mémoire qui n'était pas la sienne".into(),
        136 => "elle a tenté un calcul impossible".into(),
        129.. => "elle est tombée sur un cas qu'elle ne savait pas traiter".into(),
        n if fin.native => format!("elle a signalé une erreur (code {n})"),
        _ => return None,
    })
}

/// Ce qui est arrive a un morceau du systeme : il s'est relance lui-meme.
pub const DU_SYSTEME: &str = "il est tombé sur un cas qu'il ne savait pas traiter";
/// Il est tombe parce que `panic-test` l'a demande : rien n'est a reparer.
pub const DEMANDEE: &str = "un essai demandé au Terminal l'a fait tomber";

/// La cause, avec des mots, de la panique d'un morceau du systeme.
pub fn cause_du_systeme(panique: &str) -> &'static str {
    if panique.starts_with("essai de releve (") { DEMANDEE } else { DU_SYSTEME }
}

const MAX: usize = 30;
const JOUR_S: i64 = 86_400;

#[derive(Default)]
pub struct Registre(Vec<Incident>);

impl Registre {
    pub const fn neuf() -> Self { Self(Vec::new()) }

    /// Rend combien de fois cela lui est arrive depuis un jour, celle-ci comprise.
    pub fn ajoute(&mut self, i: Incident) -> usize {
        if self.0.len() >= MAX { self.0.remove(0); }
        let fois = 1 + self.recents(i.quand_s).filter(|a| a.application == i.application).count();
        self.0.push(i);
        fois
    }

    /// Ceux du dernier jour, le plus recent d'abord.
    pub fn recents(&self, maintenant_s: i64) -> impl Iterator<Item = &Incident> {
        self.0.iter().rev().filter(move |i| (0..JOUR_S).contains(&(maintenant_s - i.quand_s)))
    }

    /// Les donnees de cette application s'en vont : ses lignes aussi.
    pub fn oublie(&mut self, application: &str) { self.0.retain(|i| i.application != application); }

    /// Une ligne par incident.
    pub fn exporte(&self) -> String {
        self.0.iter().map(|i| format!("{}\t{}\t{}\t{}\t{}\n", i.quand_s, i.duree_s, champ(&i.application), champ(&i.cause), champ(&i.trace))).collect()
    }

    /// Ajoute ce que le disque gardait, avant ce qui est arrive depuis.
    pub fn importe(&mut self, texte: &str) {
        let mut lus: Vec<Incident> = texte.lines().filter_map(|l| {
            let mut c = l.split('\t');
            Some(Incident {
                quand_s: c.next()?.parse().ok()?, duree_s: c.next()?.parse().ok()?,
                application: c.next().filter(|a| !a.is_empty())?.into(), cause: c.next()?.into(),
                trace: c.next()?.replace('\u{b}', "\n"),
            })
        }).collect();
        lus.append(&mut self.0);
        lus.drain(..lus.len().saturating_sub(MAX));
        self.0 = lus;
    }

    /// `diagnostic incidents`
    pub fn raconte(&self, maintenant_s: i64) -> String {
        if self.0.is_empty() { return "Rien ne s'est arrêté tout seul.".into(); }
        let mut t = String::from("Ce qui s'est arrêté tout seul, le plus récent d'abord :");
        for i in self.0.iter().rev() {
            t.push_str(&format!("\n\n  {}, {} : {}.", i.application, il_y_a(maintenant_s - i.quand_s), i.cause));
            if [DU_SYSTEME, DEMANDEE].contains(&i.cause.as_str()) { t.push_str("\n  Relancé aussitôt par le système."); }
            else { t.push_str(&format!("\n  Elle était ouverte depuis {}.", duree(i.duree_s))); }
            if !i.trace.is_empty() {
                t.push_str("\n  Ses dernières lignes :");
                for l in i.trace.lines() { t.push_str("\n    | "); t.push_str(l); }
            }
        }
        t.push_str("\n\nRien de tout cela n'a quitté cette machine.");
        t
    }
}

/// Sans tabulation ni saut de ligne : ceux de la trace deviennent `VT`.
fn champ(t: &str) -> String {
    t.chars().map(|c| match c { '\n' => '\u{b}', c if c.is_control() => ' ', c => c }).collect()
}

fn nombre(n: u64, unite: &str) -> String { format!("{n} {unite}{}", if n > 1 { "s" } else { "" }) }

pub fn duree(s: u64) -> String {
    match s {
        0..=59 => nombre(s, "seconde"),
        60..=3_599 => nombre(s / 60, "minute"),
        3_600..=86_399 => nombre(s / 3_600, "heure"),
        _ => nombre(s / 86_400, "jour"),
    }
}

pub fn il_y_a(s: i64) -> String {
    // Un reglage de l'horloge peut dater un incident du futur.
    if s < 60 { "à l'instant".into() } else { format!("il y a {}", duree(s as u64)) }
}

/// Les derniers mots de chaque programme : quand il s'arrete, c'est la que se lit
/// ce qu'il a rencontre.
pub struct Paroles(Vec<(u32, Vec<u8>)>);

const PROGRAMMES: usize = 24;
const MOTS_MAX: usize = 1_024;

impl Paroles {
    pub const fn neuves() -> Self { Self(Vec::new()) }

    pub fn ecoute(&mut self, pid: u32, octets: &[u8]) {
        let mut mots = match self.0.iter().position(|p| p.0 == pid) {
            Some(i) => self.0.remove(i).1,
            None => {
                if self.0.len() >= PROGRAMMES { self.0.remove(0); }
                Vec::new()
            }
        };
        let octets = &octets[octets.len().saturating_sub(MOTS_MAX)..];
        let trop = (mots.len() + octets.len()).saturating_sub(MOTS_MAX);
        mots.drain(..trop);
        mots.extend_from_slice(octets);
        self.0.push((pid, mots));
    }

    /// Ses lignes entieres, imprimables ; oubliees ensuite.
    pub fn prend(&mut self, pid: u32) -> String {
        let Some(i) = self.0.iter().position(|p| p.0 == pid) else { return String::new() };
        let mots = self.0.remove(i).1;
        // Coupee a gauche, la premiere ligne n'a plus de sens.
        let debut = if mots.len() < MOTS_MAX { 0 } else { mots.iter().position(|&o| o == b'\n').map_or(0, |i| i + 1) };
        let texte = String::from_utf8_lossy(&mots[debut..]);
        let lignes: Vec<String> = texte.lines().map(|l| l.chars().filter(|c| !c.is_control()).collect::<String>()).filter(|l| !l.trim().is_empty()).collect();
        lignes[lignes.len().saturating_sub(8)..].join("\n")
    }
}
