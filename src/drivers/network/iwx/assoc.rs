// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Connexion a un point d'acces (BOUCHAUD_IWX_ASSOC_V1) : contextes PHY et MAC, liaison, station,
//! protection de session, file d'emission de donnees, cles, et trames de gestion
//! (authentification, association). PUR : octets contre octets, teste sur l'hote.

extern crate alloc;
use alloc::vec::Vec;

use super::proto::CommandeOwned;
use super::scan::{LEGACY, LONG};

pub const MAC_CONF_GROUP: u8 = 3;
pub const DATA_PATH_GROUP: u8 = 5;

pub const PHY_CONTEXT_CMD: u8 = 0x08;
pub const ADD_STA_KEY: u8 = 0x17;
pub const ADD_STA: u8 = 0x18;
pub const REMOVE_STA: u8 = 0x19;
pub const TX_CMD: u8 = 0x1c;
pub const MAC_CONTEXT_CMD: u8 = 0x28;
pub const BINDING_CONTEXT_CMD: u8 = 0x2b;
pub const SESSION_PROTECTION_CMD: u8 = 0x05;
pub const SCD_QUEUE_CONFIG_CMD: u8 = 0x17;
pub const RLC_CONFIG_CMD: u8 = 0x08;

pub const ACTION_ADD: u32 = 1;
pub const ACTION_MODIFY: u32 = 2;
pub const ACTION_REMOVE: u32 = 3;

pub const STATION_ID: u8 = 0;
pub const ADD_STA_SUCCESS: u32 = 1;
pub const FIRST_TB_SIZE: usize = 20;
pub const QUEUE_DONNEES: u8 = 1; // `first_data_qid` = IWX_DQA_CMD_QUEUE + 1
pub const NB_TFD_DONNEES: usize = 256;

const FW_MAC_TYPE_BSS_STA: u32 = 5;
const MAC_FILTER_ACCEPT_GRP: u32 = 1 << 2;
const MAC_FILTER_IN_BEACON: u32 = 1 << 6;
const MAC_QOS_FLG_UPDATE_EDCA: u32 = 1;
const STA_LINK: u8 = 0;
const STA_FLG_FAT_MIMO_MSK: u32 = (3 << 26) | (3 << 28);
const KEY_CCM: u16 = 2;
const KEY_WEP_KEY_MAP: u16 = 1 << 3;
const KEY_MULTICAST: u16 = 1 << 14;
const SESSION_PROTECT_CONF_ASSOC: u32 = 0;

pub const TX_FLAGS_CMD_RATE: u32 = 1 << 0;
pub const TX_FLAGS_ENCRYPT_DIS: u32 = 1 << 1;
pub const TX_FLAGS_HIGH_PRI: u32 = 1 << 2;

pub fn id_et_couleur(id: u32, couleur: u32) -> u32 { id | (couleur << 8) }

fn commande(groupe: u8, opcode: u8, charge: Vec<u8>) -> CommandeOwned {
    CommandeOwned { groupe, opcode, version: 0, charge }
}

fn p32(c: &mut [u8], o: usize, v: u32) { c[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
fn p16(c: &mut [u8], o: usize, v: u16) { c[o..o + 2].copy_from_slice(&v.to_le_bytes()); }

/// `PHY_CONTEXT_CMD` v4 au format `iwx_phy_context_cmd_uhb` (32 octets) : le
/// firmware -77 de l'AX200 annonce ULTRA_HB_CHANNELS (canal sur 32 bits), pas
/// CDB (`lmac_id` toujours 0) et RLC_CONFIG v2 (les chaines de reception vont
/// dans `rlc_config`, le champ reste nul ici).
pub fn phy_ctxt(action: u32, canal: u8, bande_24: bool) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 32];
    p32(&mut c, 0, id_et_couleur(0, 0));
    p32(&mut c, 4, action);
    p32(&mut c, 8, canal as u32);
    c[12] = if bande_24 { 1 } else { 0 };
    // c[13] = largeur 20 MHz, c[14] = canal de controle POS_1_BELOW : nuls.
    commande(LONG, PHY_CONTEXT_CMD, c)
}

