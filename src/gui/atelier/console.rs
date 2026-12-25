//! La mise en page de Bouchaud Commande, en cases : banniere, blocs, cadre de
//! saisie, palette « / », choix, ligne d'etat.
//!
//! Pur : rend des morceaux de texte places, sans rien dessiner ni lire.
//! `tools/gui/test_atelier.rs` l'exerce sur l'hote ; `gui::apps::terminal` les
//! peint.

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ton { Texte, Discret, Fort, Accent, Vert, Rouge, Ambre, Banniere, Cadre }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Etat { EnCours, Reussi, Rate }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre {
    /// Un rang du nom en grandes lettres.
    Banniere(u8),
    /// Ce que la personne a tape.
    Moi,
    /// Une commande lancee ; sa puce dit ou elle en est.
    Action(Etat),
    /// La sortie d'une commande, telle quelle.
    Sortie,
    Erreur,
    /// La reponse redigee : coupee entre les mots.
    Reponse,
    Note,
}

#[derive(Clone, Debug)]
pub struct Ligne {
    pub genre: Genre,
    pub texte: String,
    /// Apres une commande : ce qu'elle fait.
    pub detail: String,
}

impl Ligne {
    pub fn neuve(genre: Genre, texte: impl Into<String>) -> Self {
        Ligne { genre, texte: texte.into(), detail: String::new() }
    }
}

/// Un morceau d'un rang, a partir de la case `col`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Bout { pub col: usize, pub texte: String, pub ton: Ton }

pub type Rang = Vec<Bout>;

fn bout(col: usize, texte: impl Into<String>, ton: Ton) -> Bout { Bout { col, texte: texte.into(), ton } }

fn cases(s: &str) -> usize { s.chars().count() }

/// Les `n` premieres cases, avec des points de suite si ca deborde.
fn borne(s: &str, n: usize) -> String {
    if cases(s) <= n { return String::from(s) }
    let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
    if n > 0 { t.push('…') }
    t
}

/// Coupe en rangs de `n` cases ; `mots` : de preference sur une espace.
pub fn coupe(s: &str, n: usize, mots: bool) -> Vec<&str> {
    let n = n.max(1);
    let mut sortie = Vec::new();
    let mut debut = 0;
    let (mut nombre, mut espace) = (0, None);
    for (i, c) in s.char_indices() {
        if nombre == n {
            let ici = if c == ' ' { Some(i) } else { espace };
            match ici.filter(|&e| mots && e > debut) {
                Some(e) => { sortie.push(&s[debut..e]); debut = e + 1; }
                None => { sortie.push(&s[debut..i]); debut = i; }
            }
            nombre = if debut > i { 0 } else { cases(&s[debut..i]) };
            espace = None;
            if debut > i { continue }
        }
        if c == ' ' { espace = Some(i) }
        nombre += 1;
    }
    sortie.push(&s[debut.min(s.len())..]);
    sortie
}

// --- Le nom ---------------------------------------------------------------------

const HAUTEUR_NOM: usize = 6;
const NOM: [&str; 2] = ["BOUCHAUD", "COMMANDE"];
/// Les rangs que prend la banniere.
pub const BANNIERE: u8 = (NOM.len() * HAUTEUR_NOM) as u8;

