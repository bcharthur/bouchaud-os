//! Le decoupage d'une ligne en mots, pur (`tools/shell/test_mots.rs`).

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

/// Le reste de la ligne apres `n` mots (pour `echo`, `write`, ...).
pub fn remainder_after_tokens(line: &str, n: usize) -> &str {
    let mut i = passe_les_blancs(line, 0);
    for _ in 0..n {
        if i >= line.len() { return ""; }
        i = passe_les_blancs(line, mot(line, i).1);
    }
    line[i..].trim_end_matches(|c: char| c.is_ascii() && blanc(c as u8))
}