/// `RLC_CONFIG_CMD` v2 (`iwx_phy_send_rlc`) : les chaines de reception du
/// contexte PHY 0. A envoyer apres chaque ajout ou modification de celui-ci.
pub fn rlc_config(rx_valides: u8, chaines_statiques: u8, chaines_dynamiques: u8) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 32];
    let rx = ((rx_valides as u32) << 1) | ((chaines_statiques as u32) << 10) | ((chaines_dynamiques as u32) << 12);
    p32(&mut c, 4, rx); // c[0..4] : phy_id 0
    CommandeOwned { groupe: DATA_PATH_GROUP, opcode: RLC_CONFIG_CMD, version: 2, charge: c }
}

/// Contexte MAC station : `assoc` = false avant l'association (balises acceptees), true apres.
pub fn mac_ctxt(action: u32, mac: [u8; 6], bssid: [u8; 6], assoc: bool, aid: u16, intervalle_balise: u32, dtim: u32) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 148];
    // id_and_color, action
    p32(&mut c, 0, id_et_couleur(0, 0));
    p32(&mut c, 4, action);
    if action != ACTION_REMOVE {
        p32(&mut c, 8, FW_MAC_TYPE_BSS_STA);
        p32(&mut c, 12, 0); // TSF A
        c[16..22].copy_from_slice(&mac);
        c[24..30].copy_from_slice(&bssid);
        p32(&mut c, 32, 0x0f); // cck_rates : 1, 2, 5,5 et 11 Mb/s
        p32(&mut c, 36, 0x15); // ofdm_rates : 6, 12 et 24 Mb/s obligatoires
        p32(&mut c, 40, 0); // protection
        p32(&mut c, 44, 0); // preambule court
        p32(&mut c, 48, 0); // intervalle court
        let mut filtre = MAC_FILTER_ACCEPT_GRP;
        if !assoc || dtim == 0 {
            filtre |= MAC_FILTER_IN_BEACON;
        }
        p32(&mut c, 52, filtre);
        p32(&mut c, 56, MAC_QOS_FLG_UPDATE_EDCA);
        // EDCA par FIFO (BK, BE, VI, VO) : cw_min u16, cw_max u16, aifsn u8, fifos u8, txop u16.
        let edca: [(u16, u16, u8, u16); 4] = [(15, 1023, 7, 0), (15, 1023, 3, 0), (7, 15, 2, 94 * 32), (3, 7, 2, 47 * 32)];
        for (fifo, &(min, max, aifsn, txop)) in edca.iter().enumerate() {
            let o = 60 + fifo * 8;
            p16(&mut c, o, min);
            p16(&mut c, o + 2, max);
            c[o + 4] = aifsn;
            c[o + 5] = 1 << fifo;
            p16(&mut c, o + 6, txop);
        }
        // Donnees station : apres le 5e emplacement EDCA (60 + 5 * 8 = 100).
        let s = 100;
        p32(&mut c, s, assoc as u32);
        p32(&mut c, s + 16, intervalle_balise);
        p32(&mut c, s + 24, intervalle_balise * dtim.max(1));
        p32(&mut c, s + 32, 10); // listen_interval
        p32(&mut c, s + 36, aid as u32 & 0x3fff);
    }
    commande(LONG, MAC_CONTEXT_CMD, c)
}

/// Liaison contexte PHY <-> contexte MAC.
pub fn binding(action: u32) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 8 + 12 + 8];
    p32(&mut c, 0, id_et_couleur(0, 0));
    p32(&mut c, 4, action);
    p32(&mut c, 8, id_et_couleur(0, 0)); // macs[0]
    p32(&mut c, 12, 0xffff_ffff);
    p32(&mut c, 16, 0xffff_ffff);
    p32(&mut c, 20, id_et_couleur(0, 0)); // phy
    p32(&mut c, 24, 0); // lmac_id : un seul LMAC sans la capacite CDB
    commande(LONG, BINDING_CONTEXT_CMD, c)
}