fn lettre(c: char) -> [&'static str; HAUTEUR_NOM] {
    match c {
        'A' => [" █████╗ ", "██╔══██╗", "███████║", "██╔══██║", "██║  ██║", "╚═╝  ╚═╝"],
        'B' => ["██████╗ ", "██╔══██╗", "██████╔╝", "██╔══██╗", "██████╔╝", "╚═════╝ "],
        'C' => [" ██████╗", "██╔════╝", "██║     ", "██║     ", "╚██████╗", " ╚═════╝"],
        'D' => ["██████╗ ", "██╔══██╗", "██║  ██║", "██║  ██║", "██████╔╝", "╚═════╝ "],
        'E' => ["███████╗", "██╔════╝", "█████╗  ", "██╔══╝  ", "███████╗", "╚══════╝"],
        'H' => ["██╗  ██╗", "██║  ██║", "███████║", "██╔══██║", "██║  ██║", "╚═╝  ╚═╝"],
        'M' => ["███╗   ███╗", "████╗ ████║", "██╔████╔██║", "██║╚██╔╝██║", "██║ ╚═╝ ██║", "╚═╝     ╚═╝"],
        'N' => ["███╗   ██╗", "████╗  ██║", "██╔██╗ ██║", "██║╚██╗██║", "██║ ╚████║", "╚═╝  ╚═══╝"],
        'O' => [" ██████╗ ", "██╔═══██╗", "██║   ██║", "██║   ██║", "╚██████╔╝", " ╚═════╝ "],
        _ => ["██╗   ██╗", "██║   ██║", "██║   ██║", "██║   ██║", "╚██████╔╝", " ╚═════╝ "], // U
    }
}

/// Un rang de la banniere. Trop etroit pour les grandes lettres : le nom en
/// clair, une seule fois.
pub fn banniere(rang: u8, cols: usize) -> Option<String> {
    let (mot, h) = (rang as usize / HAUTEUR_NOM, rang as usize % HAUTEUR_NOM);
    let large = |m: &str| m.chars().map(|c| cases(lettre(c)[0])).sum::<usize>();
    if NOM.iter().any(|m| large(m) + 2 > cols) {
        return (rang == 0).then(|| format!("{} {}", NOM[0], NOM[1]));
    }
    Some(NOM.get(mot)?.chars().map(|c| lettre(c)[h]).collect())
}

// --- Les blocs ------------------------------------------------------------------

/// Les rangs d'une ligne. `suite` : la ligne d'avant etait deja de la sortie.
pub fn rangs(l: &Ligne, suite: bool, cols: usize) -> Vec<Rang> {
    let retrait = |marque: &str, large: usize, ton: Ton, tm: Ton, mots: bool| -> Vec<Rang> {
        coupe(&l.texte, cols.saturating_sub(large + 1), mots).into_iter().enumerate().map(|(i, m)| {
            let mut r = Vec::new();
            if i == 0 && !marque.is_empty() { r.push(bout(0, marque, tm)) }
            r.push(bout(large, m, ton));
            r
        }).collect()
    };
    match l.genre {
        Genre::Banniere(n) => banniere(n, cols).map(|t| vec![vec![bout(1, t, Ton::Banniere)]]).unwrap_or_default(),
        Genre::Moi => {
            let mut v = vec![Vec::new()];
            v.extend(retrait("❯", 2, Ton::Fort, Ton::Discret, false));
            v
        }
        Genre::Action(e) => {
            let puce = match e { Etat::EnCours => Ton::Ambre, Etat::Reussi => Ton::Vert, Etat::Rate => Ton::Rouge };
            let mut v = vec![Vec::new()];
            v.extend(retrait("●", 2, Ton::Fort, puce, false));
            let place = cols.saturating_sub(2 + cases(&l.texte) + 4);
            if v.len() == 2 && !l.detail.is_empty() && place > 8 {
                v[1].push(bout(2 + cases(&l.texte) + 2, borne(&l.detail, place), Ton::Discret));
            }
            v
        }
        Genre::Sortie => retrait(if suite { "" } else { "  ⎿" }, 5, Ton::Texte, Ton::Discret, false),
        Genre::Erreur => retrait(if suite { "" } else { "  ⎿" }, 5, Ton::Rouge, Ton::Discret, false),
        Genre::Reponse => retrait(if suite { "" } else { "  ⎿" }, 5, Ton::Texte, Ton::Discret, true),
        Genre::Note => retrait("", 2, Ton::Discret, Ton::Discret, true),
    }
}

fn est_sortie(g: Genre) -> bool { matches!(g, Genre::Sortie | Genre::Erreur | Genre::Reponse) }

