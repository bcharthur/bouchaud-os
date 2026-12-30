//! Elle annonce qu'elle recoit, et s'arrete avant d'ecouter : son partage doit
//! rendre sa place (tools/ci/banc_partage.py).
bo::application!(@note "api=1.13\nnom=Perdu\nversion=1.0\nrecoit=perdu\n");

fn main() { bo::journal("PERDU ouvert"); }
