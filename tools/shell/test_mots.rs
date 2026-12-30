//! `rustc --edition 2021 --test tools/shell/test_mots.rs`
extern crate alloc;
#[path = "../../src/shell/mots.rs"]
mod mots;
use mots::*;

fn mots_de(l: &str) -> Vec<&str> {
    let mut v = [""; 12];
    let n = tokenize(l, &mut v);
    v[..n].to_vec()
}

#[test]
fn des_guillemets_gardent_les_espaces() {
    assert_eq!(mots_de("cd '/media/CLE USB'"), ["cd", "/media/CLE USB"]);
    assert_eq!(mots_de("cp \"a b\"  'c d' "), ["cp", "a b", "c d"]);
    assert_eq!(mots_de("rm ''"), ["rm", ""]);
    assert_eq!(remainder_after_tokens("write 'a b' un  texte ", 2), "un  texte");
}

#[test]
fn le_reste_ne_change_pas() {
    assert_eq!(mots_de("  ls\t-l  /tmp\n"), ["ls", "-l", "/tmp"]);
    assert_eq!(mots_de("echo l'heure c'est"), ["echo", "l'heure", "c'est"]);
    assert_eq!(mots_de("echo 'jamais ferme"), ["echo", "'jamais", "ferme"]);
    assert_eq!(mots_de("A='x y' \u{e9}t\u{e9}"), ["A='x", "y'", "\u{e9}t\u{e9}"]);
    assert_eq!(mots_de(""), Vec::<&str>::new());
    assert_eq!(remainder_after_tokens("echo a  b", 1), "a  b");
    assert_eq!(remainder_after_tokens("echo", 1), "");
    assert_eq!(remainder_after_tokens("echo", 3), "");
}

#[test]
fn echo_perd_ses_guillemets_et_garde_ses_espaces() {
    assert_eq!(texte("echo \"T1 a; reboot\"", 1), "T1 a; reboot");
    assert_eq!(texte("echo '{\"a\": 1}'", 1), "{\"a\": 1}");
    assert_eq!(texte("echo l'heure  c'est  \"a  b\" fin ", 1), "l'heure  c'est  a  b fin");
    assert_eq!(texte("echo 'jamais ferme", 1), "'jamais ferme");
    assert_eq!(texte("echo", 1), "");
    assert_eq!(texte("echo ''", 1), "");
}

#[test]
fn un_programme_recoit_tous_ses_arguments() {
    let ligne = format!("p {}", (0..40).map(|i| i.to_string()).collect::<Vec<_>>().join(" "));
    assert_eq!(mots(&ligne).len(), 41);
    assert_eq!(mots("python3 -c 'print(1)'"), ["python3", "-c", "print(1)"]);
    assert!(mots("  ").is_empty());
}

fn coupe(l: &str) -> Vec<&str> {
    let (mut v, mut d) = (Vec::new(), 0);
    while let Some(p) = hors_guillemets(l, d, |b| b == b';' || b == b'|') { v.push(&l[d..p]); d = p + 1; }
    v.push(&l[d..]);
    v
}

#[test]
fn un_operateur_entre_guillemets_est_du_texte() {
    assert_eq!(coupe("echo \"a; reboot\""), ["echo \"a; reboot\""]);
    assert_eq!(coupe("python3 -c 'import os; print(1|2)' ; ls"), ["python3 -c 'import os; print(1|2)' ", " ls"]);
    assert_eq!(coupe("a \"x;y\";b|c"), ["a \"x;y\"", "b", "c"]);
    assert_eq!(coupe("export U='http://a/?x;y'"), ["export U='http://a/?x;y'"]);
    assert_eq!(coupe("export U='a'\\''b;c'"), ["export U='a'\\''b;c'"]);
}

#[test]
fn une_apostrophe_de_phrase_ne_protege_rien() {
    assert_eq!(coupe("echo l'heure; ls"), ["echo l'heure", " ls"]);
    assert_eq!(coupe("echo 'jamais ferme; ls"), ["echo 'jamais ferme", " ls"]);
    assert_eq!(coupe("echo l'un; echo l'autre"), ["echo l'un", " echo l'autre"]);
}

#[test]
fn les_variables() {
    let v = |n: &str| match n { "HOME" => Some("/h; ls".to_string()), _ => None };
    assert_eq!(developpe("\u{e9}t\u{e9} $HOME/\u{e0} $?", 7, v), "\u{e9}t\u{e9} /h; ls/\u{e0} 7");
    assert_eq!(developpe("a${HOME}b ${RIEN}$ $", 0, v), "a/h; lsb $ $");
    assert_eq!(developpe("e '$HOME' \"$HOME\"", 0, v), "e '$HOME' \"/h; ls\"");
    assert_eq!(developpe("${HOME", 0, v), "${HOME");
    assert_eq!(developpe("$HOME$HOME", 0, v), "/h; ls/h; ls");
}