// --- L'ecran entier -------------------------------------------------------------

/// Ce qu'on choisit d'une fleche : (texte, precision).
pub struct Liste<'a> { pub titre: &'a [String], pub options: &'a [(String, String)], pub choix: usize }

pub struct Vue<'a> {
    pub lignes: &'a [Ligne],
    /// La derniere ligne d'une reponse encore en train de s'ecrire.
    pub partiel: Option<&'a Ligne>,
    /// Ce qui tourne, et le battement de son signe.
    pub occupe: Option<(&'a str, u64)>,
    /// La question a trancher : elle remplace la saisie.
    pub question: Option<Liste<'a>>,
    pub avant: &'a str,
    pub texte: &'a str,
    pub invite: &'a str,
    pub palette: Option<Liste<'a>>,
    pub gauche: &'a str,
    pub droite: &'a str,
    pub defil: usize,
}

pub struct Image {
    pub rangs: Vec<Rang>,
    /// (colonne, rang) du curseur de saisie.
    pub curseur: Option<(usize, usize)>,
    /// Rangs cliquables : (rang, option).
    pub cibles: Vec<(usize, usize)>,
}

/// Lignes de la palette visibles d'un coup.
pub const PALETTE: usize = 8;
const AIDE_CHOIX: &str = "flèches puis Entrée, ou o / n ; Échap annule";
const SIGNES: [&str; 6] = ["·", "✢", "✳", "✻", "✳", "✢"];

fn horizontal(cols: usize, haut: bool) -> Rang {
    let (a, b) = if haut { ('╭', '╮') } else { ('╰', '╯') };
    let mut t = String::from(a);
    for _ in 0..cols.saturating_sub(2) { t.push('─') }
    t.push(b);
    vec![bout(0, t, Ton::Cadre)]
}

/// La premiere option visible d'une liste qui defile.
fn premiere(choix: usize, total: usize, visibles: usize) -> usize {
    (choix + 1).saturating_sub(visibles).min(total.saturating_sub(visibles))
}

fn options(l: &Liste, cols: usize, retrait: usize, max: usize, base: usize, cibles: &mut Vec<(usize, usize)>) -> Vec<Rang> {
    let depart = premiere(l.choix, l.options.len(), max);
    let colonne = l.options.iter().skip(depart).take(max).map(|o| cases(&o.0)).max().unwrap_or(0).min(cols / 2);
    l.options.iter().enumerate().skip(depart).take(max).enumerate().map(|(r, (i, (nom, precision)))| {
        cibles.push((base + r, i));
        let vise = i == l.choix;
        let ton = if vise { Ton::Accent } else { Ton::Texte };
        let mut rang = Vec::new();
        if vise { rang.push(bout(retrait, "❯", Ton::Accent)) }
        rang.push(bout(retrait + 2, borne(nom, colonne), ton));
        let x = retrait + 2 + colonne + 3;
        if !precision.is_empty() && x + 4 < cols {
            rang.push(bout(x, borne(precision, cols - x - 2), if vise { Ton::Accent } else { Ton::Discret }));
        }
        rang
    }).collect()
}

