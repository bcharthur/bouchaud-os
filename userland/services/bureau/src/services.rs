// SPDX-License-Identifier: MIT OR Apache-2.0
//! La session du navigateur : le noyau en suit les processus (`src/gui/services.rs`).

use crate::appel;

pub const ARRETER: u8 = 2;
pub const DEMARRER: u8 = 1;
pub const REDEMARRER: u8 = 3;

pub fn demande(action: u8) { appel::navigateur_demande(action) }
pub fn prend_commande() -> u8 { appel::navigateur_commande() }
pub fn url_en_attente() -> bool { appel::navigateur_adresse_en_attente() }
pub fn mort_visible(v: bool) { appel::navigateur_mort_visible(v) }
pub fn prend_revient_visible() -> bool { appel::navigateur_revient() }
pub fn enregistre(pid: u32) { appel::navigateur_enregistre(pid) }
pub fn echec() { appel::navigateur_echec() }
pub fn relance_enfant_si_necessaire(t: u64) -> bool { appel::navigateur_enfant_a_relancer(t) }
pub fn racine() -> u32 { appel::navigateur_racine() }
pub fn arrete() { appel::navigateur_arrete() }
