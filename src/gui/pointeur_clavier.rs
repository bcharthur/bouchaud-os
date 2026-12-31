//! BOUCHAUD_POINTEUR_CLAVIER_V1 : conduire le pointeur au clavier.
//!
//! Tout ce que l'ecran montre se clique ; tout ce qui se clique se fait donc aussi
//! sans souris, dans le bureau comme dans une application qui n'a rien prevu.
//!
//! Ctrl+Alt et les fleches deplacent, de plus en plus vite tant qu'on les tient ;
//! Entree clique, et tient le bouton aussi longtemps qu'elle (glisser) ; avec Maj,
//! c'est le bouton droit ; Page haut et Page bas font defiler.
//!
//! PUR : le bureau envoie ces gestes au pilote de la souris. Teste par
//! `tools/gui/test_pointeur_clavier.rs`.

/// Les touches qui comptent ici.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Touche { Haut, Bas, Gauche, Droite, Clic, DefileHaut, DefileBas, Autre }

/// Un rapport de souris : boutons tenus, deplacement, crans de molette.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rapport { pub boutons: u8, pub dx: i8, pub dy: i8, pub molette: i8 }

/// Le premier pas vise juste ; tenue, une fleche traverse l'ecran en deux secondes.
const PAS: i32 = 4;
const PAS_MAX: i32 = 48;
/// Au-dela, ce n'est plus la meme pression.
const ELAN_MS: u64 = 150;

#[derive(Default)]
pub struct PointeurClavier { boutons: u8, elan: i32, dernier_ms: u64 }

impl PointeurClavier {
    pub const fn neuf() -> Self { Self { boutons: 0, elan: 0, dernier_ms: 0 } }

    /// `accord` : Ctrl et Alt tenus. `None` : cette touche n'est pas pour lui. Le
    /// relachement d'Entree rend le bouton meme si Ctrl ou Alt sont partis avant.
    pub fn touche(&mut self, t: Touche, appui: bool, accord: bool, maj: bool, maintenant_ms: u64) -> Option<Rapport> {
        if !appui {
            if t != Touche::Clic || self.boutons == 0 { return None; }
            self.boutons = 0;
            return Some(Rapport::default());
        }
        if !accord || t == Touche::Autre { return None; }
        let mut r = Rapport { boutons: self.boutons, ..Default::default() };
        match t {
            Touche::Clic => {
                // Une repetition ne change pas de bouton en route.
                if self.boutons == 0 { self.boutons = if maj { 2 } else { 1 }; }
                r.boutons = self.boutons;
            }
            Touche::DefileHaut => r.molette = 1,
            Touche::DefileBas => r.molette = -1,
            _ => {
                let tenue = self.elan != 0 && maintenant_ms.saturating_sub(self.dernier_ms) <= ELAN_MS;
                self.elan = if tenue { (self.elan + 3).min(PAS_MAX) } else { PAS };
                self.dernier_ms = maintenant_ms;
                let pas = self.elan as i8;
                match t { Touche::Haut => r.dy = -pas, Touche::Bas => r.dy = pas, Touche::Gauche => r.dx = -pas, _ => r.dx = pas }
            }
        }
        Some(r)
    }
}