#[test]
fn aucune_ligne_ne_fait_tomber_le_shell() {
    let pieces = ["'", "\"", ";", "|", "&", ">", "$", "{", "}", "?", "\u{e9}", " ", "a", "=", "\\"];
    let mut g = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..200_000 {
        let mut l = String::new();
        for _ in 0..(g % 14) { g ^= g << 13; g ^= g >> 7; g ^= g << 17; l.push_str(pieces[(g % 15) as usize]); }
        g = g.wrapping_mul(6364136223846793005).wrapping_add(1);
        assert_eq!(coupe(&l).len(), 1 + octets(&l).filter(|&(_, b, p)| p == Protection::Aucune && matches!(b, b';' | b'|')).count());
        developpe(&l, 1, |_| None);
        mots_de(&l);
    }
}

fn dossier(ou: &str) -> Vec<String> {
    let noms: &[&str] = match ou {
        "" => &["b.txt", "a.txt", "photo 1.jpg", ".cache", "-r", "l'été.txt"],
        "/tmp/" => &["dl-2", "dl-1", "autre"],
        "/q/" => &["a\"' b*"],
        _ => &[],
    };
    noms.iter().map(|n| n.to_string()).collect()
}

#[test]
fn une_etoile_devient_des_noms() {
    let d = |l: &str| deplie(l, dossier);
    assert_eq!(d("rm /tmp/dl-*").unwrap(), "rm '/tmp/dl-1' '/tmp/dl-2'");
    assert_eq!(mots(&d("rm *.txt").unwrap()), ["rm", "a.txt", "b.txt", "l'été.txt"]);
    assert_eq!(mots(&d("cat photo?1*").unwrap()), ["cat", "photo 1.jpg"]);
    // Ni fichier cache, ni nom pris pour une option.
    assert_eq!(mots(&d("rm *").unwrap()), ["rm", "./-r", "a.txt", "b.txt", "l'été.txt", "photo 1.jpg"]);
    assert_eq!(mots(&d("ls .c*").unwrap()), ["ls", ".cache"]);
    // Rien ne suit : la commande ne part pas.
    assert_eq!(d("rm x*"), Err("aucun fichier ne correspond à x*".to_string()));
    assert_eq!(d("rm /a*/b"), Ok("rm /a*/b".to_string()));
    assert!(d("rm /q/*").is_err());
}

#[test]
fn une_etoile_entre_guillemets_reste_une_etoile() {
    for l in ["grep 'a*' f", "echo \"*\"", "  rm   a.txt "] { assert_eq!(deplie(l, dossier).unwrap(), l); }
}

#[test]
fn un_modele_se_suit_entier() {
    for (m, n, oui) in [("*", "", true), ("a*b*c", "aXbYbZc", true), ("a*b", "abc", false), ("?", "é", true), ("?", "", false), ("**a", "ba", true), ("a", "ab", false)] {
        assert_eq!(suit(m, n), oui, "{m} {n}");
    }
}

#[test]
fn chaque_sortie_va_ou_on_la_dirige() {
    use Vers::*;
    let e = |l: &'static str| { let e = etage(l).unwrap(); (mots(&e.commande).join(" "), e.entree, e.sortie, e.erreurs) };
    assert_eq!(e("ls -l"), ("ls -l".into(), None, Suite, Personne));
    assert_eq!(e("p a > f"), ("p a".into(), None, Fichier("f", false), Personne));
    assert_eq!(e("p>>f"), ("p".into(), None, Fichier("f", true), Personne));
    assert_eq!(e("p 2> f"), ("p".into(), None, Suite, Fichier("f", false)));
    assert_eq!(e("p 2>>f a"), ("p a".into(), None, Suite, Fichier("f", true)));
    assert_eq!(e("p > a 2> b"), ("p".into(), None, Fichier("a", false), Fichier("b", false)));
    assert_eq!(e("p > a 2>&1"), ("p".into(), None, Fichier("a", false), Sortie));
    assert_eq!(e("p 2>&1 > a"), ("p".into(), None, Fichier("a", false), Personne));
    assert_eq!(e("p &> a"), ("p".into(), None, Fichier("a", false), Sortie));
    assert_eq!(e("p 2>&1"), ("p".into(), None, Suite, Sortie));
    assert_eq!(e("echo x >&2"), ("echo x".into(), None, Personne, Personne));
    assert_eq!(e("p 2> f >&2"), ("p".into(), None, Fichier("f", false), Sortie));
    assert_eq!(e("p < a > b"), ("p".into(), Some("a"), Fichier("b", false), Personne));
    // Un « 2 » qui est un argument, un nom entre guillemets, une etoile de texte.
    assert_eq!(e("echo a2> f"), ("echo a2".into(), None, Fichier("f", false), Personne));
    assert_eq!(e("p > 'a b' c"), ("p c".into(), None, Fichier("'a b'", false), Personne));
    assert_eq!(e("echo '2> f'"), ("echo 2> f".into(), None, Suite, Personne));
}

#[test]
fn une_redirection_sans_fichier_se_dit() {
    for l in ["p >", "p 2> ", "p > > f", "p <", "p >&9", "p 2>&2"] { assert!(etage(l).is_err(), "{l}"); }
}
