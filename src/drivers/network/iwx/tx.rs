// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) : iwx_alloc_tx_ring, iwx_tx, iwx_tx_update_byte_tbl.
//! File d'emission de donnees (BOUCHAUD_IWX_TX_V1) : TFD, commandes `TX_CMD`, tampons de charge utile et table
//! des octets (AX200 : `iwx_agn_scd_bc_tbl`). La file garde ses propres tampons ; une passerelle les recopie vers la
//! memoire DMA (comme `FileCmd`). PURE.

extern crate alloc;
use alloc::vec::Vec;

/// La file de donnees suit celle des commandes (`IWX_DQA_CMD_QUEUE + 1`).
pub const QUEUE_DONNEES: u8 = 1;
pub const TX_CMD: u8 = 0x1c;
pub const DATA_PATH_GROUP: u8 = 5;
pub const SCD_QUEUE_CONFIG_CMD: u8 = 0x17;
pub const FIRST_TB_SIZE: usize = 20;
const STATION_ID: u32 = 0;

pub const NB_TFD: usize = 256;
pub const TAILLE_TFD: usize = 256;
pub const TAILLE_CMD: usize = 128;
pub const TAILLE_DONNEES: usize = 2560;
pub const TAILLE_BC: usize = (256 + 64) * 2;
pub const MARQUE_HAUTE: usize = 224;
pub const MARQUE_BASSE: usize = 192;

pub struct DmaTx {
    pub tfd_phys: u64,
    pub cmds_phys: u64,
    pub donnees_phys: u64,
    pub bc_phys: u64,
}

pub struct FileTx {
    pub qid: u8,
    pub tfd: Vec<u8>,
    pub cmds: Vec<u8>,
    pub donnees: Vec<u8>,
    pub bc: Vec<u8>,
    dma: DmaTx,
    pub cur: usize,
    pub libre: usize,
    pub en_file: usize,
    pub pleine: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurTx {
    Pleine,
    TropGrosse,
}

/// Ce que `envoie` a ecrit : emplacement, et valeur a poser dans `HBUS_TARG_WRPTR`.
pub struct Depart {
    pub idx: usize,
    pub wrptr: u32,
}

impl FileTx {
    pub fn new(qid: u8, dma: DmaTx) -> Self {
        FileTx {
            qid,
            tfd: alloc::vec![0; NB_TFD * TAILLE_TFD],
            cmds: alloc::vec![0; NB_TFD * TAILLE_CMD],
            donnees: alloc::vec![0; NB_TFD * TAILLE_DONNEES],
            bc: alloc::vec![0; TAILLE_BC],
            dma,
            cur: 0,
            libre: 0,
            en_file: 0,
            pleine: false,
        }
    }

    /// Envoie une trame 802.11 complete : en-tete de `longueur_entete` octets dans la commande, charge utile en TB separe.
    pub fn envoie(&mut self, trame: &[u8], longueur_entete: usize, flags: u32, rate_n_flags: u32) -> Result<Depart, ErreurTx> {
        if self.en_file >= NB_TFD - 1 {
            return Err(ErreurTx::Pleine);
        }
        let charge = trame.len().saturating_sub(longueur_entete);
        if longueur_entete > 36 || longueur_entete > trame.len() || charge > TAILLE_DONNEES {
            return Err(ErreurTx::TropGrosse);
        }
        let idx = self.cur;
        let c = commande_tx(idx as u8, self.qid, trame, longueur_entete, flags, rate_n_flags);
        if c.octets.len() > TAILLE_CMD {
            return Err(ErreurTx::TropGrosse);
        }
        let o = idx * TAILLE_CMD;
        self.cmds[o..o + TAILLE_CMD].fill(0);
        self.cmds[o..o + c.octets.len()].copy_from_slice(&c.octets);
        let do_ = idx * TAILLE_DONNEES;
        self.donnees[do_..do_ + charge].copy_from_slice(&trame[longueur_entete..]);
        let t = idx * TAILLE_TFD;
        self.tfd[t..t + TAILLE_TFD].fill(0);
        let cmd_phys = self.dma.cmds_phys + o as u64;
        let mut nb_tb = 2usize;
        let ecrit = |tfd: &mut [u8], i: usize, len: usize, addr: u64| {
            let d = 2 + i * 10;
            tfd[d..d + 2].copy_from_slice(&(len as u16).to_le_bytes());
            tfd[d + 2..d + 10].copy_from_slice(&addr.to_le_bytes());
        };
        ecrit(&mut self.tfd[t..t + TAILLE_TFD], 0, FIRST_TB_SIZE, cmd_phys);
        ecrit(&mut self.tfd[t..t + TAILLE_TFD], 1, c.longueur_tb1, cmd_phys + FIRST_TB_SIZE as u64);
        if charge > 0 {
            ecrit(&mut self.tfd[t..t + TAILLE_TFD], 2, charge, self.dma.donnees_phys + do_ as u64);
            nb_tb = 3;
        }
        self.tfd[t..t + 2].copy_from_slice(&(nb_tb as u16).to_le_bytes());
        let e = entree_bc(trame.len(), nb_tb);
        self.bc[idx * 2..idx * 2 + 2].copy_from_slice(&e.to_le_bytes());
        // Les 64 premieres entrees sont dupliquees apres la 256e (lecture circulaire du materiel).
        if idx < 64 {
            let d = (NB_TFD + idx) * 2;
            self.bc[d..d + 2].copy_from_slice(&e.to_le_bytes());
        }
        self.cur = (self.cur + 1) % NB_TFD;
        self.en_file += 1;
        if self.en_file > MARQUE_HAUTE {
            self.pleine = true;
        }
        Ok(Depart { idx, wrptr: ((self.qid as u32) << 16) | self.cur as u32 })
    }

    /// `TX_CMD` termine pour l'emplacement `idx` : libere les emplacements jusqu'a lui (inclus).
    pub fn termine(&mut self, idx: usize) -> usize {
        let mut n = 0;
        while self.libre != (idx + 1) % NB_TFD && self.en_file > 0 {
            self.libre = (self.libre + 1) % NB_TFD;
            self.en_file -= 1;
            n += 1;
        }
        if self.en_file < MARQUE_BASSE {
            self.pleine = false;
        }
        n
    }

    pub fn tfd_phys(&self) -> u64 { self.dma.tfd_phys }
    pub fn bc_phys(&self) -> u64 { self.dma.bc_phys }
}

/// Charge de `SCD_QUEUE_CONFIG_CMD` : cree la file de donnees. La seule commande qui donne
/// des adresses a la carte : le noyau l'ecrit lui-meme.
pub fn scd_queue_add(tfdq_phys: u64, bc_phys: u64, cb_size: u32) -> Vec<u8> {
    let mut c = alloc::vec![0u8; 36];
    // Operation SCD_QUEUE_ADD, tid et drapeaux : zero.
    c[4..8].copy_from_slice(&(1u32 << STATION_ID).to_le_bytes());
    c[16..20].copy_from_slice(&cb_size.to_le_bytes());
    c[20..28].copy_from_slice(&bc_phys.to_le_bytes());
    c[28..36].copy_from_slice(&tfdq_phys.to_le_bytes());
    c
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
