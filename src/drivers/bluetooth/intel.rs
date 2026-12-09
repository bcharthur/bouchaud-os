//! Firmware Bluetooth Intel (« .sfi ») de l'AX200 : decoupage en commandes HCI
//! constructeur « secure send » (BOUCHAUD_BT_INTEL_V1). PUR.
//!
//! Format (verifie sur le vrai `ibt-20-1-3.sfi`, 801 224 octets) : un en-tete de
//! 644 octets -- CSS 128, cle publique 256 + exposant 4, signature 256 -- puis
//! une suite EXACTE de commandes HCI (3234 dans ce fichier, dont une seule
//! `0xFC0E` portant le parametre de demarrage). Chaque morceau part dans une
//! commande `0xFC09` (« secure send ») : octet de type puis au plus 252 octets.
//! Le protocole decrit ici est celui du controleur ; le code de reference du
//! noyau Linux (`btintel`, GPL-2.0) n'est PAS repris, seul le format observe
//! sur le fichier et la sequence documentee le sont.
//!
//! NIVEAU : HOST (le fichier reel est decoupe et recompose sans reste). Le
//! telechargement sur un controleur reel n'a jamais ete execute.

extern crate alloc;
use alloc::vec::Vec;

use super::hci::commande;

pub const OP_SECURE_SEND: u16 = 0xFC09;
pub const OP_RESET_INTEL: u16 = 0xFC01;
pub const OP_PARAM_DEMARRAGE: u16 = 0xFC0E;
pub const TAILLE_ENTETE: usize = 644;
pub const MORCEAU_MAX: usize = 252;

pub const TYPE_CSS: u8 = 0x00;
pub const TYPE_DONNEES: u8 = 0x01;
pub const TYPE_SIGNATURE: u8 = 0x02;
pub const TYPE_CLE_PUBLIQUE: u8 = 0x03;

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurSfi {
    Court,
    /// Une commande deborde du fichier.
    Troncature { decalage: usize },
    /// Pas de commande de parametre de demarrage.
    SansDemarrage,
}

pub struct Sfi {
    pub octets: Vec<u8>,
    pub param_demarrage: u32,
    pub nb_commandes: usize,
}

impl Sfi {
    pub fn analyse(octets: Vec<u8>) -> Result<Sfi, ErreurSfi> {
        if octets.len() < TAILLE_ENTETE + 3 {
            return Err(ErreurSfi::Court);
        }
        let (mut o, mut n, mut demarrage) = (TAILLE_ENTETE, 0usize, None);
        while o < octets.len() {
            if o + 3 > octets.len() {
                return Err(ErreurSfi::Troncature { decalage: o });
            }
            let op = u16::from_le_bytes([octets[o], octets[o + 1]]);
            let pl = octets[o + 2] as usize;
            if o + 3 + pl > octets.len() {
                return Err(ErreurSfi::Troncature { decalage: o });
            }
            if op == OP_PARAM_DEMARRAGE && pl >= 4 {
                demarrage = Some(u32::from_le_bytes([octets[o + 3], octets[o + 4], octets[o + 5], octets[o + 6]]));
            }
            o += 3 + pl;
            n += 1;
        }
        Ok(Sfi { param_demarrage: demarrage.ok_or(ErreurSfi::SansDemarrage)?, nb_commandes: n, octets })
    }

    /// Les commandes HCI « secure send » a envoyer, dans l'ordre : CSS, cle
    /// publique, signature, puis les donnees regroupees par commandes entieres
    /// dont la longueur totale est multiple de 4, chacune coupee en morceaux de
    /// 252 octets.
    pub fn commandes_secure_send(&self) -> Vec<Vec<u8>> {
        let mut sortie = Vec::new();
        let mut envoie = |typ: u8, donnees: &[u8]| {
            for morceau in donnees.chunks(MORCEAU_MAX) {
                let mut p = Vec::with_capacity(1 + morceau.len());
                p.push(typ);
                p.extend_from_slice(morceau);
                sortie.push(commande(OP_SECURE_SEND, &p));
            }
        };
        let o = &self.octets;
        envoie(TYPE_CSS, &o[0..128]);
        envoie(TYPE_CLE_PUBLIQUE, &o[128..384]);
        envoie(TYPE_SIGNATURE, &o[388..644]);
        let (mut debut, mut frag) = (TAILLE_ENTETE, 0usize);
        while debut + frag < o.len() {
            let pl = o[debut + frag + 2] as usize;
            frag += 3 + pl;
            if frag % 4 == 0 {
                envoie(TYPE_DONNEES, &o[debut..debut + frag]);
                debut += frag;
                frag = 0;
            }
        }
        if frag > 0 {
            // Reste non aligne : envoye tel quel (le controleur tranche).
            envoie(TYPE_DONNEES, &o[debut..debut + frag]);
        }
        sortie
    }

    /// Reset vers le firmware telecharge : type 0, correctifs actives, DDC non
    /// recharge, option de demarrage 1, adresse de demarrage.
    pub fn commande_demarrage(&self) -> Vec<u8> {
        let mut p = alloc::vec![0x00, 0x01, 0x00, 0x01];
        p.extend_from_slice(&self.param_demarrage.to_le_bytes());
        commande(OP_RESET_INTEL, &p)
    }
}

/// Mode du controleur, d'apres la reponse TLV a `0xFC05` (type 0x1C : 1 = boot loader,
/// 3 = firmware operationnel).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Mode { BootLoader, Operationnel, Inconnu(u8) }

pub const OP_LIRE_VERSION_INTEL: u16 = 0xFC05;
pub const TLV_TYPE_IMAGE: u8 = 0x1C;

/// Parcourt les TLV (type u8, longueur u8, valeur) apres l'octet de statut deja retire.
pub fn mode_depuis_version_tlv(retour: &[u8]) -> Option<Mode> {
    let (mut i, mut mode) = (0usize, None);
    while i + 2 <= retour.len() {
        let (t, l) = (retour[i], retour[i + 1] as usize);
        if i + 2 + l > retour.len() { break; }
        if t == TLV_TYPE_IMAGE && l >= 1 {
            mode = Some(match retour[i + 2] { 1 => Mode::BootLoader, 3 => Mode::Operationnel, o => Mode::Inconnu(o) });
        }
        i += 2 + l;
    }
    mode
}

pub const CHEMIN_SFI: &str = "/lib/firmware/intel/ibt-20-1-3.sfi";
