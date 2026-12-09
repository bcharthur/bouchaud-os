// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Commandes de la sequence d'initialisation et notifications du firmware
//! (BOUCHAUD_IWX_PROTO_V1). PUR : encode les charges des commandes et decode
//! `ALIVE` / `INIT_COMPLETE`. Adapte de `iwx_run_init_mvm_ucode()`,
//! `iwx_send_phy_cfg_cmd()`, `iwx_send_tx_ant_cfg()`, `iwx_send_dqa_cmd()` et
//! du traitement de `IWX_ALIVE` (`iwx_rx_pkt`) d'OpenBSD.
//!
//! Sequence AX200 (famille 22000) : image unifiee chargee une premiere fois pour
//! lire la NVM (`INIT_EXTENDED_CFG` puis `NVM_ACCESS_COMPLETE`, attente de
//! `INIT_COMPLETE`), puis arret et rechargement ; ensuite `TX_ANT_CFG`,
//! `PHY_CONFIGURATION`, `DQA_ENABLE`.

extern crate alloc;
use alloc::vec::Vec;

use super::cmd::Commande;
use super::fw::Calibration;
use super::regs::*;

/// Une commande prete a etre envoyee (charge possedee).
pub struct CommandeOwned {
    pub groupe: u8,
    pub opcode: u8,
    pub version: u8,
    pub charge: Vec<u8>,
}

impl CommandeOwned {
    pub fn vue(&self) -> Commande<'_> {
        Commande { groupe: self.groupe, opcode: self.opcode, version: self.version, charge: &self.charge }
    }
}

fn u32le(v: u32) -> [u8; 4] { v.to_le_bytes() }

/// `INIT_EXTENDED_CFG_CMD` (groupe SYSTEM) : annonce des acces NVM.
pub fn init_extended_cfg() -> CommandeOwned {
    CommandeOwned { groupe: SYSTEM_GROUP as u8, opcode: INIT_EXTENDED_CFG_CMD as u8, version: 0, charge: u32le(INIT_NVM).to_vec() }
}

/// `NVM_ACCESS_COMPLETE` (groupe REGULATORY_AND_NVM) : plus d'acces NVM.
pub fn nvm_access_complete() -> CommandeOwned {
    CommandeOwned { groupe: REGULATORY_AND_NVM_GROUP as u8, opcode: NVM_ACCESS_COMPLETE as u8, version: 0, charge: u32le(0).to_vec() }
}

/// `PHY_CONFIGURATION_CMD` (groupe 0 -> LONG_GROUP) : configuration radio du firmware.
pub fn phy_config(phy_cfg: u32, calib: Calibration) -> CommandeOwned {
    let mut c = Vec::with_capacity(12);
    c.extend_from_slice(&u32le(phy_cfg));
    c.extend_from_slice(&u32le(calib.event_trigger));
    c.extend_from_slice(&u32le(calib.flow_trigger));
    CommandeOwned { groupe: 0, opcode: PHY_CONFIGURATION_CMD as u8, version: 0, charge: c }
}

/// `TX_ANT_CONFIGURATION_CMD` : antennes d'emission valides (masque).
pub fn tx_ant_cfg(valides: u8) -> CommandeOwned {
    CommandeOwned { groupe: 0, opcode: TX_ANT_CONFIGURATION_CMD as u8, version: 0, charge: u32le(valides as u32).to_vec() }
}

/// `DQA_ENABLE_CMD` (groupe DATA_PATH) : file des commandes.
pub fn dqa_enable() -> CommandeOwned {
    CommandeOwned { groupe: DATA_PATH_GROUP as u8, opcode: DQA_ENABLE_CMD as u8, version: 0, charge: u32le(DQA_CMD_QUEUE).to_vec() }
}

/// Resultat de `ALIVE` : le firmware tourne-t-il, et ou est sa table d'erreurs.
#[derive(Debug, PartialEq, Eq)]
pub struct Alive {
    pub ok: bool,
    pub flags: u16,
    /// Adresse SRAM de la table d'erreurs LMAC 0 (pour un diagnostic apres panne).
    pub table_erreurs_lmac: Option<u32>,
}

/// `ALIVE` : statut (u16 = `ALIVE_STATUS_OK`), drapeaux (u16), puis `lmac_data[0]`
/// (`iwx_lmac_alive` : 2 u32 de version, 4 octets de type, horodatage u32, puis
/// `dbg_ptrs` dont le premier mot est la table d'erreurs).
pub fn decode_alive(charge: &[u8]) -> Option<Alive> {
    if charge.len() < 4 {
        return None;
    }
    let statut = u16::from_le_bytes([charge[0], charge[1]]) as u32;
    let flags = u16::from_le_bytes([charge[2], charge[3]]);
    let table = if charge.len() >= 24 {
        Some(u32::from_le_bytes([charge[20], charge[21], charge[22], charge[23]]) & !super::fw::ADDR_CACHE_CONTROL)
    } else {
        None
    };
    Some(Alive { ok: statut == ALIVE_STATUS_OK, flags, table_erreurs_lmac: table })
}

/// Etapes de la sequence d'initialisation, pour le diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Arret,
    Chargement,
    InitEnvoyee,
    NvmALire,
    ConfigEnvoyee,
    Pret,
}

/// Machine d'etats de l'initialisation (`iwx_run_init_mvm_ucode` puis
/// `iwx_init_hw`) : consomme les notifications et dit quoi faire ensuite. Pour
/// la lecture de la NVM (au branchement), la sequence s'arrete a `NvmALire` ;
/// pour la mise en route, elle enchaine les commandes de configuration sur la
/// MEME image (l'AX200 charge une image unifiee).
pub struct Sequence {
    pub phase: Phase,
    lire_nvm: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Rien,
    /// Envoyer ce nombre de commandes preparees par l'appelant, dans l'ordre.
    Envoyer(usize),
    /// La NVM est lisible : l'appelant la lit (NVM_ACCESS_CMD), puis arrete la carte.
    LireNvm,
    Echec(&'static str),
}

/// Nombre de commandes de configuration minimales envoyees apres INIT_COMPLETE :
/// TX_ANT, PHY_CONFIG, DQA_ENABLE.
pub const NB_CONFIG: usize = 3;

impl Sequence {
    pub fn new(lire_nvm: bool) -> Self { Sequence { phase: Phase::Arret, lire_nvm } }

    pub fn demarre(&mut self) { self.phase = Phase::Chargement; }

    /// Notification `ALIVE`.
    pub fn alive(&mut self, a: &Alive) -> Action {
        if !a.ok {
            return Action::Echec("ALIVE : statut d'erreur du firmware");
        }
        if self.phase != Phase::Chargement {
            return Action::Echec("ALIVE inattendu");
        }
        self.phase = Phase::InitEnvoyee;
        Action::Envoyer(2) // INIT_EXTENDED_CFG puis NVM_ACCESS_COMPLETE
    }

    /// Notification `INIT_COMPLETE_NOTIF`.
    pub fn init_complete(&mut self) -> Action {
        if self.phase != Phase::InitEnvoyee {
            return Action::Echec("INIT_COMPLETE hors sequence");
        }
        if self.lire_nvm {
            self.phase = Phase::NvmALire;
            Action::LireNvm
        } else {
            self.phase = Phase::ConfigEnvoyee;
            Action::Envoyer(NB_CONFIG)
        }
    }

    /// Les commandes de configuration ont ete acceptees.
    pub fn config_acceptee(&mut self) -> Action {
        if self.phase == Phase::ConfigEnvoyee { self.phase = Phase::Pret; Action::Rien } else { Action::Echec("config hors sequence") }
    }
}
