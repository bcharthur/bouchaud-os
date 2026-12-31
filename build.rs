//! Build-time assets for exception paths.
//!
//! A kernel fault cannot allocate or initialise a TTF rasterizer.  We rasterize
//! the bundled DejaVu Sans once on the build host and include fixed alpha
//! atlases in the kernel.  Fault rendering then remains lock-free and
//! allocation-free while keeping antialiased glyphs.

use std::{env, fs, path::PathBuf};

extern crate alloc;
#[allow(dead_code)]
#[path = "src/net/encoding/inflate.rs"]
pub mod inflate;
mod net {
    pub mod encoding {
        pub use crate::inflate;
    }
}
#[allow(dead_code)]
#[path = "userland/libs/image/png.rs"]
mod png;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bureau_ring3)");
    println!("cargo:rustc-check-cfg=cfg(volume_rr)");
    println!("cargo:rerun-if-env-changed=BO_RR_INDEX");
    println!("cargo:rustc-check-cfg=cfg(volume_rr_rust)");
    println!("cargo:rerun-if-env-changed=BO_RR_RUST_INDEX");
    println!("cargo:rustc-check-cfg=cfg(volume_outils)");
    println!("cargo:rerun-if-env-changed=BO_OUTILS_INDEX");
    let rust = env::var_os("BO_RR_RUST_INDEX");
    let outils = env::var_os("BO_OUTILS_INDEX");
    assert!(outils.is_none() || rust.is_some(), "le volume outils necessite celui de Rust");
    assert!(rust.is_none() || env::var_os("BO_RR_INDEX").is_some(),
        "le complement Rust necessite le volume de l'IDE");
    if let Some(path) = env::var_os("BO_RR_INDEX") {
        assert!(env::var_os("CARGO_FEATURE_LAB_NVME").is_some()
            || env::var_os("CARGO_CFG_TARGET_OS").as_deref() == Some("none".as_ref())
                && env::var_os("CARGO_FEATURE_REFERENCE_DESKTOP").is_none(),
            "volume applicatif réservé au LAB NVMe et aux bancs sans bureau de reference");
        let serveur = indice_lab(path.into(), 2 << 30, "BO_RR_EMBARQUE");
        println!("cargo:rustc-cfg=volume_rr");
        if let Some(rust) = rust {
            assert_eq!(serveur, indice_lab(rust.into(), 1 << 30, "BO_RR_RUST_EMBARQUE"),
                "miroirs de volumes differents");
            println!("cargo:rustc-cfg=volume_rr_rust");
        }
        if let Some(outils) = outils {
            index_outils(outils.into());
            println!("cargo:rustc-cfg=volume_outils");
        }
    }
    const FONT_PATH: &str = "src/assets/fonts/DejaVuSans.ttf";
    println!("cargo:rerun-if-changed={FONT_PATH}");

    // LE TAMPON DE CONSTRUCTION DOIT SUIVRE LA VARIABLE.
    //
    // `blackbox::BUILD_COMMIT` lit `BOUCHAUD_BUILD_COMMIT` par `option_env!`,
    // donc a la COMPILATION. Sans cette ligne, cargo ne recompile pas quand
    // la variable change : l'image gardait la valeur figee a la premiere
    // construction. L'archive du 18 septembre porte « commit=inconnu » sur
    // une image construite avec la variable posee -- et une archive qui ne
    // sait pas de quel binaire elle vient ne prouve rien.
    println!("cargo:rerun-if-env-changed=BOUCHAUD_BUILD_COMMIT");
    println!("cargo:rerun-if-env-changed=BOUCHAUD_BUILD_LOT");
    // P18_BRDP_BUILD_TRUTH_V1: option_env! est resolu a la compilation.
    // Sans invalidation, une image physique peut garder un noyau sans BRDP.
    // Ne jamais publier la VALEUR du jeton dans la sortie du build script.
    println!("cargo:rerun-if-env-changed=BOUCHAUD_DEBUG_TOKEN");

    // ET SI PERSONNE NE POSE LA VARIABLE, ON LA TROUVE SOI-MEME.
    //
    // Deux archives physiques de suite portent « commit=inconnu » alors que
    // l'image venait d'un commit connu : le tampon dependait de ce que
    // l'appelant veuille bien exporter, et un `cargo build` a la main ne le
    // veut jamais. Une archive qui ignore de quel binaire elle vient ne
    // prouve rien -- c'est tout l'objet du tampon.
    //
    // `rustc-env` pose la variable POUR la compilation, donc `option_env!` la
    // voit quelle que soit la facon dont le noyau a ete construit.
    if env::var_os("BOUCHAUD_BUILD_COMMIT").is_none() {
        if let Some(commit) = commit_git() {
            println!("cargo:rustc-env=BOUCHAUD_BUILD_COMMIT={commit}");
        }
    }
    // Dans un worktree, .git est un fichier. HEAD change au changement
    // de branche, mais seul le fichier de la référence change au commit.
    let reference = git(&["symbolic-ref", "-q", "HEAD"]);
    for nom in [Some("HEAD"), reference.as_deref(), Some("packed-refs")].into_iter().flatten() {
        if let Some(chemin) = git(&["rev-parse", "--git-path", nom]) {
            if std::path::Path::new(&chemin).is_file() {
                println!("cargo:rerun-if-changed={chemin}");
            }
        }
    }

    let bytes = fs::read(FONT_PATH).expect("read bundled DejaVu Sans");
    let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
        .expect("parse bundled DejaVu Sans");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));

    // BOUCHAUD_POLICES_COMPRESSEES_V1 : ces trois polices ne servent qu'une fois
    // par demarrage. La partition d'un slot est de taille fixe et le noyau y est
    // range tel quel : compressees, elles y prennent moitie moins.
    for nom in ["DejaVuSans-Bold.ttf", "DejaVuSansMono.ttf", "DejaVuSansMono-Bold.ttf"] {
        let chemin = format!("src/assets/fonts/{nom}");
        println!("cargo:rerun-if-changed={chemin}");
        let octets = fs::read(&chemin).expect("police embarquee");
        fs::write(output.join(format!("{nom}.deflate")), miniz_oxide::deflate::compress_to_vec(&octets, 10))
            .expect("ecrire la police compressee");
    }

    images_embarquees(&output);
    commandes_de_fichiers(&output);
    for nom in ["bluetoothd", "wifid", "usbd", "bureau"] { service(nom, &output); }

    for scale in 1usize..=6 {
        let cell_width = 8 * scale;
        let cell_height = 10 * scale;
        let mut atlas = vec![0u8; 95 * cell_width * cell_height];
        let baseline = 8 * scale;

        for ascii in 32u8..=126 {
            let (metrics, bitmap) = font.rasterize(ascii as char, 8.0 * scale as f32);
            let left = ((cell_width as isize - metrics.width as isize) / 2).max(0);
            let top = baseline as isize - metrics.height as isize - metrics.ymin as isize;
            let glyph = (ascii - 32) as usize;
            for source_y in 0..metrics.height {
                let target_y = top + source_y as isize;
                if !(0..cell_height as isize).contains(&target_y) { continue; }
                for source_x in 0..metrics.width {
                    let target_x = left + source_x as isize;
                    if !(0..cell_width as isize).contains(&target_x) { continue; }
                    let source = bitmap[source_y * metrics.width + source_x];
                    let target = glyph * cell_width * cell_height
                        + target_y as usize * cell_width + target_x as usize;
                    atlas[target] = atlas[target].max(source);
                }
            }
        }

        fs::write(output.join(format!("fault-font-{scale}.bin")), atlas)
            .expect("write exception font atlas");
    }
}

