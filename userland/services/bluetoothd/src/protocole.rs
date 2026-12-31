// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_BLUETOOTHD_V1 -- ce que le noyau et `bluetoothd` se disent, par deux
//! tubes. PUR, le meme fichier des deux cotes.
//!
//! Les messages : `commun/messages.rs`. Le noyau garde l'USB, les entrees, le son et les secrets ; le service lit tout ce
//! qui vient des ondes et ne peut que demander.

/// Du noyau vers le service.
pub mod vers {
    /// Identite USB du controleur (quatre octets).
    pub const DEMARRE: u8 = 1;
    pub const ETEINT: u8 = 2;
    pub const CHERCHE: u8 = 3;
    /// Type d'adresse, adresse, seize octets de hasard, puis le secret retenu.
    pub const CONNECTE: u8 = 4;
    pub const ARRETE: u8 = 5;
    /// Un transfert USB : point (9 : evenements, 10 : donnees), taille de paquet, octets.
    pub const RECU: u8 = 6;
    /// Le temps passe, toutes les `TIC_MS`.
    pub const TIC: u8 = 7;
    pub const PCM: u8 = 8;
    pub const FIRMWARE: u8 = 9;
    /// Un octet : le fichier est la et complet.
    pub const FIRMWARE_FIN: u8 = 10;
    pub const ENVOI_RATE: u8 = 11;
    pub const SANS_SON: u8 = 12;
}

/// Du service vers le noyau.
pub mod de {
    pub const COMMANDE: u8 = 1;
    pub const ACL: u8 = 2;
    pub const JOURNAL: u8 = 3;
    /// Etape atteinte, puis une remarque.
    pub const ETAT: u8 = 4;
    /// Un octet : reussi ; puis ce qu'il faut en dire. Finit l'ordre.
    pub const RESULTAT: u8 = 5;
    /// 0 clavier, 1 souris ; puis le rapport HID.
    pub const RAPPORT: u8 = 6;
    pub const ACTIF: u8 = 7;
    pub const SECRET: u8 = 8;
    pub const DEMANDE_FIRMWARE: u8 = 9;
    /// Trames SBC par paquet.
    pub const SON: u8 = 10;
}

pub const TIC_MS: u64 = 20;
/// Une trame SBC code autant d'echantillons par voie.
pub const TRAMES_SBC: usize = 128;
pub const SECRET_MAX: usize = 128;
