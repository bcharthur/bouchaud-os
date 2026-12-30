//! Les reglages que les applications et le clavier demandent au bureau.
//!
//! Les widgets et les Reglages (anneau 3) les envoient par un titre
//! « visuels:cle=valeur » ; le bureau les applique (`applique_reglage`).

use alloc::vec::Vec;

use crate::kernel::sync::SpinLock;

/// Un reglage a appliquer.
pub enum Reglage {
    Volume(u8),
    Muet(bool),
    /// Le noeud de la prise ; aucun : celle qui convient le mieux.
    Sortie(Option<u8>),
    Luminosite(u8),
    Sombre(bool),
    /// Une action de `radio_pilotage` : allumer ou chercher, rien d'autre.
    Radio(u8),
    /// « cle=valeur » de l'application Personnalisation.
    Personnalise(alloc::string::String),
    /// Elle ouvre les fonds d'ecran.
    Fonds,
    /// Ouvre le panneau du Wi-Fi, ou du Bluetooth.
    Panneau { bluetooth: bool },
    /// L'ecran du mot de passe et du chiffrement, que tient le bureau.
    Protege(crate::gui::verrou::protege::Demande),
}

/// Les reglages demandes au clavier (`apparence`, `luminosite`) : le bureau les
/// applique.
static DEMANDES: SpinLock<Vec<Reglage>> = SpinLock::new(Vec::new());

pub fn demande_reglage(r: Reglage) {
    DEMANDES.lock().push(r);
    crate::kernel::sync::reveil::INTERFACE.signale(crate::kernel::sync::reveil::Source::Explicite);
}

pub fn prends_reglages() -> Vec<Reglage> { core::mem::take(&mut *DEMANDES.lock()) }

/// « perso:cle=valeur », envoye par l'application Personnalisation, et par elle
/// seule.
pub fn lit_personnalisation(titre: &str) -> Option<Reglage> {
    match titre.strip_prefix("perso:")? {
        "fonds" => Some(Reglage::Fonds),
        d => Some(Reglage::Personnalise(d.into())),
    }
}

/// « visuels:cle=valeur », envoye par les widgets ou par les Reglages dans un
/// message de titre. La valeur va de 0 a 100.
pub fn lit_reglage(titre: &str) -> Option<Reglage> {
    let (cle, valeur) = titre.strip_prefix("visuels:")?.split_once('=')?;
    let v = valeur.parse::<u8>().unwrap_or(0).min(100);
    match cle {
        "volume" => Some(Reglage::Volume(v)),
        "luminosite" => Some(Reglage::Luminosite(20 + (v as u32 * 80 / 100) as u8)),
        "sombre" => Some(Reglage::Sombre(v != 0)),
        "muet" => Some(Reglage::Muet(v != 0)),
        // Jamais ramene a cent : ce serait une autre prise.
        "sortie" => valeur.parse::<u8>().ok().map(|n| Reglage::Sortie((n != 0).then_some(n))),
        "wifi" => Some(Reglage::Radio(if v != 0 { 15 } else { 16 })),
        "bluetooth" => Some(Reglage::Radio(if v != 0 { 6 } else { 17 })),
        "panneau" => Some(Reglage::Panneau { bluetooth: v != 0 }),
        "protege" => {
            use crate::gui::verrou::protege::Demande;
            [Demande::MotDePasse, Demande::Chiffrer, Demande::Retirer].get(v as usize).map(|&d| Reglage::Protege(d))
        }
        "radio" if matches!(v, 1 | 3 | 6 | 7) => Some(Reglage::Radio(v)),
        _ => None,
    }
}