/// BOUCHAUD_IMAGES_HORS_NOYAU_V1 : les images du bureau, pixels compresses
/// (`atelier::assets::ouvre`). Le noyau ne lit pas de PNG.
fn images_embarquees(sortie: &std::path::Path) {
    println!("cargo:rerun-if-changed=userland/libs/image/png.rs");
    for dossier in ["apps", "fichiers", "logo", "symboles"] {
        let source = format!("src/assets/atelier/{dossier}");
        println!("cargo:rerun-if-changed={source}");
        let sortie = sortie.join("atelier").join(dossier);
        fs::create_dir_all(&sortie).expect("dossier des images");
        for entree in fs::read_dir(&source).expect("images du bureau") {
            let chemin = entree.expect("image du bureau").path();
            if chemin.extension().is_none_or(|e| e != "png") { continue; }
            let image = png::decode(&fs::read(&chemin).expect("lire une image"))
                .unwrap_or_else(|| panic!("{} illisible", chemin.display()));
            let cotes = [image.largeur, image.hauteur].map(|c| u16::try_from(c).expect("image trop grande"));
            let mut octets: Vec<u8> = cotes.iter().flat_map(|c| c.to_le_bytes()).collect();
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
            octets.extend(miniz_oxide::deflate::compress_to_vec(&pixels, 10));
            fs::write(sortie.join(chemin.file_stem().unwrap()).with_extension("img"), octets).expect("ecrire une image");
        }
    }
}

