//! BOUCHAUD_REPETITION_CLAVIER_V1 : la repetition d'une touche maintenue.
//!
//! Un clavier PS/2 repete de lui-meme ; un clavier USB ou Bluetooth ne dit que
//! « ces touches sont enfoncees », une fois. C'est donc au systeme de repeter :
//! sans cela, maintenir Retour arriere efface un seul caractere.
//!
//! Logique pure, sans horloge ni materiel : l'appelant donne l'instant. Testee
//! par `tools/gui/test_clavier.rs`.

/// Attente avant la premiere repetition.
pub const DELAI_NS: u64 = 500_000_000;
/// Ecart entre deux repetitions (environ 30 par seconde).
pub const PERIODE_NS: u64 = 33_000_000;

/// La touche en cours de repetition, s'il y en a une.
pub struct Repetition {
    /// (scancode du jeu 1, prefixe 0xE0)
    touche: Option<(u8, bool)>,
    /// Un service hors du noyau l'a dite enfoncee : ses repetitions ne valent pas mieux.
    d_un_service: bool,
    echeance_ns: u64,
    pub delai_ns: u64,
    pub periode_ns: u64,
}

/// Modificateurs et verrous : les maintenir ne repete rien.
fn se_repete(code: u8, etendu: bool) -> bool {
    !matches!(
        (code, etendu),
        (0x1d, _) | (0x38, _) | (0x2a, false) | (0x36, false) | (0x5b, true) | (0x5c, true)
            | (0x3a, false) | (0x45, false) | (0x46, false)
    )
}

impl Repetition {
    pub const fn neuve() -> Self {
        Self { touche: None, d_un_service: false, echeance_ns: 0, delai_ns: DELAI_NS, periode_ns: PERIODE_NS }
    }

    /// Une transition venue d'un clavier qui ne repete pas lui-meme. La
    /// derniere touche enfoncee est celle qui se repete ; la relacher arrete
    /// tout de suite.
    pub fn note(&mut self, code: u8, etendu: bool, appui: bool, d_un_service: bool, maintenant_ns: u64) {
        if !se_repete(code, etendu) {
            return;
        }
        if appui {
            self.touche = Some((code, etendu));
            self.d_un_service = d_un_service;
            self.echeance_ns = maintenant_ns.saturating_add(self.delai_ns);
        } else if self.touche == Some((code, etendu)) {
            self.touche = None;
        }
    }

    /// La touche a rejouer maintenant, et si elle vient d'un service. Un appel en retard ne produit qu'UNE
    /// repetition : rattraper ferait une rafale apres chaque blocage.
    pub fn tic(&mut self, maintenant_ns: u64) -> Option<(u8, bool, bool)> {
        let (code, etendu) = self.touche?;
        if maintenant_ns < self.echeance_ns {
            return None;
        }
        self.echeance_ns = maintenant_ns.saturating_add(self.periode_ns);
        Some((code, etendu, self.d_un_service))
    }
}
