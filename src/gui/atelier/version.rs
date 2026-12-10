//! BOUCHAUD_ATELIER_VERSION_V1 -- quelle version tourne, et faut-il la mettre a jour ?
//!
//! Contrat PUR (teste par `tools/gui/test_atelier.rs`) : il interprete des
//! textes deja produits par les mecanismes existants, sans rien lire ni
//! ecrire lui-meme, et sans reseau.
//!
//!   * `/etc/bouchaud/version` du slot DEMARRE (assemble_systeme.sh) :
//!     `version=`, `commit=`, `sequence=`, `canal=` -- la verite du systeme qui
//!     tourne, meme apres un rollback ;
//!   * le passage A/B du chargeur (slot, raison du demarrage) et la sante
//!     confirmee (`kernel::update`) ;
//!   * `/persist/.bouchaud/ota-etat` et `ota-historique`, ecrits par l'agent
//!     `bo-ota` (anneau 3) : derniere verification et son resultat,
//!     telechargement en cours, installation prete, release en echec.
//!
//! Regles qui ne se discutent pas :
//!   * JAMAIS de coche verte par defaut : `AJour` exige une verification
//!     reussie (`a_jour`) de la sequence demarree, recente, et la sante
//!     confirmee. Serveur injoignable, agent muet, verification ancienne :
//!     `Inconnu` ;
//!   * « disponible » vient de la decision SIGNEE de l'agent
//!     (`bouchaud_update_core::ota::decide` : canal, signature, materiel,
//!     anti-retour) -- jamais du dernier commit GitHub ;
//!   * la date de COMPILATION (sequence de la release) n'est pas la date
//!     d'INSTALLATION (ligne `candidat_pret sequence=N` de l'historique) ; une
//!     image flashee n'a pas de date d'installation : `None`, jamais inventee.

use alloc::format;
use alloc::string::{String, ToString};

/// Ce que l'indicateur montre. Chaque etat a un glyphe ET un mot : la couleur
/// n'est jamais seule porteuse du sens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Etat {
    /// Derniere version autorisee installee, verifiee recemment, sante confirmee.
    AJour,
    /// Une release compatible et signee est disponible.
    Disponible,
    /// Telechargement, installation ou redemarrage en attente.
    EnCours,
    /// Sante non confirmee, rollback, echec recent.
    Degrade,
    /// Pas de verification exploitable (agent absent, serveur injoignable...).
    Inconnu,
}

impl Etat {
    /// Glyphe de l'etat (forme distincte pour chacun).
    pub const fn glyphe(self) -> &'static str {
        match self {
            Etat::AJour => "\u{2713}",      // coche
            Etat::Disponible => "\u{2715}", // croix
            Etat::EnCours => "\u{21bb}",    // fleche circulaire
            Etat::Degrade => "!",
            Etat::Inconnu => "?",
        }
    }
    /// Le mot, pour le panneau et la lecture sans couleur.
    pub const fn libelle(self) -> &'static str {
        match self {
            Etat::AJour => "\u{e0} jour",
            Etat::Disponible => "mise \u{e0} jour disponible",
            Etat::EnCours => "mise \u{e0} jour en cours",
            Etat::Degrade => "\u{e0} surveiller",
            Etat::Inconnu => "\u{e9}tat inconnu",
        }
    }
    /// Couleur 0xRRGGBB de la pastille.
    pub const fn couleur(self) -> u32 {
        match self {
            Etat::AJour => 0x2fb35a,
            Etat::Disponible => 0xd9403a,
            Etat::EnCours => 0x3a7bd5,
            Etat::Degrade => 0xe08a1e,
            Etat::Inconnu => 0x8a8f98,
        }
    }
}

