// SPDX-License-Identifier: GPL-3.0-only
//! `frame-tools` pour Bouchaud OS : les deux commandes que l'application appelle.
//!
//! `run-wallpaper CHEMIN ...` donne l'ordre au lecteur et vit tant que ce fond
//! est voulu ; `video-thumb VIDEO IMAGE` en fait la vignette.

use frame_fond::ordre::{Ordre, Reponse};
use frame_fond::{film, reconnait};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

fn fond(args: &[String]) -> Result<(), String> {
    let chemin = PathBuf::from(args.first().filter(|a| !a.starts_with("--")).ok_or("fond absent")?);
    reconnait(&chemin)?;
    let numero = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64) ^ u64::from(std::process::id());
    frame_desktop_host::pause(false);
    Ordre { pid: std::process::id(), numero, chemin }.pose().map_err(|e| format!("ordre non pos\u{e9} : {e}"))?;
    let debut = Instant::now();
    loop {
        if let Some(r) = Reponse::lit(numero) {
            if let Some(refus) = r.refus { return Err(refus); }
            break;
        }
        if debut.elapsed() > Duration::from_secs(60) { return Err("Le bureau ne joue pas les fonds (carte graphique absente ?)".into()); }
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(i) = args.iter().position(|a| a == "--ready-event") && let Some(nom) = args.get(i + 1) {
        frame_desktop_host::signal_named_event(nom);
    }
    // L'application arrete ce programme quand le fond change. Si elle tombe, il part aussi.
    // SAFETY : sans argument ni effet.
    let parent = unsafe { libc::getppid() };
    while unsafe { libc::getppid() } == parent { std::thread::sleep(Duration::from_secs(1)); }
    Ok(())
}

fn vignette(args: &[String]) -> Result<(), String> {
    let [de, vers, ..] = args else { return Err("video-thumb VIDEO IMAGE".into()) };
    // Ce texte dit a l'application que la video elle-meme est illisible.
    let illisible = |e: Box<dyn std::error::Error>| format!("libmpv produced no cover image frame: {e}");
    let mut v = film::ouvre(Path::new(de), || {}).map_err(illisible)?;
    let l = v.width().min(480);
    let h = (v.height() * l / v.width()).max(2);
    v.set_output_size(l, h);
    let pas = v.stride();
    let o = v.render().ok_or("libmpv produced no cover image frame")?;
    let rvb = o.chunks(pas).take(h as usize).flat_map(|r| r[..l as usize * 4].chunks(4).flat_map(|p| [p[0], p[1], p[2]])).collect();
    image::RgbImage::from_raw(l, h, rvb).ok_or("taille")?.save(vers).map_err(|e| e.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("run-wallpaper") => fond(&args[1..]),
        Some("video-thumb") => vignette(&args[1..]),
        _ => Err("commande absente de Bouchaud OS".into()),
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
