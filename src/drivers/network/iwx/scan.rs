// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Configuration du firmware apres INIT et scan UMAC (BOUCHAUD_IWX_SCAN_V1) : commandes
//! `BT_CONFIG`, `SOC_CONFIGURATION_CMD`, `POWER_TABLE_CMD`, `MCC_UPDATE_CMD`, `SCAN_CFG_CMD`,
//! beacon filter, `SCAN_REQ_UMAC` (versions 14/15 et 17), et decodage de `REPLY_RX_MPDU_CMD`
//! et des notifications de scan. PUR : octets contre octets, teste sur l'hote.

extern crate alloc;
use alloc::vec::Vec;

use super::carte::Horloge;
use super::proto::CommandeOwned;

pub const LEGACY: u8 = 0;
pub const LONG: u8 = 1;
pub const SYSTEM: u8 = 2;

pub const BT_CONFIG: u8 = 0x9b;
pub const POWER_TABLE_CMD: u8 = 0x77;
pub const LTR_CONFIG: u8 = 0xee;
pub const MCC_UPDATE_CMD: u8 = 0xc8;
pub const BEACON_FILTERING_CMD: u8 = 0xd2;
pub const SCAN_CFG_CMD: u8 = 0x0c;
pub const SCAN_REQ_UMAC: u8 = 0x0d;
pub const SCAN_COMPLETE_UMAC: u8 = 0x0f;
pub const SCAN_ITERATION_COMPLETE_UMAC: u8 = 0xb5;
pub const REPLY_RX_MPDU_CMD: u8 = 0xc1;
pub const SOC_CONFIGURATION_CMD: u8 = 0x01;

const BT_COEX_WIFI: u32 = 0x3;
const MCC_SOURCE_GET_CURRENT: u8 = 0x10;
const SCAN_PRIORITY_EXT_6: u32 = 6;
const SOC_FLAGS_DISCRETE: u32 = 1;

pub const NB_CANAUX_MAX: usize = 67;
pub const TAILLE_PROBE_BUF: usize = 512;
pub const NB_DIRECT_SCAN: usize = 20;
pub const DESC_RX_V1: usize = 48;

fn cmd(groupe: u8, opcode: u8, charge: Vec<u8>) -> CommandeOwned {
    CommandeOwned { groupe, opcode, version: 0, charge }
}

fn u32le(v: u32) -> [u8; 4] { v.to_le_bytes() }

/// `BT_CONFIG` : coexistence Wi-Fi seul, aucun module active.
pub fn bt_config() -> CommandeOwned {
    let mut c = Vec::with_capacity(8);
    c.extend_from_slice(&u32le(BT_COEX_WIFI));
    c.extend_from_slice(&u32le(0));
    cmd(LEGACY, BT_CONFIG, c)
}

/// `SOC_CONFIGURATION_CMD` (groupe SYSTEM) : le delai LTR va dans les bits 2 et 3, comme
/// le dit la structure du firmware (OpenBSD le masque sans le decaler, donc l'omet).
pub fn soc_config(integree: Option<Horloge>) -> CommandeOwned {
    let flags = integree.map_or(SOC_FLAGS_DISCRETE, |h| (h.ltr & 3) << 2 | (h.faible_latence as u32) << 1);
    let latence_xtal = integree.map_or(0, |h| h.latence_us);
    let mut c = Vec::with_capacity(8);
    c.extend_from_slice(&u32le(flags));
    c.extend_from_slice(&u32le(latence_xtal));
    cmd(SYSTEM, SOC_CONFIGURATION_CMD, c)
}

/// `POWER_TABLE_CMD` sans economie d'energie (`iwx_set_pslevel(.., 0)`) : drapeaux nuls.
pub fn power_table() -> CommandeOwned {
    cmd(LEGACY, POWER_TABLE_CMD, alloc::vec![0u8; 4])
}