/// Compose l'ecran : l'historique au-dessus, la saisie juste dessous, comme une
/// conversation. L'historique cede sa place, jamais la saisie.
pub fn compose(v: &Vue, cols: usize, hauteur: usize) -> Image {
    let (cols, hauteur) = (cols.max(20), hauteur.max(4));
    let mut bas: Vec<Rang> = vec![Vec::new()];
    let mut curseur = None;
    let mut cibles = Vec::new();
    if let Some((quoi, battement)) = v.occupe {
        bas.push(vec![bout(0, SIGNES[battement as usize % SIGNES.len()], Ton::Accent), bout(2, borne(quoi, cols - 2), Ton::Accent)]);
        bas.push(Vec::new());
    }
    if let Some(q) = &v.question {
        bas.push(horizontal(cols, true));
        let mut dedans: Vec<Rang> = Vec::new();
        for (i, t) in q.titre.iter().enumerate() {
            for m in coupe(t, cols - 4, true) { dedans.push(vec![bout(2, m, if i == 0 { Ton::Fort } else { Ton::Ambre })]) }
        }
        dedans.push(Vec::new());
        let base = bas.len() + dedans.len();
        dedans.extend(options(q, cols, 2, q.options.len(), base, &mut cibles));
        for mut r in dedans {
            r.insert(0, bout(0, "│", Ton::Cadre));
            r.push(bout(cols - 1, "│", Ton::Cadre));
            bas.push(r);
        }
        bas.push(horizontal(cols, false));
        bas.push(vec![bout(2, borne(AIDE_CHOIX, cols - 4), Ton::Discret)]);
    } else {
        bas.push(horizontal(cols, true));
        let place = cols - 6;
        let decoupe = coupe(v.texte, place, false);
        // Le curseur en bout de rang plein passe au rang suivant.
        let c = cases(v.avant);
        let mut lignes: Vec<&str> = decoupe;
        if c / place >= lignes.len() { lignes.push("") }
        let max = (hauteur / 2).max(1);
        let depart = premiere(c / place, lignes.len(), max);
        for (i, t) in lignes.iter().enumerate().skip(depart).take(max) {
            let mut r = vec![bout(0, "│", Ton::Cadre)];
            if i == 0 { r.push(bout(2, "❯", Ton::Accent)) }
            if v.texte.is_empty() { r.push(bout(5, borne(v.invite, place - 1), Ton::Discret)) }
            else { r.push(bout(4, *t, Ton::Texte)) }
            r.push(bout(cols - 1, "│", Ton::Cadre));
            if i == c / place { curseur = Some((4 + c % place, bas.len())) }
            bas.push(r);
        }
        bas.push(horizontal(cols, false));
        match &v.palette {
            Some(p) => {
                let base = bas.len();
                bas.extend(options(p, cols, 1, PALETTE.min(hauteur / 2), base, &mut cibles));
            }
            None => {
                let d = borne(v.droite, cols / 2);
                let mut r = vec![bout(2, borne(v.gauche, cols.saturating_sub(cases(&d) + 6)), Ton::Discret)];
                r.push(bout(cols - cases(&d) - 2, d, Ton::Discret));
                bas.push(r);
            }
        }
    }
    // Une fenetre minuscule garde le bas du bloc de saisie.
    let trop = bas.len().saturating_sub(hauteur);
    bas.drain(..trop);
    let place = hauteur - bas.len();

    // On remonte depuis la fin : seules les lignes visibles sont coupees.
    let mut hauts: Vec<Rang> = Vec::new();
    let voulus = place + v.defil;
    let genre = |i: usize| i.checked_sub(1).map(|p| v.lignes[p].genre);
    if let Some(p) = v.partiel {
        hauts.extend(rangs(p, v.lignes.last().is_some_and(|l| est_sortie(l.genre)), cols).into_iter().rev());
    }
    for i in (0..v.lignes.len()).rev() {
        if hauts.len() >= voulus { break }
        hauts.extend(rangs(&v.lignes[i], genre(i).is_some_and(est_sortie), cols).into_iter().rev());
    }
    // Remonte plus haut que le debut : on montre le debut.
    let fin = hauts.len().min(voulus);
    let debut = fin.saturating_sub(place);
    let mut sortie: Vec<Rang> = hauts.drain(debut..fin).rev().collect();
    let decalage = sortie.len();
    sortie.extend(bas);
    let place_en = |r: usize| (r >= trop).then(|| r - trop + decalage);
    Image {
        curseur: curseur.and_then(|(x, r)| Some((x, place_en(r)?))),
        cibles: cibles.into_iter().filter_map(|(r, i)| Some((place_en(r)?, i))).collect(),
        rangs: sortie,
    }
}
