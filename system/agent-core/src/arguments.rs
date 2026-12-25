//! Les valeurs dites dans la phrase : adresse, fichier, nom, nombre, texte.
//!
//! Regles fixes, pas de devinette sur ce qui modifie la machine : une valeur
//! absente d'une action est DEMANDEE, jamais supposee.
use crate::{Intention, Risque};
use alloc::{string::String, vec::Vec};

/// Un morceau de la phrase d'origine, casse et accents compris.
#[derive(Clone, Copy, Debug)]
pub struct Jeton<'a> { pub texte: &'a str, pub cite: bool }

pub fn sans_accent(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).map(|c| match c {
        'à' | 'â' | 'ä' | 'á' => 'a', 'é' | 'è' | 'ê' | 'ë' => 'e', 'î' | 'ï' | 'í' => 'i',
        'ô' | 'ö' | 'ó' => 'o', 'ù' | 'û' | 'ü' | 'ú' => 'u', 'ç' => 'c', 'œ' => 'e', '’' => '\'', c => c,
    }).collect()
}

fn est_ip(s: &str) -> bool {
    s.split('.').count() == 4 && s.split('.').all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u8>().is_ok())
}

/// `nom.ext`, `/etc/x`, `dossier/`, `.profil`
fn est_chemin(s: &str) -> bool {
    if s.contains('/') || s == ".." || s == "." { return true }
    match s.rfind('.') {
        Some(i) => { let ext = &s[i + 1..]; !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) }
        None => false,
    }
}

impl Jeton<'_> {
    /// Le mot unique qui remplace une valeur aux yeux du modele.
    pub fn genre(&self) -> Option<&'static str> {
        if self.cite { Some("xtexte") }
        else if est_ip(self.texte) { Some("xip") }
        else if self.texte.bytes().all(|b| b.is_ascii_digit()) { Some("xnombre") }
        else if est_chemin(self.texte) { Some("xfichier") }
        else { None }
    }
}

/// Decoupe aux espaces, garde les citations entieres, retire la ponctuation
/// finale (« 10.0.0.1 ? », « notes.txt. ») et l'apostrophe d'elision.
pub fn jetons(phrase: &str) -> Vec<Jeton<'_>> {
    let mut sortie = Vec::new();
    let mut reste = phrase;
    loop {
        reste = reste.trim_start();
        let Some(c) = reste.chars().next() else { return sortie };
        let fermant = match c { '"' => '"', '«' => '»', '“' => '”', '\'' => '\'', _ => '\0' };
        if fermant != '\0' {
            let dedans = &reste[c.len_utf8()..];
            if let Some(f) = dedans.find(fermant) {
                sortie.push(Jeton { texte: dedans[..f].trim(), cite: true });
                reste = &dedans[f + fermant.len_utf8()..];
                continue;
            }
        }
        let fin = reste.find(char::is_whitespace).unwrap_or(reste.len());
        let (mot, suite) = reste.split_at(fin);
        reste = suite;
        let mut mot = mot.trim_matches(|c| matches!(c, '"' | '\'' | '«' | '»' | '(' | ')'));
        if mot != ".." && mot != "." { mot = mot.trim_end_matches(['?', '!', ',', ';', ':', '.']) }
        else { sortie.push(Jeton { texte: mot, cite: false }); continue }
        // « l'adresse », « d'hier », « qu'est » : deux mots.
        if let Some(i) = mot.find(['\'', '’']) {
            if i <= 2 {
                let apres = &mot[i + mot[i..].chars().next().map_or(1, char::len_utf8)..];
                sortie.push(Jeton { texte: &mot[..i], cite: false });
                mot = apres;
            }
        }
        if !mot.is_empty() { sortie.push(Jeton { texte: mot, cite: false }) }
    }
}

/// Une valeur entre telle quelle dans une ligne du shell : aucun caractere que
/// le shell interprete, pas d'option deguisee, pas d'espace.
fn saine(v: &str, espaces: bool) -> bool {
    !v.is_empty() && !v.starts_with('-') && v.len() <= 200
        && !v.chars().any(|c| c.is_control() || (c.is_whitespace() && !(espaces && c == ' '))
            || matches!(c, ';' | '&' | '|' | '<' | '>' | '$' | '`' | '\\' | '"' | '\'' | '*' | '?'))
}

const VIDES: &[&str] = &["le", "la", "les", "l", "un", "une", "des", "du", "de", "d", "mon", "ma", "mes", "ce", "cet",
    "cette", "ces", "dans", "sur", "a", "au", "aux", "en", "et", "ou", "est", "que", "qui", "quoi", "il", "elle", "moi",
    "s", "c", "y", "t", "j", "me", "pour", "vers", "avec", "nomme", "nommee", "appele", "appelee", "fichier", "fichiers",
    "dossier", "repertoire", "utilisateur", "compte", "the", "of", "to", "my", "in", "file", "folder", "directory", "user",
    "named", "called", "stp", "svp", "plait", "te", "vous", "nouveau", "nouvelle", "nouvel", "vide", "bien", "tout", "please",
    "contient", "contenu", "nom", "serveur", "site", "machine", "adresse", "ip", "domaine", "configuration", "config", "texte", "mot", "ligne", "ici"];
const SEPARE: &[&str] = &["vers", "dans", "en", "to", "into", "as", "sous"];

fn vide(j: &Jeton) -> bool { !j.cite && VIDES.contains(&sans_accent(j.texte).as_str()) }