/// `MCC_UPDATE_CMD` : domaine reglementaire « ZZ » (monde), source GET_CURRENT.
pub fn mcc_update(alpha2: [u8; 2]) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 28];
    c[0..2].copy_from_slice(&(((alpha2[0] as u16) << 8) | alpha2[1] as u16).to_le_bytes());
    c[2] = MCC_SOURCE_GET_CURRENT;
    cmd(LEGACY, MCC_UPDATE_CMD, c)
}

/// `SCAN_CFG_CMD` reduit : chaines d'emission/reception ; `bcast_sta_id` = 0xff avant la version 5.
pub fn scan_cfg(version: u8, tx: u32, rx: u32) -> CommandeOwned {
    let mut c = alloc::vec![0u8; 12];
    if version < 5 {
        c[2] = 0xff;
    }
    c[4..8].copy_from_slice(&u32le(tx));
    c[8..12].copy_from_slice(&u32le(rx));
    cmd(LONG, SCAN_CFG_CMD, c)
}

/// Filtre de balises desactive : `iwx_beacon_filter_cmd` (60 octets) nul.
pub fn beacon_filter_off() -> CommandeOwned {
    cmd(LEGACY, BEACON_FILTERING_CMD, alloc::vec![0u8; 60])
}

/// Canaux de balayage : (numero, bande) avec bande 1 = 2,4 GHz et 0 = 5 GHz (`IWX_PHY_BAND_*`).
pub fn canaux_par_defaut() -> Vec<(u8, u8)> {
    let mut v: Vec<(u8, u8)> = (1..=13).map(|c| (c, 1)).collect();
    for c in [36u8, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140, 144, 149, 153, 157, 161, 165] {
        v.push((c, 0));
    }
    v.truncate(NB_CANAUX_MAX);
    v
}

const TAUX_24: [u8; 8] = [0x82, 0x84, 0x8b, 0x96, 0x0c, 0x12, 0x18, 0x24];
const TAUX_24_ETENDUS: [u8; 4] = [0x30, 0x48, 0x60, 0x6c];
const TAUX_5: [u8; 8] = [0x8c, 0x12, 0x98, 0x24, 0xb0, 0x48, 0x60, 0x6c];

/// Requete de sondage : en-tete MAC (26 octets avec l'IE SSID vide que le materiel remplit), puis les
/// IE de debit par bande. Rend la structure `iwx_scan_probe_req` (20 octets de segments + 512 de tampon).
pub fn probe_req(mac: [u8; 6]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(TAILLE_PROBE_BUF);
    buf.extend_from_slice(&[0x40, 0x00, 0, 0]); // probe request, sans DS, duree
    buf.extend_from_slice(&[0xff; 6]);
    buf.extend_from_slice(&mac);
    buf.extend_from_slice(&[0xff; 6]);
    buf.extend_from_slice(&[0, 0]); // sequence (materiel)
    buf.extend_from_slice(&[0, 0]); // IE SSID vide, que le materiel complete
    let mac_len = buf.len();
    let off24 = buf.len();
    buf.extend_from_slice(&[1, TAUX_24.len() as u8]);
    buf.extend_from_slice(&TAUX_24);
    buf.extend_from_slice(&[50, TAUX_24_ETENDUS.len() as u8]);
    buf.extend_from_slice(&TAUX_24_ETENDUS);
    let len24 = buf.len() - off24;
    let off5 = buf.len();
    buf.extend_from_slice(&[1, TAUX_5.len() as u8]);
    buf.extend_from_slice(&TAUX_5);
    let len5 = buf.len() - off5;
    let off_commun = buf.len();
    let mut p = alloc::vec![0u8; 20 + TAILLE_PROBE_BUF];
    let mut seg = |i: usize, off: usize, len: usize| {
        p[i * 4..i * 4 + 2].copy_from_slice(&(off as u16).to_le_bytes());
        p[i * 4 + 2..i * 4 + 4].copy_from_slice(&(len as u16).to_le_bytes());
    };
    seg(0, 0, mac_len);
    seg(1, off24, len24);
    seg(2, off5, len5);
    seg(3, 0, 0);
    seg(4, off_commun, 0);
    p[20..20 + buf.len()].copy_from_slice(&buf);
    p
}

