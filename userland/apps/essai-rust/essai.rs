//! ESSAI-RUST -- execute un petit programme Rust, en ring 3 (BOUCHAUD_ESSAI_RUST_V1).
//!
//!     essai-rust FICHIER.rs
//!
//! Notes le lance pour « Executer le programme ». Meme interpreteur que la
//! commande `rust` du terminal, mais dans son propre processus : un programme
//! qui s'emballe n'emporte que lui.
extern crate alloc;

#[path = "../../../src/lang/mini_rust.rs"]
#[allow(dead_code)]
mod mini_rust;

use std::io::Write;

fn main() {
    let Some(chemin) = std::env::args().nth(1) else {
        eprintln!("usage: essai-rust FICHIER.rs");
        std::process::exit(2);
    };
    let source = match std::fs::read_to_string(&chemin) {
        Ok(s) => s,
        Err(e) => {
            println!("Lecture impossible : {e}");
            std::process::exit(2);
        }
    };
    let (texte, erreur) = mini_rust::run(&source);
    let mut sortie = std::io::stdout().lock();
    let _ = sortie.write_all(texte.as_bytes());
    if let Some(e) = &erreur {
        if !texte.is_empty() && !texte.ends_with('\n') {
            let _ = sortie.write_all(b"\n");
        }
        let _ = writeln!(sortie, "Erreur : {e}");
    }
    let _ = sortie.flush();
    std::process::exit(erreur.is_some() as i32);
}
