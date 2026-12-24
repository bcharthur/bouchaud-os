//! `rustc --edition 2021 --test tools/shell/test_mots.rs`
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
