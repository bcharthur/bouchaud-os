//! Le decoupage d'une ligne, pur (`tools/shell/test_mots.rs`) : operateurs,
//! developpement des variables, mots.

use alloc::{string::String, vec::Vec};

fn blanc(b: u8) -> bool { matches!(b, b' ' | b'\t' | b'\r' | b'\n') }

/// Le mot qui commence en `i` (un octet non blanc) : son texte, et la suite.
///
/// Un mot entierement entre guillemets garde ses espaces et perd ses guillemets :
/// `cd '/media/CLE USB'`. Un guillemet ailleurs dans le mot, ou jamais ferme,
/// reste un caractere ordinaire.
fn mot(ligne: &str, i: usize) -> (&str, usize) {
    let o = ligne.as_bytes();
    if matches!(o[i], b'\'' | b'"') {
        if let Some(n) = o[i + 1..].iter().position(|&c| c == o[i]) {
            let fin = i + 1 + n;
            if o.get(fin + 1).map_or(true, |&c| blanc(c)) { return (&ligne[i + 1..fin], fin + 1); }
        }
    }
    let fin = o[i..].iter().position(|&c| blanc(c)).map_or(o.len(), |n| i + n);
    (&ligne[i..fin], fin)
}

fn passe_les_blancs(ligne: &str, mut i: usize) -> usize {
    while ligne.as_bytes().get(i).is_some_and(|&c| blanc(c)) { i += 1; }
    i
}

/// Decoupe une ligne en mots.
pub fn tokenize<'a>(line: &'a str, out: &mut [&'a str; 12]) -> usize {
    let (mut i, mut count) = (passe_les_blancs(line, 0), 0);
    while i < line.len() && count < out.len() {
        let (m, fin) = mot(line, i);
        out[count] = m;
        count += 1;
        i = passe_les_blancs(line, fin);
    }
    count
}

/// Tous les mots : les arguments d'un programme n'ont pas de limite de nombre.
pub fn mots(line: &str) -> Vec<&str> {
    let (mut i, mut v) = (passe_les_blancs(line, 0), Vec::new());
    while i < line.len() {
        let (m, fin) = mot(line, i);
        v.push(m);
        i = passe_les_blancs(line, fin);
    }
    v
}

/// Le texte de `echo` : le reste apres `n` mots, sans les guillemets qui entourent
/// un mot. Les espaces entre les mots restent tels quels.
pub fn texte(line: &str, n: usize) -> String {
    let reste = remainder_after_tokens(line, n);
    let (mut s, mut i) = (String::with_capacity(reste.len()), 0);
    while i < reste.len() {
        let debut = passe_les_blancs(reste, i);
        s.push_str(&reste[i..debut]);
        if debut >= reste.len() { break; }
        let (m, fin) = mot(reste, debut);
        s.push_str(m);
        i = fin;
    }
    s
}

/// Le reste de la ligne apres `n` mots (pour `echo`, `write`, ...).
pub fn remainder_after_tokens(line: &str, n: usize) -> &str {
    let mut i = passe_les_blancs(line, 0);
    for _ in 0..n {
        if i >= line.len() { return ""; }
        i = passe_les_blancs(line, mot(line, i).1);
    }
    line[i..].trim_end_matches(|c: char| c.is_ascii() && blanc(c as u8))
}

// BOUCHAUD_SHELL_GUILLEMETS_V1 -- `;`, `|`, `&&`, `>` et `$` etaient cherches
// octet par octet, guillemets compris : `echo "a; reboot"` redemarrait la
// machine, et `python3 -c "import os; print(1)"` etait coupe en deux.

/// Ce qui protege un octet de la ligne.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Protection { Aucune, Double, Simple }

fn operateur(b: u8) -> bool { matches!(b, b';' | b'|' | b'&' | b'>' | b'<') }

/// Chaque octet de la ligne avec sa position et sa protection. La meme regle que
/// `mot` : un guillemet n'en est un qu'en tete de mot (ou apres `=`), et si un
/// guillemet pareil termine un mot plus loin. `l'heure` et `c'est` n'en sont pas.
pub fn octets(ligne: &str) -> impl Iterator<Item = (usize, u8, Protection)> + '_ {
    let o = ligne.as_bytes();
    let (mut fin, mut etat) = (0usize, Protection::Aucune);
    o.iter().enumerate().map(move |(i, &b)| {
        if i >= fin { etat = Protection::Aucune; }
        if etat == Protection::Aucune && matches!(b, b'\'' | b'"')
            && (i == 0 || blanc(o[i - 1]) || operateur(o[i - 1]) || o[i - 1] == b'=') {
            let ferme = (i + 1..o.len())
                .find(|&j| o[j] == b && o.get(j + 1).map_or(true, |&c| blanc(c) || operateur(c)));
            if let Some(j) = ferme {
                fin = j + 1;
                etat = if b == b'"' { Protection::Double } else { Protection::Simple };
            }
        }
        (i, b, etat)
    })
}

