// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Les anneaux de la carte (BOUCHAUD_IWX_ANNEAUX_V1) : ce qui lui est envoye, ce
//! qu'elle ecrit en memoire. Le contenu n'est pas lu ici : c'est `wifid` qui parle
//! au firmware. Generique sur `Bus` : sur l'hote, un firmware SIMULE repond.
//!
//! Adapte de `iwx_intr()`, `iwx_notif_intr()`, `iwx_update_rx_desc()` et
//! `iwx_cmd_done()` d'OpenBSD (`if_iwx.c`, ISC). Difference voulue : les interruptions
//! restent MASQUEES et `pompe` SCRUTE `CSR_INT`.

extern crate alloc;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use super::cmd::{decode_paquet, Commande, Dma as DmaCmd, FileCmd, ENTETE_LARGE, TAILLE_EMPLACEMENT, TAILLE_GRAND, TAILLE_TFD};
use super::hw::{Bus, Nic};
use super::protocole::Recu;
use super::regs::*;
use super::tx::{self, DmaTx, FileTx};

pub const NB_RB: usize = 512;
pub const TAILLE_RB: usize = 4096;
const ALIGNEMENT: usize = FH_RSCSR_FRAME_ALIGN as usize;
const NB_DERNIERS: usize = 8;

/// Registres d'adresse MAC de la famille 22000 : OTP puis fusibles OEM.
pub const MAC_OTP0: u32 = 0x380;
pub const MAC_STRAP0: u32 = 0x388;

/// Zones DMA partagees avec le NIC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone { Libres, Etat, Tampons, Tfd, Emplacements, Grand, TxTfd, TxCmds, TxDonnees, TxBc }

/// Passerelle vers la memoire DMA reelle : les anneaux ont leurs propres tampons, la
/// passerelle les recopie vers/depuis la memoire vue par le NIC. Sans passerelle
/// (tests hote), le « firmware » simule ecrit directement dans ces tampons.
pub trait Memoire: Send {
    fn vers_carte(&mut self, zone: Zone, decalage: usize, donnees: &[u8]);
    fn depuis_carte(&mut self, zone: Zone, decalage: usize, sortie: &mut [u8]);
}

/// Anneau de reception : descripteurs libres, tampons et zone d'etat.
pub struct Rx {
    /// Descripteurs libres : adresse physique du tampon | (indice & 0xfff), u64 LE.
    pub libres: Vec<u8>,
    pub tampons: Vec<u8>,
    /// `struct iwx_rb_status` : `closed_rb_num` (u16) en tete.
    pub etat: [u8; 16],
    pub cur: usize,
    phys_tampons: u64,
}

impl Rx {
    pub fn new(phys_tampons: u64) -> Self {
        Rx { libres: alloc::vec![0; 8 * NB_RB], tampons: alloc::vec![0; NB_RB * TAILLE_RB], etat: [0; 16], cur: 0, phys_tampons }
    }

