// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ce que le noyau decide seul du controleur Bluetooth. PUR.

/// Entre deux controleurs (`vid << 16 | pid`, 0 = aucun), faut-il passer au
/// nouveau ? L'Intel integre a la priorite : c'est celui dont on a le firmware.
pub fn preferer(actuel: u32, nouveau: u32) -> bool {
    actuel == 0 || nouveau >> 16 == 0x8087 || actuel >> 16 != 0x8087
}

/// Un nom de firmware que le service peut demander, et rien d'autre du disque.
pub fn firmware_permis(nom: &[u8]) -> bool {
    nom.len() <= 40 && nom.starts_with(b"ibt-") && nom.ends_with(b".sfi")
        && nom[..nom.len() - 4].iter().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase() || *c == b'-')
}
