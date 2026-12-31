// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c, `iwx_attach` (ISC) : voir THIRD_PARTY_LICENSES/.
//! BOUCHAUD_IWX_CARTES_V1 -- quelle carte est-ce, quel firmware lui faut-il, et
//! comment la reveiller. PUR.
//!
//! La famille 22000 d'Intel est la meme puce sous deux formes : l'AX200, une carte
//! entiere, et l'AX201 (ou une 9461, 9462, 9560), dont la moitie numerique est dans
//! le processeur des portables Intel de dixieme et onzieme generation. Le protocole
//! du firmware est le meme ; changent son fichier, le reveil et l'horloge.

pub const VENDEUR_INTEL: u16 = 0x8086;
pub const AX200: u16 = 0x2723;

/// Un jeu de constantes du chipset : delai LTR (`iwl_soc_flags`) et latence du quartz, en us.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Horloge { pub ltr: u32, pub faible_latence: bool, pub latence_us: u32 }

const LTR_200: u32 = 1;
const LTR_2500: u32 = 2;
const LTR_1820: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carte {
    pub nom: &'static str,
    pub firmware: &'static str,
    /// La moitie numerique est dans le chipset : reveil et LTR differents. `None` : carte entiere.
    pub integree: Option<Horloge>,
}

/// L'horloge du chipset qui porte cette puce, d'apres son numero PCI.
fn chipset(produit: u16) -> Option<Horloge> {
    let h = |ltr, faible_latence, latence_us| Some(Horloge { ltr, faible_latence, latence_us });
    match produit {
        0x02f0 | 0x06f0 | 0xa0f0 => h(LTR_200, false, 500),
        0x34f0 | 0x3df0 | 0x4df0 => h(LTR_1820, false, 1820),
        0x43f0 => h(LTR_2500, true, 12_000),
        _ => None,
    }
}

/// Ce pilote sait-il conduire ce peripherique ?
pub fn connue(vendeur: u16, produit: u16) -> bool { vendeur == VENDEUR_INTEL && (produit == AX200 || chipset(produit).is_some()) }

/// `hw_rev` et `rf_id` : `CSR_HW_REV` et `CSR_HW_RF_ID`, tels que lus. `None` : une
/// revision que personne n'a decrite ; lui donner un firmware au hasard ne sert a rien.
pub fn identifie(produit: u16, hw_rev: u32, rf_id: u32) -> Option<Carte> {
    if produit == AX200 {
        return Some(Carte { nom: "AX200", firmware: "/lib/firmware/iwlwifi-cc-a0-77.ucode", integree: None });
    }
    let horloge = chipset(produit)?;
    // La moitie radio : JF (Wi-Fi 5) ou HR (Wi-Fi 6).
    let jf = matches!(rf_id >> 12 & 0xfff, 0x105 | 0x108);
    let firmware = match (hw_rev >> 4 & 0xfff, hw_rev & 3, jf) {
        (0x35, _, false) => "/lib/firmware/iwlwifi-QuZ-a0-hr-b0-77.ucode",
        (0x35, _, true) => "/lib/firmware/iwlwifi-QuZ-a0-jf-b0-77.ucode",
        (0x33, 2, false) => "/lib/firmware/iwlwifi-Qu-c0-hr-b0-77.ucode",
        (0x33, 2, true) => "/lib/firmware/iwlwifi-Qu-c0-jf-b0-77.ucode",
        (0x33, _, false) => "/lib/firmware/iwlwifi-Qu-b0-hr-b0-77.ucode",
        (0x33, _, true) => "/lib/firmware/iwlwifi-Qu-b0-jf-b0-77.ucode",
        _ => return None,
    };
    Some(Carte { nom: if jf { "Wireless-AC 9000" } else { "AX201" }, firmware, integree: Some(horloge) })
}

/// Depuis la famille 8000, l'etape de la puce se lit dans les deux bits du bas ; les
/// registres et le firmware l'attendent dans les deux suivants.
pub fn revision(hw_rev: u32) -> u32 { hw_rev & 0xfff0 | (hw_rev & 3) << 2 }

/// Drapeaux et latence de `SOC_CONFIGURATION_CMD`. Le delai LTR va dans les bits 2 et 3, comme
/// le dit la structure du firmware (OpenBSD le masque sans le decaler, donc l'omet).
pub fn soc(integree: Option<Horloge>) -> (u32, u32) {
    const DISCRETE: u32 = 1;
    integree.map_or((DISCRETE, 0), |h| ((h.ltr & 3) << 2 | (h.faible_latence as u32) << 1, h.latence_us))
}
