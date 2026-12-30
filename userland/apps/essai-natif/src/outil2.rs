//! L'application que le banc installe, mise a jour.
mod outil;

bo::application!(@note "api=1.11\nnom=Outil\nversion=1.1\nacces=cles\n");

fn main() { outil::joue("1.1"); }
