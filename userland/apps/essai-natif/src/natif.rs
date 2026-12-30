//! L'application d'essai, native. Sa destination vient du banc, qui la sert.
mod essai;

bo::application!(@note concat!("api=1.10\nnom=Essai natif\nversion=1.0\nacces=documents\nreseau=", env!("ESSAI_DESTINATION"), "\n"));

fn main() { essai::joue(); }