/// BOUCHAUD_OUTILS_RING3_V1 : les commandes de fichiers du shell, un programme
/// de l'anneau 3 range dans le noyau et pose dans `/bin` au demarrage.
fn commandes_de_fichiers(output: &std::path::Path) {
    let source = "userland/apps/outils/outils.rs";
    println!("cargo:rerun-if-changed=userland/apps/outils");
    let programme = output.join("outils");
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    // Rien de cette machine dans le programme : deux constructions sont identiques.
    let etat = std::process::Command::new(rustc)
        .args(["--edition=2021", "--crate-name=outils", "--target=x86_64-unknown-linux-musl", "-Copt-level=s", "-Clto=fat",
            "-Ccodegen-units=1", "-Cpanic=abort", "-Cstrip=symbols", "-Clinker=rust-lld", "-Dwarnings"])
        .arg(format!("--remap-path-prefix={}=.", env::current_dir().expect("depot").display()))
        .arg("-o").arg(&programme).arg(source)
        .env_remove("RUSTC_WRAPPER").env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status().expect("lancer rustc");
    assert!(etat.success(), "{source} ne se construit pas : rustup target add x86_64-unknown-linux-musl");
    embarque(&programme, &output.join("outils.deflate"));
}

/// BOUCHAUD_BLUETOOTHD_V1 : le Bluetooth, un programme que le noyau porte et confine.
fn service(nom: &str, output: &std::path::Path) {
    let ici = env::current_dir().expect("depot");
    let projet = ici.join("userland/services").join(nom);
    println!("cargo:rerun-if-changed=userland/services/{nom}");
    println!("cargo:rerun-if-changed=userland/services/commun");
    let cible = output.join(nom);
    let mut cargo = std::process::Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    // Les reglages du noyau (`target`, `RUSTFLAGS`) ne sont pas les siens. Depuis la
    // racine, son `.cargo/config.toml` ne s'applique pas.
    for (nom, _) in env::vars_os() {
        let nom = nom.to_string_lossy().into_owned();
        if nom.starts_with("CARGO_") && nom != "CARGO_HOME" && nom != "CARGO_NET_OFFLINE" || nom.starts_with("RUSTC") || nom == "RUSTFLAGS" { cargo.env_remove(nom); }
    }
    if let Some(rustc) = env::var_os("RUSTC") { cargo.env("RUSTC", rustc); }
    // Le bureau est fait des sources du noyau, avec ses images et ses variantes.
    cargo.env("BOUCHAUD_BUREAU_IMAGES", output);
    let options: Vec<&str> = [("BO_RR_INDEX", "volume_rr"), ("BO_RR_RUST_INDEX", "volume_rr_rust")].into_iter().filter(|(v, _)| env::var_os(v).is_some()).map(|(_, c)| c).collect();
    cargo.env("BOUCHAUD_BUREAU_CFG", options.join(","));
    let mut variantes_du_noyau = String::new();
    // Il lit les descripteurs avec les memes sources que le noyau.
    if nom == "usbd" { println!("cargo:rerun-if-changed=src/drivers/usb"); }
    if nom == "usbd" && env::var_os("CARGO_FEATURE_BANC_BUREAU_HOSTILE").is_some() { variantes_du_noyau = "banc-hostile".into(); }
    if nom == "bureau" {
        let variantes: Vec<&str> = [("REFERENCE_DESKTOP", "reference-desktop"), ("INSTALLATEUR", "installateur"), ("BANC_GPU_PERTE_SCANOUT", "banc-gpu-perte-scanout"), ("BANC_BUREAU_HOSTILE", "banc-bureau-hostile")]
            .into_iter().filter(|(v, _)| env::var_os(format!("CARGO_FEATURE_{v}")).is_some()).map(|(_, f)| f).collect();
        variantes_du_noyau = variantes.join(",");
        for sources in ["src", "assets"] { println!("cargo:rerun-if-changed={sources}"); }
    }
    let etat = cargo.current_dir("/").args(["build", "--features", &variantes_du_noyau, "--release", "--locked", "--quiet", "--target", "x86_64-unknown-linux-musl", "--manifest-path"])
        .arg(projet.join("Cargo.toml")).arg("--target-dir").arg(&cible)
        .env("CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER", "rust-lld")
        .env("CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS", format!("--remap-path-prefix={}=.", ici.display()))
        .status().expect("lancer cargo");
    assert!(etat.success(), "{nom} ne se construit pas");
    embarque(&cible.join("x86_64-unknown-linux-musl/release").join(nom), &output.join(format!("{nom}.deflate")));
}