/// Les faits bruts, tels que le noyau les lit.
#[derive(Clone, Default)]
pub struct Sources<'a> {
    /// Contenu de `/etc/bouchaud/version` (vide si absent).
    pub version: &'a str,
    /// Contenu de `/persist/.bouchaud/ota-etat` (vide si absent).
    pub ota_etat: &'a str,
    /// Contenu de `/persist/.bouchaud/ota-historique` (vide si absent).
    pub ota_historique: &'a str,
    /// Slot demarre selon le chargeur (`'A'`, `'B'`, `'R'` recovery).
    pub slot: Option<char>,
    /// Raison du demarrage selon le chargeur (`actif`, `rollback_...`).
    pub raison: &'a str,
    /// Sante du systeme demarre confirmee (META).
    pub sante: bool,
    /// Heure courante (UTC), secondes depuis 1970 ; 0 si inconnue.
    pub maintenant_s: u64,
    /// Commit de compilation du noyau demarre (repli si l'image ne porte pas
    /// `/etc/bouchaud/version`) ; vide si inconnu.
    pub commit_noyau: &'a str,
}

/// Ce que l'Atelier affiche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Releve {
    pub version: String,
    pub commit: String,
    pub sequence: u64,
    pub canal: String,
    pub slot: Option<char>,
    pub raison: String,
    pub sante: bool,
    /// Date de compilation/publication (sequence de la release), « AAAA-MM-JJ HH:MM ».
    pub compilee: Option<String>,
    /// Date d'installation reelle de la version demarree, si connue.
    pub installee: Option<String>,
    pub derniere_verification: Option<String>,
    pub resultat_verification: Option<String>,
    pub sequence_disponible: Option<u64>,
    pub telechargement: Option<String>,
    pub installation_prete: Option<String>,
    pub release_en_echec: Option<String>,
    pub etat: Etat,
    /// Pourquoi cet etat (une phrase courte).
    pub motif: String,
}

/// Periode de verification de l'agent ; au-dela de deux periodes sans
/// verification, « a jour » n'est plus une information.
pub const VERIFICATION_PERIMEE_S: u64 = 2 * 6 * 3600;

fn champ<'a>(texte: &'a str, cle: &str) -> Option<&'a str> {
    texte.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == cle).then(|| v.trim())
    })
}

/// `cle=valeur` dans une valeur composee (`... sequence=12 ...`).
fn sous_champ<'a>(valeur: &'a str, cle: &str) -> Option<&'a str> {
    valeur.split_whitespace().find_map(|m| m.strip_prefix(cle)?.strip_prefix('='))
}

/// Secondes depuis 1970 d'un horodatage `AAAA-MM-JJTHH:MM:SSZ`.
pub fn secondes_iso(h: &str) -> Option<u64> {
    let b = h.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        return None;
    }
    let n = |a: usize, z: usize| -> Option<u64> { h.get(a..z)?.parse().ok() };
    let (an, mo, j, hh, mi, se) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&j) || hh > 23 || mi > 59 || se > 60 {
        return None;
    }
    // Jours depuis 1970 (H. Hinnant, « days from civil »).
    let (y, m) = if mo <= 2 { (an as i64 - 1, mo + 9) } else { (an as i64, mo - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m as i64 + 2) / 5 + j as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let jours = era * 146_097 + doe - 719_468;
    if jours < 0 { return None; }
    Some(jours as u64 * 86_400 + hh * 3600 + mi * 60 + se)
}

/// `AAAA-MM-JJ HH:MM` (UTC) d'un nombre de secondes depuis 1970.
pub fn date_courte(s: u64) -> String {
    let jours = (s / 86_400) as i64;
    let r = s % 86_400;
    let z = jours + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let j = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let a = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", a, m, j, r / 3600, (r % 3600) / 60)
}

/// Une sequence de release est un horodatage (secondes) quand elle est
/// plausible (2020 .. 2100) ; sinon (bancs, sequences courtes) : pas de date.
fn date_de_sequence(sequence: u64) -> Option<String> {
    (1_577_836_800..4_102_444_800).contains(&sequence).then(|| date_courte(sequence))
}

