//! BOUCHAUD_USB_BRANCHEMENT_FIABLE_V1 : quand enumerer un port qui vient
//! d'etre branche, et quand recommencer.
//!
//! Deux regles qui manquaient, et qui faisaient perdre un recepteur sans fil
//! branche a chaud alors qu'il marchait quand il etait la au demarrage :
//!   * la norme USB laisse 100 ms a la connexion pour se stabiliser avant la
//!     reinitialisation du port ;
//!   * un appareil lent peut rater sa premiere enumeration : il faut
//!     recommencer, pas attendre que l'utilisateur le rebranche.
//!
//! Logique pure, sans registre ni horloge ; testee par
//! `tools/platform/test_hid.rs`.

/// Stabilisation de la connexion (USB 2.0, 7.1.7.3 : 100 ms au moins).
pub const ANTIREBOND_NS: u64 = 100_000_000;
/// Attente avant le deuxieme essai ; elle croit avec les essais suivants.
pub const RECUL_NS: u64 = 300_000_000;
/// Essais avant d'abandonner jusqu'au prochain debranchement.
pub const ESSAIS_MAX: u8 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    /// Revenir plus tard.
    Attendre,
    /// Reinitialiser le port et enumerer ; `reprise` apres un echec.
    Enumerer { reprise: bool },
    /// Trop d'echecs : ne plus rien tenter.
    Abandonner,
}

/// Ce qu'on retient d'un port entre deux scrutations.
#[derive(Clone, Copy, Debug)]
pub struct Port {
    vu_ns: u64,
    pas_avant_ns: u64,
    essais: u8,
}

impl Port {
    pub const VIERGE: Port = Port { vu_ns: 0, pas_avant_ns: 0, essais: 0 };

    /// Un appareil est present sur le port et n'est pas encore enumere.
    pub fn present(&mut self, maintenant_ns: u64) -> Decision {
        if self.essais >= ESSAIS_MAX {
            return Decision::Abandonner;
        }
        if self.vu_ns == 0 {
            self.vu_ns = maintenant_ns.max(1);
            self.pas_avant_ns = self.vu_ns.saturating_add(ANTIREBOND_NS);
        }
        if maintenant_ns < self.pas_avant_ns {
            return Decision::Attendre;
        }
        Decision::Enumerer { reprise: self.essais != 0 }
    }

    /// L'essai a echoue. Rend vrai s'il en reste.
    pub fn echec(&mut self, maintenant_ns: u64) -> bool {
        self.essais = self.essais.saturating_add(1);
        self.pas_avant_ns = maintenant_ns.saturating_add(RECUL_NS.saturating_mul(self.essais as u64));
        self.essais < ESSAIS_MAX
    }

    pub fn essais(&self) -> u8 {
        self.essais
    }

    /// Debranchement, ou enumeration reussie.
    pub fn oublie(&mut self) {
        *self = Self::VIERGE;
    }
}