/// Le mot qui suit l'un de ces mots-cles, articles sautes.
fn apres<'a>(j: &[Jeton<'a>], cles: &[&str]) -> Option<&'a str> {
    let i = j.iter().rposition(|x| !x.cite && cles.contains(&sans_accent(x.texte).as_str()))?;
    j[i + 1..].iter().find(|x| !vide(x)).map(|x| x.texte)
}

fn chemin<'a>(j: &[Jeton<'a>]) -> Option<&'a str> {
    j.iter().find(|x| !x.cite && est_chemin(x.texte) && !est_ip(x.texte)).map(|x| x.texte)
        .or_else(|| j.iter().find(|x| x.cite).map(|x| x.texte))
        .or_else(|| apres(j, &["fichier", "dossier", "repertoire", "file", "folder", "directory", "nomme", "appele"]))
}

fn dernier<'a>(j: &[Jeton<'a>]) -> Option<&'a str> {
    j.iter().skip(1).rev().find(|x| !vide(x)).map(|x| x.texte)
}

fn valeur(quoi: &str, i: &Intention, j: &[Jeton]) -> Option<String> {
    let modifie = matches!(i.risque, Risque::Action | Risque::Danger);
    let coupe = j.iter().rposition(|x| !x.cite && SEPARE.contains(&sans_accent(x.texte).as_str()));
    let deux = i.commande.contains("{vers}");
    let v = match quoi {
        "ip" => j.iter().find(|x| est_ip(x.texte)).map(|x| x.texte),
        "hote" => j.iter().find(|x| est_ip(x.texte) || (est_chemin(x.texte) && !x.texte.contains('/') && x.texte.len() > 3))
            .map(|x| x.texte),
        "n" => j.iter().find(|x| x.genre() == Some("xnombre")).map(|x| x.texte),
        "chemin" if deux => chemin(&j[..coupe?]).or_else(|| dernier(&j[..coupe?])),
        "vers" => { let suite = &j[coupe? + 1..]; chemin(suite).or_else(|| suite.iter().find(|x| !vide(x)).map(|x| x.texte)) }
        "chemin" => chemin(j).or_else(|| if modifie { None } else { dernier(j) }),
        "nom" => j.iter().find(|x| x.cite).map(|x| x.texte)
            .or_else(|| apres(j, &["utilisateur", "compte", "user", "account", "nomme", "appele", "appelle", "named", "called", "a"]))
            .or_else(|| if modifie { None } else { chemin(j).or_else(|| dernier(j)) }),
        "texte" => j.iter().find(|x| x.cite).map(|x| x.texte)
            .or_else(|| apres(j, &["texte", "mot", "ligne", "chaine", "word", "text", "contient", "cherche", "ajoute", "grep"])
                .filter(|v| !est_chemin(v))),
        "appli" => j.iter().find_map(|x| crate::applications::application(x.texte)).map(|(mot, _)| mot),
        // La derniere : « comment marche la commande ls » nomme `ls`, pas un mot courant.
        "cmd" => j.iter().rev().find(|x| crate::commandes::fiche(&sans_accent(x.texte)).is_some()).map(|x| x.texte),
        "url" => j.iter().find(|x| x.texte.starts_with("http://") || x.texte.starts_with("https://"))
            .or_else(|| j.iter().find(|x| est_chemin(x.texte) && !x.texte.starts_with(['/', '.']))).map(|x| x.texte),
        _ => None,
    }?;
    let espaces = quoi == "texte" && i.commande.ends_with("{texte}");
    saine(v, espaces).then(|| String::from(v))
}

fn question(quoi: &str) -> &'static str {
    match quoi {
        "ip" => "Quelle adresse IP ? Par exemple 192.168.1.20",
        "hote" => "Quelle machine ? Par exemple 192.168.1.1 ou example.com",
        "n" => "Quel numéro ? Par exemple 42",
        "chemin" => "Quel fichier ou dossier ? Par exemple notes.txt",
        "vers" => "Vers où ? Par exemple « copie a.txt vers b.txt »",
        "nom" => "Quel nom ?",
        "appli" => "Quelle application ? Par exemple « ouvre les réglages »",
        "cmd" => "Quelle commande ? La liste : help",
        "url" => "Quelle adresse ? Par exemple https://example.com/fichier.txt",
        _ => "Quel texte ? Mettez-le entre guillemets.",
    }
}

/// La commande du catalogue, valeurs mises en place ; sinon, ce qu'il manque.
pub fn remplit(i: &Intention, phrase: &str) -> Result<String, &'static str> {
    let j = jetons(phrase);
    let mut ligne = String::new();
    let mut reste = i.commande;
    while let Some(a) = reste.find('{') {
        let f = reste[a..].find('}').map_or(reste.len(), |f| a + f);
        ligne.push_str(&reste[..a]);
        let (quoi, defaut) = match reste[a + 1..f].split_once('=') { Some((q, d)) => (q, Some(d)), None => (&reste[a + 1..f], None) };
        let trouve = if defaut.is_some() && quoi == "chemin" { chemin(&j).filter(|v| saine(v, false)).map(String::from) } else { valeur(quoi, i, &j) };
        match trouve.or_else(|| defaut.map(String::from)) {
            Some(v) => ligne.push_str(&v),
            None => return Err(question(quoi)),
        }
        reste = reste.get(f + 1..).unwrap_or("");
    }
    ligne.push_str(reste);
    Ok(ligne)
}