/// Interprete les sources. Pur et total : toute donnee absente ou mal formee
/// donne `None` / `Inconnu`, jamais une valeur inventee.
pub fn interprete(s: &Sources<'_>) -> Releve {
    let version = champ(s.version, "version").unwrap_or("inconnue").to_string();
    let commit = champ(s.version, "commit").filter(|c| !c.is_empty())
        .unwrap_or(s.commit_noyau).to_string();
    let sequence = champ(s.version, "sequence").and_then(|v| v.parse().ok()).unwrap_or(0);
    let canal = champ(s.version, "canal").unwrap_or("inconnu").to_string();

    // Installation : la mise en service de la version qui tourne
    // (`mise_en_service`, ecrite par elle-meme une fois /persist monte), sinon
    // la preparation par le systeme precedent (`candidat_pret`).
    let date_de = |evenement: &str| -> Option<String> {
        s.ota_historique.lines().rev().find_map(|l| {
            let (h, reste) = l.split_once(' ')?;
            let r = reste.trim();
            (r.starts_with(evenement)
                && sous_champ(r, "sequence").and_then(|v| v.parse::<u64>().ok()) == Some(sequence))
                .then(|| secondes_iso(h).map(date_courte))
                .flatten()
        })
    };
    let installee = (sequence != 0).then(|| date_de("mise_en_service").or_else(|| date_de("candidat_pret"))).flatten();

    let verif = champ(s.ota_etat, "derniere_verification");
    let (derniere_verification, resultat, horodatage_verif) = match verif {
        Some(v) => {
            let mut mots = v.splitn(2, ' ');
            let h = mots.next().unwrap_or("");
            let reste = mots.next().unwrap_or("");
            let resultat = reste.split_once("resultat=").map(|(_, r)| r.trim().to_string());
            (secondes_iso(h).map(date_courte), resultat, secondes_iso(h))
        }
        None => (None, None, None),
    };
    let sequence_disponible = resultat.as_deref()
        .filter(|r| r.starts_with("disponible"))
        .and_then(|r| sous_champ(r, "sequence")?.parse().ok());
    let a_jour_verifie = resultat.as_deref()
        .filter(|r| r.starts_with("a_jour"))
        .and_then(|r| sous_champ(r, "sequence")?.parse::<u64>().ok());
    let telechargement = champ(s.ota_etat, "telechargement_en_cours").map(String::from);
    let installation_prete = champ(s.ota_etat, "prochaine_installation")
        .filter(|v| v.starts_with("prete")).map(String::from);
    let release_en_echec = champ(s.ota_etat, "release_en_echec")
        .filter(|v| !v.is_empty() && *v != "0").map(String::from);
    let echec_telechargement = champ(s.ota_etat, "dernier_telechargement")
        .is_some_and(|v| v.contains(" echec") || v.contains(" interrompu"));
    let rollback = s.raison.contains("rollback") || s.slot == Some('R');
    let recente = match (horodatage_verif, s.maintenant_s) {
        (Some(h), m) if m != 0 => m.saturating_sub(h) <= VERIFICATION_PERIMEE_S,
        _ => false,
    };

    let (etat, motif) = if telechargement.is_some() {
        (Etat::EnCours, "t\u{e9}l\u{e9}chargement en cours".into())
    } else if installation_prete.is_some() {
        (Etat::EnCours, "install\u{e9}e, red\u{e9}marrage en attente".into())
    } else if s.slot.is_none() {
        // Ni passage A/B ni META (image de banc, demarrage BIOS) : il n'y a
        // pas de sante a confirmer ni de mise a jour possible.
        (Etat::Inconnu, "syst\u{e8}me sans mise \u{e0} jour A/B".into())
    } else if rollback {
        (Etat::Degrade, "retour sur la version saine (rollback)".into())
    } else if !s.sante {
        (Etat::Degrade, "sant\u{e9} non confirm\u{e9}e".into())
    } else if release_en_echec.is_some() || echec_telechargement {
        (Etat::Degrade, "\u{e9}chec r\u{e9}cent d'une mise \u{e0} jour".into())
    } else if let Some(dispo) = sequence_disponible.filter(|d| *d > sequence) {
        (Etat::Disponible, format!("release {} disponible", dispo))
    } else if a_jour_verifie == Some(sequence) && sequence != 0 && recente {
        (Etat::AJour, "derni\u{e8}re version autoris\u{e9}e".into())
    } else if verif.is_none() {
        (Etat::Inconnu, "aucune v\u{e9}rification".into())
    } else if !recente {
        (Etat::Inconnu, "v\u{e9}rification trop ancienne".into())
    } else {
        (Etat::Inconnu, "serveur injoignable ou r\u{e9}ponse refus\u{e9}e".into())
    };

    Releve {
        version, commit, sequence, canal,
        slot: s.slot,
        raison: s.raison.to_string(),
        sante: s.sante,
        compilee: date_de_sequence(sequence),
        installee,
        derniere_verification,
        resultat_verification: resultat,
        sequence_disponible,
        telechargement,
        installation_prete,
        release_en_echec,
        etat,
        motif,
    }
}