/// Ajoute ou modifie la station (le point d'acces). Sans HT/VHT : debits historiques seulement.
pub fn add_sta(bssid: [u8; 6], modifie: bool) -> CommandeOwned {
    // iwx_add_sta_cmd = 48 octets.
    let mut c = alloc::vec![0u8; 48];
    c[0] = modifie as u8; // add_modify
    p32(&mut c, 4, id_et_couleur(0, 0)); // mac_id_n_color
    if !modifie {
        c[8..14].copy_from_slice(&bssid);
    }
    c[16] = STATION_ID; // sta_id
    p32(&mut c, 20, 0); // station_flags
    p32(&mut c, 24, STA_FLG_FAT_MIMO_MSK); // station_flags_msk
    c[35] = STA_LINK; // station_type
    commande(LONG, ADD_STA, c)
}

pub fn rm_sta() -> CommandeOwned {
    let mut c = alloc::vec![0u8; 8];
    c[0] = STATION_ID;
    commande(LONG, REMOVE_STA, c)
}

/// Protection de session pendant l'association : le firmware reste sur le canal `duree_tu` unites.
pub fn session_protection(duree_tu: u32) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 24];
    p32(&mut c, 0, id_et_couleur(0, 0));
    p32(&mut c, 4, ACTION_ADD);
    p32(&mut c, 8, SESSION_PROTECT_CONF_ASSOC);
    p32(&mut c, 12, duree_tu);
    commande(MAC_CONF_GROUP, SESSION_PROTECTION_CMD, c)
}

/// Active une file d'emission de donnees (`SCD_QUEUE_CONFIG_CMD` v3, ajout).
pub fn scd_queue_add(sta_mask: u32, tid: u8, tfdq_phys: u64, bc_phys: u64, cb_size: u32) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 36];
    p32(&mut c, 0, 0); // SCD_QUEUE_ADD
    p32(&mut c, 4, sta_mask);
    c[8] = tid;
    p32(&mut c, 12, 0); // flags
    p32(&mut c, 16, cb_size);
    c[20..28].copy_from_slice(&bc_phys.to_le_bytes());
    c[28..36].copy_from_slice(&tfdq_phys.to_le_bytes());
    commande(DATA_PATH_GROUP, SCD_QUEUE_CONFIG_CMD, c)
}

/// Installe une cle CCMP : pairwise (`groupe` faux, offset 0) ou de groupe (offset 1, multicast).
pub fn add_sta_key(cle: &[u8; 16], index: u8, groupe: bool, tsc: u64) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 2 + 2 + 32 + 16 + 24];
    c[0] = STATION_ID;
    c[1] = if groupe { 1 } else { 0 };
    let mut flags = KEY_CCM | KEY_WEP_KEY_MAP | (((index as u16) & 3) << 8);
    if groupe {
        flags |= KEY_MULTICAST;
    }
    p16(&mut c, 2, flags);
    c[4..20].copy_from_slice(cle);
    c[52 + 16..52 + 24].copy_from_slice(&tsc.to_le_bytes());
    commande(LONG, ADD_STA_KEY, c)
}

/// `rate_n_flags` d'une trame de gestion : debit historique le plus bas, antenne A.
/// `v2` : format de debit de la version 2 (`TX_CMD` notification > 6).
pub fn debit_gestion(bande_24: bool, v2: bool) -> u32 {
    const ANT_A: u32 = 1 << 14;
    if bande_24 {
        // 1 Mb/s CCK : indice 0 (v2) ou PLCP 10 avec le bit CCK de la v1.
        if v2 { ANT_A } else { ANT_A | (1 << 9) | 10 }
    } else {
        // 6 Mb/s OFDM : indice 0 dans l'ensemble 11a (v2) ou PLCP 13.
        if v2 { ANT_A | (1 << 8) } else { ANT_A | 13 }
    }
}

/// Commande d'emission `iwx_tx_cmd_gen2` + en-tete 802.11 (AX200 : gen2), precedee de l'en-tete de commande (4 octets).
/// Rend (octets du premier TB et du second regroupes dans `emplacement`, longueur du premier segment total,
/// nombre d'octets de remplissage). L'appelant pose les TB du TFD.
pub struct CommandeTx {
    /// En-tete de commande (4) + tx_cmd_gen2 (28 avant l'en-tete 802.11) + en-tete 802.11 + remplissage.
    pub octets: Vec<u8>,
    /// Octets de la zone « en-tete » : tous les octets de `octets` au-dela des `FIRST_TB_SIZE` premiers forment le TB 1.
    pub longueur_tb1: usize,
}

