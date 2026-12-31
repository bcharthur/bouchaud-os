//! Ce qu'un geste a change dans les reglages, pour l'historique.

use alloc::string::String;
use bouchaud_agent_core::historique as h;
use crate::gui::atelier::reglages;
use crate::kernel::historique::note;

/// Les reglages que la personne touche, releves avant et apres un geste.
pub struct Reglages { volume: u8, muet: bool, luminosite: u8, choix: String }

impl Reglages {
    pub fn releve() -> Self {
        use crate::drivers::ac97;
        Self { volume: ac97::volume(), muet: ac97::muet(), luminosite: reglages::luminosite(), choix: reglages::personnalisation() }
    }

    /// Note ce qui a change depuis ; `ou` dit d'ou vient le geste.
    pub fn note(self, ou: &str) {
        let neuf = Self::releve();
        if neuf.volume != self.volume {
            // Regler le volume retablit le son : les deux reviennent ensemble.
            let (dit, muet) = if self.muet && !neuf.muet { (", son rétabli", "&muet=1") } else { ("", "") };
            note(&alloc::format!("Volume : {} → {} %{dit}", self.volume, neuf.volume), ou, "volume", &alloc::format!("volume={}{muet}", self.volume));
        } else if neuf.muet != self.muet {
            note(if neuf.muet { "Son coupé" } else { "Son rétabli" }, ou, "muet", &alloc::format!("muet={}", self.muet as u8));
        }
        if neuf.luminosite != self.luminosite {
            note(&alloc::format!("Luminosité : {} → {} %", self.luminosite, neuf.luminosite), ou, "luminosite", &alloc::format!("luminosite={}", self.luminosite));
        }
        for (cle, avant, apres) in h::differences(&self.choix, &neuf.choix) {
            let Some(quoi) = h::dit_choix(cle, avant, apres) else { continue };
            note(&quoi, ou, &alloc::format!("perso.{cle}"), &alloc::format!("perso:{cle}={avant}"));
        }
    }
}