/// Parametres du `SCAN_REQ_UMAC`. `ssid` vide : balayage passif sur tous les canaux ; sinon sonde dirigee.
pub fn scan_req(version: u8, mac: [u8; 6], ssid: &[u8], canaux: &[(u8, u8)]) -> CommandeOwned {
    let v17 = version >= 17;
    let mut c = alloc::vec![0u8; 8 + 36 + 540 + 12 + 1344];
    c[0..4].copy_from_slice(&u32le(0)); // uid
    c[4..8].copy_from_slice(&u32le(SCAN_PRIORITY_EXT_6));
    // Parametres generaux (v10 / v11, meme disposition).
    let g = 8;
    let mut flags: u16 = (1 << 1) | (1 << 2) | (1 << 7); // PASS_ALL | NTFY_ITER_COMPLETE | ADAPTIVE_DWELL
    if ssid.is_empty() {
        flags |= 1 << 11; // FORCE_PASSIVE
    }
    c[g..g + 2].copy_from_slice(&flags.to_le_bytes());
    c[g + 4] = 10; // active_dwell[0]
    c[g + 5] = 10;
    c[g + 6] = 2; // adwell_default_2g
    c[g + 7] = 8; // adwell_default_5g
    c[g + 8] = 10; // adwell_default_social_chn
    c[g + 10..g + 12].copy_from_slice(&300u16.to_le_bytes()); // adwell_max_budget (balayage complet)
    c[g + 28..g + 32].copy_from_slice(&u32le(SCAN_PRIORITY_EXT_6));
    c[g + 32] = 110; // passive_dwell[0]
    c[g + 33] = 110;
    // Canaux.
    let ch = g + 36;
    c[ch] = 1 << 5; // ENABLE_CHAN_ORDER
    let n = canaux.len().min(NB_CANAUX_MAX);
    c[ch + 1] = n as u8;
    c[ch + 2] = 10; // n_aps_override[0] : GO friendly
    c[ch + 3] = 2;
    let flags_canal: u32 = if ssid.is_empty() { 0 } else { 1 };
    for (i, &(num, bande)) in canaux.iter().take(n).enumerate() {
        let o = ch + 4 + i * 8;
        if v17 {
            c[o..o + 4].copy_from_slice(&(flags_canal | ((bande as u32) << 30)).to_le_bytes());
            c[o + 4] = num;
            c[o + 5] = 0x80; // psd_20 = -128
            c[o + 6] = 1;
            c[o + 7] = 0;
        } else {
            c[o..o + 4].copy_from_slice(&flags_canal.to_le_bytes());
            c[o + 4] = num;
            c[o + 5] = bande;
            c[o + 6] = 1;
            c[o + 7] = 0;
        }
    }
    // Planification : une iteration, immediate.
    let per = ch + 540;
    c[per + 2] = 1;
    // Sondage.
    let pr = per + 12;
    let preq = probe_req(mac);
    c[pr..pr + preq.len()].copy_from_slice(&preq);
    if !ssid.is_empty() && ssid.len() <= 32 {
        let d = pr + 532 + 4; // apres short_ssid_num, bssid_num, reserved
        c[d] = 0; // WLAN_EID_SSID
        c[d + 1] = ssid.len() as u8;
        c[d + 2..d + 2 + ssid.len()].copy_from_slice(ssid);
    }
    cmd(LONG, SCAN_REQ_UMAC, c)
}

/// Fin de balayage (`SCAN_COMPLETE_UMAC`) : statut 0 = termine normalement.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct FinScan {
    pub uid: u32,
    pub statut: u8,
}

pub fn decode_fin_scan(charge: &[u8]) -> Option<FinScan> {
    if charge.len() < 12 {
        return None;
    }
    Some(FinScan { uid: u32::from_le_bytes([charge[0], charge[1], charge[2], charge[3]]), statut: charge[6] })
}