const TX_CMD_GEN2_FIXE: usize = 20; // len, offload, flags, dram_info (8), rate_n_flags

pub fn commande_tx(idx: u8, qid: u8, trame_80211: &[u8], longueur_entete: usize, flags: u32, rate_n_flags: u32) -> CommandeTx {
    let total = trame_80211.len();
    let pad = if longueur_entete & 3 != 0 { 4 - (longueur_entete & 3) } else { 0 };
    let mut offload: u16 = (((longueur_entete / 2) & 0x1f) as u16) << 8;
    if pad != 0 {
        offload |= 1 << 13;
    }
    let mut o = Vec::with_capacity(4 + TX_CMD_GEN2_FIXE + longueur_entete + pad);
    o.extend_from_slice(&[TX_CMD, 0, idx, qid]);
    o.extend_from_slice(&(total as u16).to_le_bytes());
    o.extend_from_slice(&offload.to_le_bytes());
    o.extend_from_slice(&flags.to_le_bytes());
    o.extend_from_slice(&[0u8; 8]); // dram_info
    o.extend_from_slice(&rate_n_flags.to_le_bytes());
    o.extend_from_slice(&trame_80211[..longueur_entete]);
    o.extend_from_slice(&alloc::vec![0u8; pad]);
    let l1 = o.len().saturating_sub(FIRST_TB_SIZE);
    CommandeTx { octets: o, longueur_tb1: l1 }
}

/// Entree de la table du nombre d'octets (AX200 : en mots de 4 octets, copies de 64 octets en poids fort).
pub fn entree_bc(octets_trame: usize, nb_tb: usize) -> u16 {
    let rempli = 2 + nb_tb * 10;
    let chunks = (rempli + 63) / 64 - 1;
    (((octets_trame + 3) / 4) as u16 & 0x0fff) | ((chunks as u16) << 12)
}

// ── Trames de gestion ─────────────────────────────────────────────────────

fn entete_gestion(sous_type: u8, dest: [u8; 6], src: [u8; 6], bssid: [u8; 6]) -> Vec<u8> {
    let mut t = alloc::vec![sous_type << 4, 0, 0, 0];
    t.extend_from_slice(&dest);
    t.extend_from_slice(&src);
    t.extend_from_slice(&bssid);
    t.extend_from_slice(&[0, 0]);
    t
}

/// Authentification en systeme ouvert (algorithme 0), sequence 1.
pub fn trame_auth(sta: [u8; 6], bssid: [u8; 6]) -> Vec<u8> {
    let mut t = entete_gestion(0x0b, bssid, sta, bssid);
    t.extend_from_slice(&[0, 0, 1, 0, 0, 0]);
    t
}

/// Debits annonces dans la requete d'association (2,4 GHz : CCK+OFDM ; 5 GHz : OFDM).
fn ie_debits(bande_24: bool) -> Vec<u8> {
    let mut v = Vec::new();
    if bande_24 {
        v.extend_from_slice(&[1, 8, 0x82, 0x84, 0x8b, 0x96, 0x0c, 0x12, 0x18, 0x24]);
        v.extend_from_slice(&[50, 4, 0x30, 0x48, 0x60, 0x6c]);
    } else {
        v.extend_from_slice(&[1, 8, 0x8c, 0x12, 0x98, 0x24, 0xb0, 0x48, 0x60, 0x6c]);
    }
    v
}

/// Requete d'association : capacites ESS, intervalle d'ecoute 10, SSID, debits, IE RSN eventuel.
pub fn trame_assoc_req(sta: [u8; 6], bssid: [u8; 6], ssid: &[u8], bande_24: bool, rsn: &[u8]) -> Vec<u8> {
    let mut t = entete_gestion(0x00, bssid, sta, bssid);
    t.extend_from_slice(&0x0431u16.to_le_bytes()); // ESS | privacy | preambule court | spectrum mgmt
    t.extend_from_slice(&10u16.to_le_bytes());
    t.push(0);
    t.push(ssid.len() as u8);
    t.extend_from_slice(ssid);
    t.extend_from_slice(&ie_debits(bande_24));
    t.extend_from_slice(rsn);
    t
}

