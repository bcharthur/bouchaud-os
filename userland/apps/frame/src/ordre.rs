// SPDX-License-Identifier: GPL-3.0-only
//! Ce que l'application de fonds demande au lecteur.
//!
//! L'application lance un `frame-tools run-wallpaper` par fond, comme sur les
//! autres systemes. Ici il ne dessine pas : il pose un ordre, que le lecteur
//! (`frame-fond`, tenu par le bureau) execute tant que `frame-tools` vit. Sans
//! ordre, le lecteur joue ce que disent les reglages enregistres.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

/// En memoire : rien ne doit survivre a un redemarrage. Voir `lance.c`.
const DOSSIER: &str = "/tmp/fonds";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Ordre { pub pid: u32, pub numero: u64, pub chemin: PathBuf }

#[derive(Serialize, Deserialize)]
pub struct Reponse { pub numero: u64, pub refus: Option<String> }

pub fn place(nom: &str) -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| DOSSIER.into(), PathBuf::from).join(nom)
}

fn pose<T: Serialize>(nom: &str, v: &T) -> std::io::Result<()> {
    let (vers, neuf) = (place(nom), place(&format!("{nom}.{}", std::process::id())));
    if let Some(d) = vers.parent() { std::fs::create_dir_all(d)?; }
    std::fs::write(&neuf, serde_json::to_vec(v)?)?;
    std::fs::rename(neuf, vers)
}

fn prend<T: DeserializeOwned>(nom: &str) -> Option<T> { serde_json::from_slice(&std::fs::read(place(nom)).ok()?).ok() }

fn vivant(pid: u32) -> bool { Path::new("/proc").join(pid.to_string()).exists() }

impl Ordre {
    pub fn pose(&self) -> std::io::Result<()> { pose("ordre", self) }
    /// L'ordre en cours, si celui qui l'a donne vit encore.
    pub fn lit() -> Option<Self> { prend::<Self>("ordre").filter(|o| vivant(o.pid)) }
}

impl Reponse {
    pub fn pose(&self) { let _ = pose("reponse", self); }
    pub fn lit(numero: u64) -> Option<Self> { prend::<Self>("reponse").filter(|r| r.numero == numero) }
}
