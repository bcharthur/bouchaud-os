//! BOUCHAUD_INTERPRETE_BORNE_V1 : aucun programme n'arrete la machine.
//!
//! `src/lang/mini_rust.rs` est compile tel quel et execute, comme dans le noyau,
//! sur une pile de 64 Kio. Un programme hostile rend une erreur ; il ne deborde
//! ni la pile ni la memoire, et il finit.
//!
//! La borne se mesure en octets de pile : le test est donc compile comme le
//! noyau, optimise et debordements verifies.
// rustc: -O -C overflow-checks=on
extern crate alloc;

#[path = "../../src/lang/mini_rust.rs"]
#[allow(dead_code, unused)]
mod mini_rust;

/// Une pile de noyau. Un debordement arrete tout le test, pas ce seul fil.
fn lance(source: String) -> (String, Option<String>) {
    std::thread::Builder::new().stack_size(64 * 1024)
        .spawn(move || mini_rust::run(&source)).unwrap().join().expect("panique")
}
fn refuse(source: String, raison: &str) {
    let erreur = lance(source).1.expect("une erreur est attendue");
    assert!(erreur.contains(raison), "{erreur}");
}
fn affiche(source: &str, attendu: &str) {
    assert_eq!(lance(source.into()), (attendu.to_string(), None));
}
const N: usize = 20_000;

#[test]
fn imbrication_sans_fin() {
    let trop = "trop imbriqué";
    refuse(format!("fn main() {{ let x = {}1{}; }}", "(".repeat(N), ")".repeat(N)), trop);
    refuse(format!("fn main() {{ let x = {}1; }}", "-".repeat(N)), trop);
    refuse(format!("fn main() {{ let x = {}1; }}", "[".repeat(N)), trop);
    refuse(format!("fn main() {{ {} }}", "loop {".repeat(N)), trop);
    refuse(format!("fn main() {{ if true {{}} {} }}", "else if true {}".repeat(N / 2)), trop);
}

#[test]
fn chaines_sans_fin() {
    let trop = "trop imbriqué";
    refuse(format!("fn main() {{ let x = 1{}; }}", "+1".repeat(N)), trop);
    refuse(format!("fn main() {{ let x = 1{}; }}", " && 1".repeat(N)), trop);
    refuse(format!("fn main() {{ let x = 1{}; }}", ".abs()".repeat(N)), trop);
    refuse(format!("fn main() {{ let x = 1{}; }}", "[0]".repeat(N)), trop);
}

#[test]
fn recursion_sans_fin() {
    assert!(lance("fn f(n: i64) -> i64 { f(n + 1) } fn main() { f(0); }".into()).1.is_some());
    assert!(lance("fn f(n: i64) -> i64 { if n > 0 { return 1 + (2 * (3 + f(n + 1))); } 0 } fn main() { f(1); }".into()).1.is_some());
}

#[test]
fn texte_sans_fin() {
    let trop = "trop de texte";
    refuse("fn main() { let mut s = \"abcdefgh\"; for i in 0..60 { s += s; } }".into(), trop);
    refuse("fn main() { let mut s = \"abcdefgh\"; loop { s = s + s; } }".into(), trop);
    refuse("fn main() { let mut s = \"abcdefgh\"; loop { s = format!(\"{}{}\", s, s); } }".into(), trop);
    refuse("fn main() { let s = \"ab\".repeat(9223372036854775807); }".into(), trop);
    refuse("fn main() { let s = \"ab\".repeat(0 - 1); }".into(), trop);
    refuse("fn main() { loop { println!(\"encore\"); } }".into(), "sortie trop longue");
    refuse(" ".repeat(300 * 1024), "trop grand");
}

#[test]
fn boucles_et_syntaxe_cassee_finissent() {
    refuse("fn main() { loop {} }".into(), "trop long");
    for source in ["fn f(5) {} fn main() {}", "fn f((a, b): i64) {} fn main() {}", "fn main() { let x: Vec<i64", "fn main(",
                   "fn f<T", "}}}} fn main() {}", "fn", "\"", "/*", "'", "{", "fn main() { println!(\"{\") }"] {
        let _ = lance(source.into());
    }
}

#[test]
fn nombres_extremes() {
    let min = "let a = 0 - 9223372036854775807 - 1;";
    for e in ["a / (0 - 1)", "a % (0 - 1)", "-a", "a.abs()", "abs(a)", "a.pow(0 - 1)", "sqrt(9223372036854775807)"] {
        assert_eq!(lance(format!("fn main() {{ {min} let b = {e}; }}")).1, None, "{e}");
    }
    assert_eq!(lance(format!("fn main() {{ {min} let mut b = a; b /= (0 - 1); }}")).1, None);
    affiche("fn main() { println!(\"{} {} {} {}\", sqrt(1), sqrt(2), sqrt(16), sqrt(17)); }", "1 1 4 4\n");
}

#[test]
fn un_programme_ordinaire_marche() {
    affiche("fn fib(n: i64) -> i64 { if n < 2 { return n; } return fib(n - 1) + fib(n - 2); } fn main() { println!(\"{}\", fib(12)); }", "144\n");
    affiche("fn main() { println!(\"Été : {} € {{ok}}\", 3); }", "Été : 3 € {ok}\n");
    affiche("fn main() { let mut s = \"\"; for i in 0..5 { s += i; } println!(\"{}\", s.repeat(2)); }", "0123401234\n");
}