pub fn trame_deauth(sta: [u8; 6], bssid: [u8; 6], raison: u16) -> Vec<u8> {
    let mut t = entete_gestion(0x0c, bssid, sta, bssid);
    t.extend_from_slice(&raison.to_le_bytes());
    t
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum RepAuth { Acceptee, Refusee(u16), Autre }

/// Reponse d'authentification (sous-type 11) : sequence 2, statut 0 = acceptee.
pub fn decode_auth(t: &[u8], bssid: [u8; 6]) -> RepAuth {
    if t.len() < 30 || t[0] != 0xb0 || t[16..22] != bssid {
        return RepAuth::Autre;
    }
    if u16::from_le_bytes([t[24], t[25]]) != 0 || u16::from_le_bytes([t[26], t[27]]) != 2 {
        return RepAuth::Autre;
    }
    match u16::from_le_bytes([t[28], t[29]]) {
        0 => RepAuth::Acceptee,
        s => RepAuth::Refusee(s),
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum RepAssoc { Acceptee { aid: u16 }, Refusee(u16), Autre }

/// Reponse d'association (sous-type 1) : statut puis identifiant d'association (14 bits).
pub fn decode_assoc_resp(t: &[u8], bssid: [u8; 6]) -> RepAssoc {
    if t.len() < 30 || t[0] != 0x10 || t[16..22] != bssid {
        return RepAssoc::Autre;
    }
    match u16::from_le_bytes([t[26], t[27]]) {
        0 if t.len() >= 30 => RepAssoc::Acceptee { aid: u16::from_le_bytes([t[28], t[29]]) & 0x3fff },
        0 => RepAssoc::Autre,
        s => RepAssoc::Refusee(s),
    }
}

/// Trame de donnees (vers le DS) a partir d'une trame Ethernet : en-tete 802.11 de 24 octets + LLC/SNAP.
pub fn eth_vers_80211(eth: &[u8], bssid: [u8; 6], sta: [u8; 6], protegee: bool) -> Option<Vec<u8>> {
    if eth.len() < 14 {
        return None;
    }
    let mut t = alloc::vec![0x08, 0x01 | if protegee { 0x40 } else { 0 }, 0, 0];
    t.extend_from_slice(&bssid);
    t.extend_from_slice(&sta);
    t.extend_from_slice(&eth[0..6]); // destination
    t.extend_from_slice(&[0, 0]);
    t.extend_from_slice(&[0xaa, 0xaa, 0x03, 0, 0, 0]);
    t.extend_from_slice(&eth[12..14]); // type Ethernet
    t.extend_from_slice(&eth[14..]);
    Some(t)
}

/// Trame de donnees recue (depuis le DS, deja dechiffree par le firmware) -> trame Ethernet.
pub fn trame_80211_vers_eth(t: &[u8]) -> Option<Vec<u8>> {
    if t.len() < 24 + 8 || t[0] & 0x0c != 0x08 {
        return None;
    }
    let qos = t[0] & 0x80 != 0;
    let mut hl = 24;
    if t[1] & 3 == 3 { hl += 6; }
    if qos { hl += 2; }
    let (da, sa) = match t[1] & 3 {
        2 => (&t[4..10], &t[16..22]), // depuis le DS : addr1 = destination, addr3 = source
        0 => (&t[4..10], &t[10..16]),
        _ => return None,
    };
    if t.len() < hl + 8 || t[hl..hl + 6] != [0xaa, 0xaa, 0x03, 0, 0, 0] {
        return None;
    }
    let mut e = Vec::with_capacity(t.len());
    e.extend_from_slice(da);
    e.extend_from_slice(sa);
    e.extend_from_slice(&t[hl + 6..hl + 8]);
    e.extend_from_slice(&t[hl + 8..]);
    Some(e)
}
