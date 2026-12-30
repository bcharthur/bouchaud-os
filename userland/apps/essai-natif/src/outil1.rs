//! L'application que le banc installe.
mod outil;

bo::application!(@note "api=1.11\nnom=Outil\nversion=1.0\n");

fn main() { outil::joue("1.0"); }
