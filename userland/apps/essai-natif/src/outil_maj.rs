//! L'application que le banc met a jour en silence (`tools/ci/banc_maj_applications.py`).
//! `OUTIL_NOTE` : son manifeste ; `OUTIL_TOMBE` : elle tombe a l'ouverture.
mod outil;

bo::application!(@note env!("OUTIL_NOTE"));

fn main() {
    if option_env!("OUTIL_TOMBE").is_some() { panic!("la version ratee"); }
    outil::joue(env!("OUTIL_VERSION"));
}
