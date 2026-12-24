// SPDX-License-Identifier: GPL-3.0-only
//! Ouvrir un lien ou un dossier : le bureau ne l'offre pas encore aux applications.
use std::path::Path;

pub(crate) fn open_uri(_: &str) -> Result<(), String> { Err("Ouvrez ce lien dans Nautile".into()) }
pub(crate) fn open_display_settings() -> Result<(), String> { Err("Réglages de l'écran : voir Réglages".into()) }
pub(crate) fn show_in_folder(p: &Path) -> Result<(), String> { Err(format!("Dossier : {}", p.display())) }