/// La premiere position, a partir de `debut`, d'un octet voulu hors guillemets.
pub fn hors_guillemets(ligne: &str, debut: usize, voulu: impl Fn(u8) -> bool) -> Option<usize> {
    octets(ligne).find(|&(i, b, p)| i >= debut && p == Protection::Aucune && voulu(b)).map(|(i, _, _)| i)
}

/// Developpe `$?`, `$NOM` et `${NOM}`, sauf entre guillemets simples.
pub fn developpe(ligne: &str, statut: i32, valeur: impl Fn(&str) -> Option<String>) -> String {
    let o = ligne.as_bytes();
    let mut sortie = String::with_capacity(ligne.len());
    let (mut copie, mut saute) = (0usize, 0usize);
    for (i, b, protection) in octets(ligne) {
        if i < saute || b != b'$' || protection == Protection::Simple { continue; }
        let (texte, fin) = match o.get(i + 1) {
            Some(b'?') => (Some(alloc::format!("{}", statut)), i + 2),
            Some(b'{') => match o[i + 2..].iter().position(|&c| c == b'}') {
                Some(n) => (valeur(&ligne[i + 2..i + 2 + n]), i + 3 + n),
                None => continue,
            },
            _ => {
                let n = o[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
                if n == 0 { continue; }
                (valeur(&ligne[i + 1..i + 1 + n]), i + 1 + n)
            }
        };
        sortie.push_str(&ligne[copie..i]);
        sortie.push_str(texte.as_deref().unwrap_or(""));
        (copie, saute) = (fin, fin);
    }
    sortie.push_str(&ligne[copie..]);
    sortie
}

// BOUCHAUD_NOMS_EN_ETOILE_V1 -- `rm essai-*` cherchait un fichier nomme « essai-* ».

/// `nom` suit-il `modele` ? `*` : n'importe quelle suite ; `?` : un caractere.
pub fn suit(modele: &str, nom: &str) -> bool {
    let (m, n): (Vec<char>, Vec<char>) = (modele.chars().collect(), nom.chars().collect());
    let (mut i, mut j, mut etoile) = (0, 0, None);
    while j < n.len() {
        if m.get(i) == Some(&'*') { etoile = Some((i, j)); i += 1; }
        else if m.get(i).is_some_and(|&c| c == '?' || c == n[j]) { i += 1; j += 1; }
        else if let Some((e, depuis)) = etoile { etoile = Some((e, depuis + 1)); i = e + 1; j = depuis + 1; }
        else { return false; }
    }
    m[i..].iter().all(|&c| c == '*')
}

/// Remplace chaque mot hors guillemets qui porte `*` ou `?` dans son dernier
/// element par les fichiers qui le suivent, tries. `noms` : les entrees d'un dossier.
///
/// Un fichier cache n'est pris que si le modele commence par un point. Aucun
/// fichier : la raison. Un nom ne devient jamais une option (`./-r`).
pub fn deplie(ligne: &str, noms: impl Fn(&str) -> Vec<String>) -> Result<String, String> {
    let mut sortie = String::with_capacity(ligne.len());
    let mut i = 0;
    while i < ligne.len() {
        let debut = passe_les_blancs(ligne, i);
        sortie.push_str(&ligne[i..debut]);
        if debut >= ligne.len() { break; }
        let (m, fin) = mot(ligne, debut);
        let entre = matches!(ligne.as_bytes()[debut], b'\'' | b'"') && fin - debut == m.len() + 2;
        let (dossier, modele) = m.split_at(m.rfind('/').map_or(0, |p| p + 1));
        if entre || !modele.contains(['*', '?']) || dossier.contains(['*', '?']) {
            sortie.push_str(&ligne[debut..fin]);
        } else {
            let mut pris: Vec<String> = noms(dossier).into_iter()
                .filter(|n| suit(modele, n) && (!n.starts_with('.') || modele.starts_with('.'))).collect();
            if pris.is_empty() { return Err(alloc::format!("aucun fichier ne correspond à {m}")); }
            pris.sort();
            for (k, n) in pris.iter().enumerate() {
                if k > 0 { sortie.push(' '); }
                let protege = if dossier.is_empty() && n.starts_with('-') { "./" } else { dossier };
                let entier = alloc::format!("{protege}{n}");
                // Avec les deux guillemets, le nom se recouperait en d'autres noms.
                let Some(q) = ['\'', '"'].into_iter().find(|&q| !entier.contains(q)) else {
                    return Err(alloc::format!("{entier} : renommez ce fichier, ses guillemets ne se transmettent pas"));
                };
                sortie.push(q); sortie.push_str(&entier); sortie.push(q);
            }
        }
        i = fin;
    }
    Ok(sortie)
}

// BOUCHAUD_SORTIES_SEPAREES_V1 -- `2>` donnait « 2 » en argument, et les erreurs
// d'un programme entraient dans le fichier qui attendait sa sortie.

/// Ou va une sortie. Un chemin garde ses guillemets et ses variables.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vers<'a> {
    /// La suite de la ligne : l'etage d'apres, ou la personne.
    Suite,
    /// La personne, meme au milieu d'un tube.
    Personne,
    /// Un fichier ; `true` : a la suite.
    Fichier(&'a str, bool),
    /// Avec la sortie ordinaire (erreurs seulement).
    Sortie,
}

#[derive(PartialEq, Eq, Debug)]
pub struct Etage<'a> {
    pub commande: String,
    pub entree: Option<&'a str>,
    pub sortie: Vers<'a>,
    pub erreurs: Vers<'a>,
}