fn embarque(programme: &std::path::Path, sortie: &std::path::Path) {
    let octets = fs::read(programme).expect("lire un programme");
    fs::write(sortie, miniz_oxide::deflate::compress_to_vec(&octets, 10)).expect("ecrire un programme");
}

/// Le commit court, lu depuis git au moment de la construction.
///
/// Rend `None` hors d'un depot : une archive sans tampon vaut mieux qu'un
/// tampon faux.
fn commit_git() -> Option<String> {
    git(&["rev-parse", "--short=12", "HEAD"])
}

fn git(args: &[&str]) -> Option<String> {
    let sortie = std::process::Command::new("git")
        .args(args)
        .output()
        .ok()?;
    if !sortie.status.success() {
        return None;
    }
    let texte = String::from_utf8(sortie.stdout).ok()?;
    let texte = texte.trim().to_string();
    if texte.is_empty() {
        None
    } else {
        Some(texte)
    }
}

/// Repli du volume « outils » (src/fs/outils_index.rs) : la forme seulement, la
/// signature du noyau le couvre.
fn index_outils(path: PathBuf) {
    let path = path.canonicalize().unwrap();
    let index = fs::read(&path).unwrap();
    assert!(index.len() > 84 && index.starts_with(b"BOOUTIL1"), "index outils illisible");
    let n = u32::from_be_bytes(index[16..20].try_into().unwrap()) as usize;
    assert!((1024..=1 << 30).contains(&n) && n % 512 == 0);
    assert_eq!(index.len(), 84 + n.div_ceil(8 << 20) * 36);
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rustc-env=BO_OUTILS_EMBARQUE={}", path.display());
}

fn indice_lab(path: PathBuf, max: usize, variable: &str) -> [u8; 6] {
    let path = path.canonicalize().unwrap();
    let index = fs::read(&path).unwrap();
    assert!(index.len() >= 10, "index LAB tronque");
    let n = u32::from_be_bytes(index[6..10].try_into().unwrap()) as usize;
    assert!((1024..=max).contains(&n) && n % 512 == 0);
    assert_eq!(index.len(), 10 + n.div_ceil(8 << 20) * 36);
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rustc-env={variable}={}", path.display());
    index[..6].try_into().unwrap()
}
