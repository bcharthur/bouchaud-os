//! Langages encore interpretes dans le noyau.
//!
//! `mini_rust` : sous-ensemble Rust interprete (fn, let, if/else, while,
//! for..in, println!, arithmetique) pour la commande `rustc` et Rustpad.
//!
//! `expr` : evaluateur d'expressions, verifie par `expr-selftest`.
//!
//! Python et WebAssembly n'y sont plus (BOUCHAUD_PYTHON_ANNEAU3_V1) :
//! `python3` et `pip` sont des programmes de l'anneau 3, cherches dans PATH.

pub mod expr;
pub mod mini_rust;