impl Releve {
    /// Les deux lignes du badge permanent, et d'`uname` : version et SHA court ;
    /// profil, slot demarre, canal de mise a jour. Rien d'invente.
    pub fn lignes_badge(&self, version_os: &str, profil: &str) -> (String, String) {
        let court: String = self.commit.chars().take(8).collect();
        let court = if court.is_empty() { String::from("?") } else { court };
        let slot = match self.slot {
            Some('R') => String::from("recovery"),
            Some(c) => format!("slot {}", c),
            None => String::from("sans A/B"),
        };
        (format!("Bouchaud OS {} \u{b7} {}", version_os, court),
         format!("{} \u{b7} {} \u{b7} canal {}", profil, slot, self.canal))
    }

    /// Premiere ligne compacte : « ✓ BO · 7d75c210 ».
    pub fn ligne_courte(&self) -> String {
        let court: String = self.commit.chars().take(8).collect();
        let court = if court.is_empty() { String::from("?") } else { court };
        format!("{} BO \u{b7} {}", self.etat.glyphe(), court)
    }
    /// Seconde ligne : la date d'installation si connue, sinon de compilation.
    pub fn ligne_date(&self) -> String {
        match (&self.installee, &self.compilee) {
            (Some(i), _) => format!("install\u{e9}e {}", i),
            (None, Some(c)) => format!("compil\u{e9}e {}", c),
            (None, None) => String::from("date inconnue"),
        }
    }
}

/// Raison de demarrage du chargeur, en francais courant.
pub fn raison_humaine(raison: &str) -> String {
    let r = raison.trim();
    String::from(match r {
        "" => "inconnue",
        "actif" => "d\u{e9}marrage normal",
        "candidat_essai_consomme" => "premier d\u{e9}marrage de la nouvelle version",
        "rollback_candidat_epuise" => "retour automatique sur la version saine",
        _ if r.contains("rollback") => "retour sur la version pr\u{e9}c\u{e9}dente",
        _ if r.contains("recovery") => "mode de secours",
        _ => return String::from(r).replace('_', " "),
    })
}

/// Resultat de la derniere verification, en francais courant.
pub fn resultat_humain(resultat: &str) -> String {
    let r = resultat.trim();
    if r.starts_with("a_jour") {
        String::from("aucune version plus r\u{e9}cente")
    } else if r.starts_with("disponible") {
        String::from("nouvelle version disponible")
    } else if let Some(raison) = r.strip_prefix("refuse raison=") {
        format!("v\u{e9}rification impossible ({})", raison.replace('_', " "))
    } else {
        r.replace('_', " ")
    }
}

/// Canal en clair.
pub fn canal_humain(canal: &str) -> &str {
    match canal {
        "lab" => "laboratoire",
        "stable" => "stable",
        "testing" => "test",
        autre => autre,
    }
}