/// Une trame 802.11 recue (`REPLY_RX_MPDU_CMD`) : octets de la trame, RSSI, canal.
#[derive(Debug, PartialEq, Eq)]
pub struct TrameRecue {
    pub trame: Vec<u8>,
    pub rssi: i8,
    pub canal: u8,
    /// Trame protegee, dechiffree et authentifiee par le firmware ; son en-tete
    /// CCMP est retire de `trame`.
    pub chiffree_ccmp: bool,
}

const STATUS_CRC_OK: u32 = 1 << 0;
const STATUS_OVERRUN_OK: u32 = 1 << 1;
const STATUS_SEC_MASK: u32 = 7 << 8;
const STATUS_SEC_CCM: u32 = 2 << 8;
const STATUS_MIC_OK: u32 = 1 << 6;
const STATUS_DEC_DONE: u32 = 1 << 11;
const CCMP_ENTETE: usize = 8;
const MFLG2_PAD: u8 = 0x20;

fn longueur_entete(trame: &[u8]) -> usize {
    if trame.len() < 2 { return 0; }
    let (type_, sous) = ((trame[0] >> 2) & 3, trame[0] >> 4);
    if type_ == 1 {
        return match sous { 12 => 10, 13 => 10, _ => 16 };
    }
    let mut n = 24;
    if trame[1] & 3 == 3 { n += 6; }
    if type_ == 2 && sous & 8 != 0 { n += 2; }
    n
}

/// Decode un `REPLY_RX_MPDU_CMD` (AX200 : descripteur v1 de 48 octets). `None` : CRC faux, tronque,
/// ou trame CCMP que le firmware n'a pas pu authentifier.
pub fn decode_rx_mpdu(charge: &[u8]) -> Option<TrameRecue> {
    if charge.len() < DESC_RX_V1 {
        return None;
    }
    let status = u32::from_le_bytes([charge[12], charge[13], charge[14], charge[15]]);
    if status & STATUS_CRC_OK == 0 || status & STATUS_OVERRUN_OK == 0 {
        return None;
    }
    let len = u16::from_le_bytes([charge[0], charge[1]]) as usize;
    if len < 10 || DESC_RX_V1 + len > charge.len() {
        return None;
    }
    let mut trame = charge[DESC_RX_V1..DESC_RX_V1 + len].to_vec();
    let mflg2 = charge[3];
    let ccmp = status & STATUS_SEC_MASK == STATUS_SEC_CCM;
    if mflg2 & MFLG2_PAD != 0 {
        let mut hl = longueur_entete(&trame);
        if ccmp { hl += 8; }
        if hl + 2 <= trame.len() {
            trame.drain(hl..hl + 2);
        }
    }
    // Le firmware dechiffre en place mais LAISSE l'en-tete CCMP : sans ce
    // retrait, plus aucune donnee n'est reconnue apres la poignee de main
    // (physique 2026-12-10 : WPA2 etabli, aucune OFFER DHCP).
    let protegee = trame.get(1).is_some_and(|f| f & 0x40 != 0);
    let ccmp = ccmp && protegee;
    if ccmp {
        if status & (STATUS_DEC_DONE | STATUS_MIC_OK) != STATUS_DEC_DONE | STATUS_MIC_OK {
            return None;
        }
        let hl = longueur_entete(&trame);
        if hl + CCMP_ENTETE > trame.len() {
            return None;
        }
        trame.drain(hl..hl + CCMP_ENTETE);
        trame[1] &= !0x40;
    }
    let (ea, eb) = (charge[32], charge[33]);
    let e = [ea, eb].iter().copied().filter(|&v| v != 0).min();
    let rssi = e.map_or(-127, |v| -(v as i16) as i8);
    Some(TrameRecue { trame, rssi, canal: charge[34], chiffree_ccmp: ccmp })
}
