// SPDX-License-Identifier: MIT OR Apache-2.0
//! Les sources du noyau que le bureau emploie telles quelles : des tables et des calculs.
#[path = "../../../../src/drivers/display/composition_gpu.rs"]
pub mod composition_gpu;
#[path = "../../../../src/drivers/audio/hda_choix.rs"]
pub mod hda_choix;
#[path = "../../../../src/drivers/input/clavier_decodeur.rs"]
pub mod clavier_decodeur;
#[path = "../../../../src/kernel/security/natif.rs"]
pub mod natif;
#[path = "../../../../src/kernel/security/permissions.rs"]
pub mod permissions;
#[path = "../../../../src/net/encoding/mod.rs"]
pub mod encoding;
#[path = "../../../../src/gui/apps/rendu.rs"]
pub mod rendu;
#[path = "../../../../src/platform/pc/decor.rs"]
pub mod decor;
#[path = "../../../../src/kernel/historique_reglages.rs"]
pub mod historique_reglages;
