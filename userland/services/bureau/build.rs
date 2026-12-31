//! Les images et les polices du bureau sont preparees par le `build.rs` du noyau, qui
//! construit ce programme : il en donne le dossier.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bureau_ring3)");
    println!("cargo:rustc-check-cfg=cfg(volume_rr)");
    println!("cargo:rustc-check-cfg=cfg(volume_rr_rust)");
    println!("cargo:rustc-cfg=bureau_ring3");
    for v in ["BOUCHAUD_BUREAU_IMAGES", "BOUCHAUD_BUREAU_CFG", "BOUCHAUD_BUILD_COMMIT"] { println!("cargo:rerun-if-env-changed={v}"); }
    for c in env::var("BOUCHAUD_BUREAU_CFG").unwrap_or_default().split(',').filter(|c| !c.is_empty()) { println!("cargo:rustc-cfg={c}"); }
    for d in ["src/gui", "src/drivers", "src/net/encoding", "src/kernel", "src/assets"] { println!("cargo:rerun-if-changed=../../../{d}"); }
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../commun");
    let source = env::var_os("BOUCHAUD_BUREAU_IMAGES").expect("BOUCHAUD_BUREAU_IMAGES : le dossier de sortie du noyau");
    let sortie = env::var_os("OUT_DIR").expect("OUT_DIR");
    copie(Path::new(&source), Path::new(&sortie));
}

fn copie(de: &Path, vers: &Path) {
    println!("cargo:rerun-if-changed={}", de.join("atelier").display());
    for nom in ["DejaVuSans-Bold.ttf", "DejaVuSansMono.ttf", "DejaVuSansMono-Bold.ttf"] {
        fs::copy(de.join(format!("{nom}.deflate")), vers.join(format!("{nom}.deflate"))).expect("police");
    }
    for d in ["apps", "fichiers", "logo", "symboles"] {
        let (de, vers) = (de.join("atelier").join(d), vers.join("atelier").join(d));
        fs::create_dir_all(&vers).expect("dossier");
        for e in fs::read_dir(de).expect("images") {
            let e = e.expect("image").path();
            fs::copy(&e, vers.join(e.file_name().unwrap())).expect("image");
        }
    }
}