/// `< f`, `> f`, `>> f`, `2> f`, `2>> f`, `&> f`, `2>&1`, `>&2`, ou qu'ils
/// soient dans la commande. Le fichier est UN mot ; la suite reste a la commande.
pub fn etage(s: &str) -> Result<Etage<'_>, &'static str> {
    let o = s.as_bytes();
    let mut e = Etage { commande: String::with_capacity(s.len()), entree: None, sortie: Vers::Suite, erreurs: Vers::Personne };
    let (mut copie, mut i) = (0, 0);
    while let Some(w) = hors_guillemets(s, i, |b| matches!(b, b'<' | b'>')) {
        // Le chiffre (ou `&`) colle devant, s'il est seul dans son mot.
        let devant = w.checked_sub(1).filter(|&d| o[w] == b'>' && matches!(o[d], b'1' | b'2' | b'&') && (d == 0 || blanc(o[d - 1])));
        let (debut, qui) = devant.map_or((w, b'1'), |d| (d, o[d]));
        let ajoute = o[w] == b'>' && o.get(w + 1) == Some(&b'>');
        let apres = w + 1 + ajoute as usize;
        e.commande.push_str(&s[copie..debut]);
        e.commande.push(' ');
        if o[w] == b'>' && o.get(apres) == Some(&b'&') {
            match (qui, o.get(apres + 1)) {
                (b'2', Some(b'1')) => e.erreurs = Vers::Sortie,
                (b'1', Some(b'2')) => {
                    e.sortie = e.erreurs;
                    if e.sortie != Vers::Personne { e.erreurs = Vers::Sortie; }
                }
                _ => return Err("cette redirection n'existe pas ici"),
            }
            i = apres + 2;
        } else {
            let d = passe_les_blancs(s, apres);
            if d >= s.len() || operateur(o[d]) { return Err("il manque le nom du fichier"); }
            let fin = hors_guillemets(s, d, operateur).unwrap_or(s.len()).min(mot(s, d).1);
            let f = &s[d..fin];
            match (o[w], qui) {
                (b'<', _) => e.entree = Some(f),
                (_, b'2') => e.erreurs = Vers::Fichier(f, ajoute),
                (_, b'&') => (e.sortie, e.erreurs) = (Vers::Fichier(f, ajoute), Vers::Sortie),
                _ => {
                    // `2>&1 > f` : les erreurs restent ou allait la sortie d'avant.
                    if e.erreurs == Vers::Sortie { e.erreurs = Vers::Personne; }
                    e.sortie = Vers::Fichier(f, ajoute);
                }
            }
            i = fin;
        }
        copie = i;
    }
    e.commande.push_str(&s[copie..]);
    Ok(e)
}