    /// `iwx_update_rx_desc` pour tous les tampons (au signal ALIVE).
    pub fn remplit_descripteurs(&mut self) {
        for i in 0..NB_RB {
            let v = (self.phys_tampons + (i * TAILLE_RB) as u64) | (i as u64 & 0x0fff);
            self.libres[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
    }

    /// Indice du dernier tampon ferme par le firmware.
    pub fn ferme(&self) -> usize {
        (u16::from_le_bytes([self.etat[0], self.etat[1]]) as usize & 0xfff) & (NB_RB - 1)
    }

    /// Valeur a ecrire dans `RFH_Q0_FRBDCB_WIDX_TRG` apres traitement jusqu'a `hw`.
    pub fn widx_apres(hw: usize) -> u32 {
        let h = if hw == 0 { NB_RB - 1 } else { hw - 1 };
        (h & !7) as u32
    }

    fn tampon(&self, i: usize) -> &[u8] { &self.tampons[i * TAILLE_RB..(i + 1) * TAILLE_RB] }
}

/// Decoupe un tampon en paquets (alignement 64 octets, arret sur trame invalide).
pub fn paquets_du_tampon(b: &[u8]) -> Vec<Recu> {
    let mut sortie = Vec::new();
    let mut off = 0;
    while off + 8 <= b.len() {
        let len_n_flags = u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]);
        if len_n_flags == FH_RSCSR_FRAME_INVALID {
            break;
        }
        let Some(p) = decode_paquet(&b[off..]) else { break };
        let nul = p.qid == 0 && p.idx == 0 && p.code == 0;
        if nul {
            break;
        }
        sortie.push(Recu { code: p.code, idx: p.idx, qid: p.qid, est_reponse: p.est_reponse, charge: p.charge.to_vec() });
        off += (p.taille_trame + ALIGNEMENT - 1) / ALIGNEMENT * ALIGNEMENT;
    }
    sortie
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Evenement {
    Rien,
    /// Le firmware s'est signale (ALIVE) : les descripteurs RX sont postes.
    AliveMateriel,
    /// Une ou plusieurs trames traitees.
    Trames(usize),
    Erreur(&'static str),
}

pub struct Anneaux<B: Bus> {
    pub nic: Nic<B>,
    pub cmd: FileCmd,
    pub rx: Rx,
    /// File d'emission de donnees, creee a la premiere connexion.
    pub tx: Option<FileTx>,
    dma_tx: Option<DmaTx>,
    pub memoire: Option<Box<dyn Memoire>>,
    /// Ce que la carte a dit et que personne n'a encore pris.
    pub recus: VecDeque<Recu>,
    pub erreur: Option<String>,
    /// Adresses SRAM des tables d'erreurs du firmware (UMAC, LMAC), lues dans le fichier du firmware puis `ALIVE`.
    pub tables_erreurs: (u32, u32),
    nb_envoyees: u32,
    nb_reponses: u32,
    /// Derniers paquets recus : (code, file, sequence, notification, longueur).
    derniers: VecDeque<(u16, u8, u8, bool, usize)>,
}

impl<B: Bus> Anneaux<B> {
    pub fn new(nic: Nic<B>, dma_cmd: DmaCmd, phys_rx: u64) -> Self {
        Anneaux {
            nic, cmd: FileCmd::new(dma_cmd), rx: Rx::new(phys_rx), tx: None, dma_tx: None, memoire: None, recus: VecDeque::new(),
            erreur: None, tables_erreurs: (0, 0), nb_envoyees: 0, nb_reponses: 0, derniers: VecDeque::new(),
        }
    }

    /// Memoire DMA de la file d'emission, reservee au demarrage du pilote.
    pub fn reserve_tx(&mut self, dma: DmaTx) { self.dma_tx = Some(dma); }

    /// Materiel deja prepare (`demarre` + `nic_init`) : lance le firmware.
    pub fn lance(&mut self, ctxt_phys: u64) -> Result<(), super::hw::ErreurHw> {
        self.nic.bus.ecrit32(CSR_INT, !0);
        self.nic.lance_firmware(ctxt_phys)
    }

    /// Envoie une commande : file, puis declenchement par `HBUS_TARG_WRPTR`. Rend l'emplacement.
    pub fn envoie(&mut self, c: &Commande) -> Option<u8> {
        let idx = self.cmd.courant();
        let wr = self.cmd.envoie(c).ok()?;
        self.nb_envoyees += 1;
        if let Some(m) = self.memoire.as_mut() {
            let (t, e) = (idx * TAILLE_TFD, idx * TAILLE_EMPLACEMENT);
            m.vers_carte(Zone::Tfd, t, &self.cmd.tfd[t..t + TAILLE_TFD]);
            if c.charge.len() > TAILLE_EMPLACEMENT - ENTETE_LARGE {
                m.vers_carte(Zone::Grand, 0, &self.cmd.grand[..TAILLE_GRAND]);
            } else {
                m.vers_carte(Zone::Emplacements, e, &self.cmd.emplacements[e..e + TAILLE_EMPLACEMENT]);
            }
        }
        self.nic.bus.ecrit32(HBUS_TARG_WRPTR, wr);
        Some(idx as u8)
    }

    /// Cree la file de donnees, une fois. Rend l'emplacement de la commande.
    pub fn cree_file_tx(&mut self) -> Option<u8> {
        let dma = self.dma_tx.take()?;
        let charge = tx::scd_queue_add(dma.tfd_phys, dma.bc_phys, super::ctxt::cb_rx(tx::NB_TFD as u32) - 3);
        self.tx = Some(FileTx::new(tx::QUEUE_DONNEES, dma));
        self.envoie(&Commande { groupe: tx::DATA_PATH_GROUP, opcode: tx::SCD_QUEUE_CONFIG_CMD, version: 0, charge: &charge })
    }

    /// Place une trame 802.11 dans la file d'emission et declenche le firmware. Rend l'emplacement.
    pub fn emet(&mut self, trame: &[u8], longueur_entete: usize, flags: u32, rate: u32) -> Option<usize> {
        let tx = self.tx.as_mut()?;
        let d = tx.envoie(trame, longueur_entete, flags, rate).ok()?;
        if let Some(m) = self.memoire.as_mut() {
            use tx::{TAILLE_CMD, TAILLE_DONNEES, TAILLE_TFD};
            m.vers_carte(Zone::TxTfd, d.idx * TAILLE_TFD, &tx.tfd[d.idx * TAILLE_TFD..(d.idx + 1) * TAILLE_TFD]);
            m.vers_carte(Zone::TxCmds, d.idx * TAILLE_CMD, &tx.cmds[d.idx * TAILLE_CMD..(d.idx + 1) * TAILLE_CMD]);
            let charge = trame.len() - longueur_entete;
            m.vers_carte(Zone::TxDonnees, d.idx * TAILLE_DONNEES, &tx.donnees[d.idx * TAILLE_DONNEES..d.idx * TAILLE_DONNEES + charge]);
            m.vers_carte(Zone::TxBc, 0, &tx.bc);
        }
        self.nic.bus.ecrit32(HBUS_TARG_WRPTR, d.wrptr);
        Some(d.idx)
    }

    /// Fusibles OEM puis OTP : quatre mots (verrou NIC requis).
    pub fn registres_mac(&mut self) -> [u32; 4] {
        if self.nic.nic_lock().is_err() { return [0; 4]; }
        let m = [MAC_STRAP0, MAC_STRAP0 + 4, MAC_OTP0, MAC_OTP0 + 4].map(|r| self.nic.bus.lit32(r));
        self.nic.nic_unlock();
        m
    }

    /// Un passage du gestionnaire d'interruptions, par scrutation.
    pub fn pompe(&mut self) -> Evenement {
        let r1 = self.nic.bus.lit32(CSR_INT);
        if r1 == 0xffff_ffff || (r1 & 0xffff_fff0) == 0xa5a5_a5a0 || r1 == 0 {
            return Evenement::Rien;
        }
        self.nic.bus.ecrit32(CSR_INT, r1);
        if r1 & CSR_INT_BIT_SW_ERR != 0 {
            self.erreur = Some(alloc::format!("erreur logicielle du firmware csr_int={:#x}", r1));
            return Evenement::Erreur("SW_ERR");
        }
        if r1 & CSR_INT_BIT_HW_ERR != 0 {
            self.erreur = Some(alloc::format!("erreur materielle csr_int={:#x}", r1));
            return Evenement::Erreur("HW_ERR");
        }
        let mut evt = Evenement::Rien;
        if r1 & CSR_INT_BIT_ALIVE != 0 {
            self.rx.remplit_descripteurs();
            if let Some(m) = self.memoire.as_mut() { m.vers_carte(Zone::Libres, 0, &self.rx.libres); }
            self.nic.bus.ecrit32(RFH_Q0_FRBDCB_WIDX_TRG, 8);
            evt = Evenement::AliveMateriel;
        }
        if r1 & (CSR_INT_BIT_FH_RX | CSR_INT_BIT_SW_RX | CSR_INT_BIT_RX_PERIODIC) != 0 {
            if r1 & (CSR_INT_BIT_FH_RX | CSR_INT_BIT_SW_RX) != 0 {
                self.nic.bus.ecrit32(CSR_FH_INT_STATUS, CSR_FH_INT_RX_MASK);
            }
            let n = self.traite_rx();
            if n > 0 {
                evt = Evenement::Trames(n);
            }
        }
        evt
    }

    /// `iwx_notif_intr` : traite les tampons fermes puis acquitte le firmware.
    fn traite_rx(&mut self) -> usize {
        if let Some(m) = self.memoire.as_mut() { m.depuis_carte(Zone::Etat, 0, &mut self.rx.etat); }
        let hw = self.rx.ferme();
        let mut n = 0;
        while self.rx.cur != hw {
            let cur = self.rx.cur;
            if let Some(m) = self.memoire.as_mut() {
                m.depuis_carte(Zone::Tampons, cur * TAILLE_RB, &mut self.rx.tampons[cur * TAILLE_RB..(cur + 1) * TAILLE_RB]);
            }
            for p in paquets_du_tampon(self.rx.tampon(cur)) {
                n += 1;
                self.range(p);
            }
            self.rx.cur = (cur + 1) % NB_RB;
        }
        self.nic.bus.ecrit32(RFH_Q0_FRBDCB_WIDX_TRG, Rx::widx_apres(hw));
        n
    }

    /// Rend l'emplacement que cette reponse libere, et garde le paquet pour `wifid`.
    fn range(&mut self, p: Recu) {
        if self.derniers.len() == NB_DERNIERS { self.derniers.pop_front(); }
        self.derniers.push_back((p.code, p.qid, p.idx, !p.est_reponse, p.charge.len()));
        if p.est_reponse && p.qid == 0 {
            let _ = self.cmd.termine(p.qid, p.idx);
            self.nb_reponses += 1;
        } else if p.est_reponse && (p.code & 0xff) as u8 == tx::TX_CMD {
            if let Some(t) = self.tx.as_mut() { t.termine(p.idx as usize); }
        }
        self.recus.push_back(p);
    }

    /// Releve des anneaux pour `wifi etat` : tient sur quelques lignes photographiables.
    pub fn diagnostic(&mut self) -> String {
        if let Some(m) = self.memoire.as_mut() { m.depuis_carte(Zone::Etat, 0, &mut self.rx.etat); }
        let mut s = alloc::format!(
            "commandes : envoyees={} repondues={} en_vol={} prochaine_seq={}\nrx : ferme_par_fw={} lu={}  csr_int={:#x} fh_int={:#x} gp={:#x}\nderniers recus (code file seq type octets) :",
            self.nb_envoyees, self.nb_reponses, self.cmd.en_file, self.cmd.courant(), self.rx.ferme(), self.rx.cur,
            self.nic.bus.lit32(CSR_INT), self.nic.bus.lit32(CSR_FH_INT_STATUS), self.nic.bus.lit32(CSR_GP_CNTRL),
        );
        if self.derniers.is_empty() {
            s.push_str(" aucun");
        }
        for (code, qid, idx, notif, n) in &self.derniers {
            s.push_str(&alloc::format!("\n  {:#06x} q{} s{} {} {}", code, qid, idx, if *notif { "notif" } else { "reponse" }, n));
        }
        s
    }

    /// Releve les tables d'erreurs du firmware (equivalent de `iwx_nic_error` d'OpenBSD) : premiers mots de
    /// `iwx_error_event_table` -- validite, identifiant d'erreur, etats materiels, liens, donnees.
    pub fn rapport_erreur_fw(&mut self) -> String {
        let mut sortie = String::new();
        let tables = self.tables_erreurs;
        for (nom, adr) in [("UMAC", tables.0), ("LMAC", tables.1)] {
            if adr == 0 {
                continue;
            }
            match self.nic.lit_mem(adr, 16) {
                Ok(m) => {
                    sortie.push_str(&alloc::format!("{} table={:#x} valid={:#x} erreur_id={:#x} mots=", nom, adr, m[0], m[1]));
                    for w in &m[2..] {
                        sortie.push_str(&alloc::format!("{:08x} ", w));
                    }
                    sortie.push('\n');
                }
                Err(e) => sortie.push_str(&alloc::format!("{} table={:#x} illisible ({:?})\n", nom, adr, e)),
            }
        }
        if sortie.is_empty() {
            sortie.push_str("aucune table d'erreurs connue du firmware\n");
        }
        sortie
    }
}
