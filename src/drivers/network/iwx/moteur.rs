// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Moteur du pilote iwx (BOUCHAUD_IWX_MOTEUR_V1) : relie la couche materielle
//! (`hw`), la file de commandes (`cmd`), l'anneau de reception, la sequence
//! d'initialisation (`proto`) et la NVM (`nvm`). Generique sur `Bus` : sous
//! QEMU/hote, un firmware SIMULE lui repond ; sur le Trigkey, c'est le BAR0.
//!
//! Adapte de `iwx_intr()`, `iwx_notif_intr()`, `iwx_rx_pkt()`, `iwx_update_rx_desc()`
//! et `iwx_cmd_done()` d'OpenBSD (`if_iwx.c`, ISC). Difference voulue : les
//! interruptions restent MASQUEES et le moteur SCRUTE `CSR_INT` (`pompe`) ; le
//! meme code servira derriere un gestionnaire d'interruption plus tard.

extern crate alloc;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use super::cmd::{decode_paquet, TAILLE_EMPLACEMENT, TAILLE_GRAND, TAILLE_TFD, Dma as DmaCmd, ErreurCmd, FileCmd};
use super::fw::Calibration;
use super::hw::{Bus, Nic};
use super::nvm::{self, DonneesNvm};
use super::proto::{self, Action, Alive, CommandeOwned, Sequence};
use super::scan::{self, FinScan};
use super::assoc;
use super::connexion::{Action as ActConn, Connexion, Evt as EvtConn, Params as ParamsConn};
use super::tx::{DmaTx, FileTx};
use alloc::collections::VecDeque;
use super::regs::*;

const ENTETE_LARGE_CMD: usize = super::cmd::ENTETE_LARGE;
pub const NB_RB: usize = 512;
pub const TAILLE_RB: usize = 4096;
const ALIGNEMENT: usize = FH_RSCSR_FRAME_ALIGN as usize;
/// Codes de notification (groupe << 8 | opcode). Les deux sont dans le groupe 0 :
/// `INIT_COMPLETE_NOTIF` vaut 0x0004 (Linux et OpenBSD), pas 0x0204.
pub const CODE_ALIVE: u16 = 0x0001;
pub const CODE_INIT_COMPLETE: u16 = INIT_COMPLETE_NOTIF as u16;
/// Bit du groupe d'une reponse : le firmware a refuse la commande.
const REPONSE_REFUSEE: u16 = 0x40 << 8;
const NB_DERNIERS: usize = 8;

/// Zones DMA partagees avec le NIC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone { Libres, Etat, Tampons, Tfd, Emplacements, Grand, TxTfd, TxCmds, TxDonnees, TxBc }

/// Passerelle vers la memoire DMA reelle : le moteur travaille sur ses propres
/// tampons, la passerelle les recopie vers/depuis la memoire vue par le NIC.
/// Sans passerelle (tests hote), le « firmware » simule ecrit directement
/// dans les tampons du moteur.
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

/// Une reponse ou notification extraite d'un tampon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recu {
    pub code: u16,
    pub idx: u8,
    pub qid: u8,
    pub est_reponse: bool,
    pub charge: Vec<u8>,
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

pub struct Moteur<B: Bus> {
    pub nic: Nic<B>,
    pub cmd: FileCmd,
    pub rx: Rx,
    pub seq: Sequence,
    pub calib: Calibration,
    pub phy_cfg: u32,
    pub antennes_tx: u8,
    pub nvm: Option<DonneesNvm>,
    pub mac: Option<[u8; 6]>,
    pub erreur: Option<String>,
    pub journal: Vec<String>,
    /// Derniere reponse a une commande, par indice.
    pub reponses: Vec<Recu>,
    pub memoire: Option<Box<dyn Memoire>>,
    /// Commandes de configuration envoyees apres INIT (une a la fois, chacune attend sa reponse).
    suite: VecDeque<CommandeOwned>,
    suite_idx: Option<u8>,
    /// `true` quand BT, SOC, alimentation, MCC, scan et filtre de balises ont tous ete acceptes.
    pub config_complete: bool,
    /// Versions de commande lues dans le firmware (`SCAN_CFG_CMD`, `SCAN_REQ_UMAC`).
    pub version_scan_cfg: u8,
    pub version_scan_req: u8,
    pub lar: bool,
    /// Capacite DQA_SUPPORT du firmware : sans elle, `DQA_ENABLE` le fait planter.
    pub dqa: bool,
    /// Trames de gestion recues pendant un balayage : (trame, RSSI, canal).
    pub balises: Vec<(Vec<u8>, i8, u8)>,
    pub scan_en_cours: bool,
    pub scan_fini: Option<FinScan>,
    /// Statut (premier mot de la reponse) de chaque commande de configuration, dans l'ordre.
    pub statuts: Vec<(u8, u32)>,
    /// Adresses SRAM des tables d'erreurs du firmware (UMAC, LMAC), lues dans le fichier du firmware puis `ALIVE`.
    pub tables_erreurs: (u32, u32),
    /// File d'emission de donnees (creee a la connexion) et connexion en cours.
    pub tx: Option<FileTx>,
    conn: Option<Connexion>,
    conn_idx: Option<u8>,
    queue_idx: Option<u8>,
    eapol_idx: Option<usize>,
    dma_tx: Option<DmaTx>,
    pub bssid: Option<[u8; 6]>,
    pub bande_24: bool,
    pub version_tx: u8,
    pub connecte: bool,
    /// Vrai apres une perte de liaison (desauthentification) : le demontage est en cours ou fini.
    pub perdue: bool,
    /// Derniers parametres, pour la reconnexion.
    pub derniere: Option<ParamsConn>,
    /// Une file d'emission existe deja (reconnexion).
    pub file_tx_creee: bool,
    pub erreur_conn: Option<&'static str>,
    /// Trames Ethernet recues (deja dechiffrees par le firmware), pour la pile reseau.
    pub rx_eth: VecDeque<Vec<u8>>,
    nvm_idx: Option<u8>,
    lar_supporte: bool,
    /// Diagnostic : (groupe, opcode, version) de chaque emplacement de la file.
    envoyees: Vec<(u8, u8, u8)>,
    pub nb_envoyees: u32,
    pub nb_reponses: u32,
    pub init_complete_recu: bool,
    /// Derniers paquets recus : (code, file, sequence, notification, longueur).
    derniers: VecDeque<(u16, u8, u8, bool, usize)>,
}

impl<B: Bus> Moteur<B> {
    pub fn new(nic: Nic<B>, dma_cmd: DmaCmd, phys_rx: u64, lire_nvm: bool, calib: Calibration, phy_cfg: u32, lar: bool) -> Self {
        Moteur {
            nic, cmd: FileCmd::new(dma_cmd), rx: Rx::new(phys_rx), seq: Sequence::new(lire_nvm), calib, phy_cfg,
            antennes_tx: 3, nvm: None, mac: None, erreur: None, journal: Vec::new(), reponses: Vec::new(),
            memoire: None, suite: VecDeque::new(), suite_idx: None, config_complete: false, version_scan_cfg: 5, version_scan_req: 15, lar, dqa: false, balises: Vec::new(), scan_en_cours: false, scan_fini: None, statuts: Vec::new(), tables_erreurs: (0, 0), tx: None, conn: None, conn_idx: None, queue_idx: None, eapol_idx: None, dma_tx: None, bssid: None, bande_24: true, version_tx: 7, connecte: false, perdue: false, derniere: None, file_tx_creee: false, erreur_conn: None, rx_eth: VecDeque::new(), nvm_idx: None, lar_supporte: lar, envoyees: alloc::vec![(0, 0, 0); super::cmd::NB_TFD], nb_envoyees: 0, nb_reponses: 0, init_complete_recu: false, derniers: VecDeque::new(),
        }
    }

    fn note(&mut self, m: &str) { self.journal.push(String::from(m)); }

    /// Envoie une commande au NIC : file + declenchement par `HBUS_TARG_WRPTR`.
    pub fn envoie(&mut self, c: &CommandeOwned) -> Result<u8, ErreurCmd> {
        let idx = self.cmd.courant() as u8;
        let wr = self.cmd.envoie(&c.vue())?;
        self.envoyees[idx as usize] = (c.groupe, c.opcode, c.version);
        self.nb_envoyees += 1;
        if let Some(m) = self.memoire.as_mut() {
            let (t, e) = (idx as usize * TAILLE_TFD, idx as usize * TAILLE_EMPLACEMENT);
            m.vers_carte(Zone::Tfd, t, &self.cmd.tfd[t..t + TAILLE_TFD]);
            if c.charge.len() > TAILLE_EMPLACEMENT - ENTETE_LARGE_CMD {
                m.vers_carte(Zone::Grand, 0, &self.cmd.grand[..TAILLE_GRAND]);
            } else {
                m.vers_carte(Zone::Emplacements, e, &self.cmd.emplacements[e..e + TAILLE_EMPLACEMENT]);
            }
        }
        self.nic.bus.ecrit32(HBUS_TARG_WRPTR, wr);
        Ok(idx)
    }

    /// Lance la sequence : demarrage materiel, firmware, attente d'ALIVE (a la charge de `pompe`).
    pub fn demarre_sequence(&mut self, ctxt_phys: u64) -> Result<(), super::hw::ErreurHw> {
        self.nic.phy_cfg = self.phy_cfg;
        self.nic.demarre()?;
        self.nic.nic_init()?;
        self.lance(ctxt_phys)
    }

    /// Materiel deja prepare (`demarre` + `nic_init`) : arme la sequence et lance le firmware.
    pub fn lance(&mut self, ctxt_phys: u64) -> Result<(), super::hw::ErreurHw> {
        self.seq.demarre();
        self.nic.bus.ecrit32(CSR_INT, !0);
        self.nic.lance_firmware(ctxt_phys)?;
        Ok(())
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
            self.note("ALIVE materiel : descripteurs RX postes");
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
    pub fn traite_rx(&mut self) -> usize {
        if let Some(m) = self.memoire.as_mut() { m.depuis_carte(Zone::Etat, 0, &mut self.rx.etat); }
        let hw = self.rx.ferme();
        let mut n = 0;
        while self.rx.cur != hw {
            let cur = self.rx.cur;
            if let Some(m) = self.memoire.as_mut() {
                m.depuis_carte(Zone::Tampons, cur * TAILLE_RB, &mut self.rx.tampons[cur * TAILLE_RB..(cur + 1) * TAILLE_RB]);
            }
            let paquets = paquets_du_tampon(self.rx.tampon(cur));
            for p in paquets {
                n += 1;
                self.distribue(p);
            }
            self.rx.cur = (cur + 1) % NB_RB;
        }
        self.nic.bus.ecrit32(RFH_Q0_FRBDCB_WIDX_TRG, Rx::widx_apres(hw));
        n
    }

    fn distribue(&mut self, p: Recu) {
        if self.derniers.len() == NB_DERNIERS {
            self.derniers.pop_front();
        }
        self.derniers.push_back((p.code, p.qid, p.idx, !p.est_reponse, p.charge.len()));
        // Reponse d'emission (TX_CMD) sur la file de donnees.
        if p.qid != 0 && p.est_reponse && (p.code & 0xff) as u8 == assoc::TX_CMD {
            if let Some(tx) = self.tx.as_mut() {
                tx.termine(p.idx as usize);
            }
            if self.eapol_idx == Some(p.idx as usize) {
                self.eapol_idx = None;
                self.evt_conn(EvtConn::EapolEnvoye);
            }
            return;
        }
        if p.est_reponse && p.qid == 0 {
            // Reponse a une commande (groupe 0 envoye en LONG_GROUP : le code revient etroit).
            if self.cmd.termine(p.qid, p.idx).is_err() {
                self.note("reponse de commande inattendue");
            }
            self.nb_reponses += 1;
            if p.code & REPONSE_REFUSEE != 0 {
                let (g, o, v) = self.envoyees[p.idx as usize];
                self.erreur = Some(alloc::format!("commande refusee par le firmware : groupe={:#x} cmd={:#x} version={} seq={}", g, o, v, p.idx));
            }
            if Some(p.idx) == self.nvm_idx {
                self.nvm_idx = None;
                self.recoit_nvm(&p.charge);
            } else if Some(p.idx) == self.conn_idx {
                self.conn_idx = None;
                let statut = if p.charge.len() >= 4 { u32::from_le_bytes([p.charge[0], p.charge[1], p.charge[2], p.charge[3]]) } else { 0 };
                self.statuts.push(((p.code & 0xff) as u8, statut));
                self.evt_conn(EvtConn::Reponse(statut));
            } else if Some(p.idx) == self.queue_idx {
                self.queue_idx = None;
                // SCD_QUEUE_CONFIG : reponse = (numero de file u16, drapeaux u16, pointeur d'ecriture u16).
                let ok = p.charge.len() >= 6 && u16::from_le_bytes([p.charge[0], p.charge[1]]) as u8 == assoc::QUEUE_DONNEES && u16::from_le_bytes([p.charge[4], p.charge[5]]) == 0;
                if ok { self.evt_conn(EvtConn::FileTxPrete); } else { self.erreur_conn = Some("file d'emission refusee par le firmware"); }
            } else if Some(p.idx) == self.suite_idx {
                let statut = if p.charge.len() >= 4 { u32::from_le_bytes([p.charge[0], p.charge[1], p.charge[2], p.charge[3]]) } else { 0 };
                self.statuts.push(((p.code & 0xff) as u8, statut));
                self.suite_idx = None;
                self.envoie_suivante();
            }
            self.reponses.push(p);
            return;
        }
        // Les commandes du groupe LONG peuvent aussi arriver dans le groupe 0 : on ne regarde que l'opcode.
        let code = if (p.code >> 8) as u8 == scan::LONG { p.code & 0xff } else { p.code };
        match code {
            c if c == scan::REPLY_RX_MPDU_CMD as u16 => {
                if let Some(t) = scan::decode_rx_mpdu(&p.charge) {
                    if self.scan_en_cours && self.balises.len() < 256 {
                        self.balises.push((t.trame.clone(), t.rssi, t.canal));
                    }
                    if self.conn.is_some() || self.connecte {
                        self.trame_connexion(t.trame, t.chiffree_ccmp);
                    }
                }
            }
            c if c == scan::SCAN_COMPLETE_UMAC as u16 => {
                self.scan_fini = scan::decode_fin_scan(&p.charge);
                self.scan_en_cours = false;
            }
            _ => {}
        }
        match code {
            CODE_ALIVE => match proto::decode_alive(&p.charge) {
                Some(a) => self.alive(a),
                None => self.erreur = Some(String::from("ALIVE illisible")),
            },
            CODE_INIT_COMPLETE => {
                self.init_complete_recu = true;
                let action = self.seq.init_complete();
                self.agit(action);
            }
            _ => {} // autres notifications : ignorees a ce stade
        }
    }

    /// Configuration apres INIT, dans l'ordre d'`iwx_init_hw` : antennes, coexistence BT,
    /// SOC, DQA, alimentation, domaine reglementaire, scan, filtre de balises.
    fn demarre_suite(&mut self) {
        self.suite.clear();
        self.suite.push_back(proto::tx_ant_cfg(self.antennes_tx));
        self.suite.push_back(scan::bt_config());
        self.suite.push_back(scan::soc_config(self.nic.integree));
        if self.dqa {
            self.suite.push_back(proto::dqa_enable());
        }
        self.suite.push_back(scan::power_table());
        if self.lar {
            self.suite.push_back(scan::mcc_update(*b"ZZ"));
        }
        let ant = self.antennes_tx as u32;
        self.suite.push_back(scan::scan_cfg(self.version_scan_cfg, ant, ant));
        self.suite.push_back(scan::beacon_filter_off());
        self.config_complete = false;
        self.envoie_suivante();
    }

    fn envoie_suivante(&mut self) {
        match self.suite.pop_front() {
            None => {
                let _ = self.seq.config_acceptee();
                self.config_complete = true;
                self.note("configuration complete");
            }
            Some(c) => match self.envoie(&c) {
                Ok(i) => self.suite_idx = Some(i),
                Err(_) => self.erreur = Some(String::from("file de commandes pleine (configuration)")),
            },
        }
    }

    /// Lance un balayage. `ssid` vide : passif sur tous les canaux ; sinon sonde dirigee.
    pub fn lance_scan(&mut self, ssid: &[u8]) -> Result<(), &'static str> {
        if !self.config_complete {
            return Err("configuration du firmware incomplete");
        }
        let Some(mac) = self.mac else { return Err("adresse MAC inconnue") };
        self.balises.clear();
        self.scan_fini = None;
        let c = scan::scan_req(self.version_scan_req, mac, ssid, &scan::canaux_par_defaut());
        self.envoie(&c).map_err(|_| "file de commandes pleine")?;
        self.scan_en_cours = true;
        Ok(())
    }

    /// Aiguille une trame recue vers la connexion : gestion (auth/assoc), EAPOL, ou donnees pour la pile reseau.
    fn trame_connexion(&mut self, t: Vec<u8>, dechiffree: bool) {
        let Some(bssid) = self.bssid else { return };
        if t.len() < 24 {
            return;
        }
        match t[0] & 0x0c {
            0x00 => {
                if t[16..22] == bssid {
                    // Desauthentification (0xc0) ou dissociation (0xa0) : la liaison est perdue.
                    if (t[0] == 0xc0 || t[0] == 0xa0) && (self.connecte || self.conn.is_some()) {
                        self.connecte = false;
                        self.perdue = true;
                        self.evt_conn(EvtConn::Perdue);
                        return;
                    }
                    self.evt_conn(EvtConn::Gestion(t));
                }
            }
            0x08 => {
                let mut hl = 24;
                if t[1] & 3 == 3 { hl += 6; }
                if t[0] & 0x80 != 0 { hl += 2; }
                if t.len() >= hl + 8 && t[hl..hl + 6] == [0xaa, 0xaa, 0x03, 0, 0, 0] {
                    if t[hl + 6] == 0x88 && t[hl + 7] == 0x8e {
                        let corps = t[hl + 8..].to_vec();
                        self.evt_conn(EvtConn::Eapol(corps));
                        return;
                    }
                }
                // Sur un reseau WPA2, une donnee en clair n'a rien a faire la :
                // n'importe qui peut en emettre au nom du point d'acces.
                let wpa = self.derniere.as_ref().is_some_and(|p| p.pmk.is_some());
                if self.connecte && (dechiffree || !wpa) && self.rx_eth.len() < 256 {
                    if let Some(e) = assoc::trame_80211_vers_eth(&t) {
                        self.rx_eth.push_back(e);
                    }
                }
            }
            _ => {}
        }
    }

    /// Traite la liaison comme perdue (meme chemin qu'une desauthentification).
    pub fn simule_perte(&mut self) -> bool {
        if !self.connecte {
            return false;
        }
        self.connecte = false;
        self.perdue = true;
        self.evt_conn(EvtConn::Perdue);
        true
    }

    /// Memoire DMA de la file d'emission, reservee au demarrage du pilote.
    pub fn reserve_tx(&mut self, dma: DmaTx) { self.dma_tx = Some(dma); }

    /// Demarre la connexion : contextes du firmware, authentification, association, WPA2 si `pmk`.
    pub fn connecte_ap(&mut self, p: ParamsConn) -> Result<(), &'static str> {
        let Some(dma_tx) = self.dma_tx.take().or_else(|| if self.file_tx_creee { Some(DmaTx { tfd_phys: 0, cmds_phys: 0, donnees_phys: 0, bc_phys: 0 }) } else { None }) else { return Err("memoire d'emission non reservee") };
        let mut p = p;
        p.reprise = self.file_tx_creee;
        if !self.config_complete {
            return Err("configuration du firmware incomplete");
        }
        self.bssid = Some(p.bssid);
        self.bande_24 = p.bande_24;
        self.dma_tx = Some(dma_tx);
        self.perdue = false;
        self.connecte = false;
        self.erreur_conn = None;
        self.derniere = Some(ParamsConn { mac: p.mac, bssid: p.bssid, ssid: p.ssid.clone(), canal: p.canal, bande_24: p.bande_24, rx_valides: p.rx_valides, intervalle_balise: p.intervalle_balise, pmk: p.pmk, rsn_ap: p.rsn_ap.clone(), snonce: p.snonce, reprise: true });
        self.conn = Some(Connexion::new(p));
        self.evt_conn(EvtConn::Demarre);
        Ok(())
    }

    fn evt_conn(&mut self, e: EvtConn) {
        let Some(c) = self.conn.as_mut() else { return };
        let actions = c.evt(e);
        for a in actions {
            match a {
                ActConn::Commande(cmd) => match self.envoie(&cmd) {
                    Ok(i) => self.conn_idx = Some(i),
                    Err(_) => self.erreur_conn = Some("file de commandes pleine (connexion)"),
                },
                ActConn::CreeFileTx => self.cree_file_tx(),
                ActConn::TrameGestion(t) => {
                    let debit = assoc::debit_gestion(self.bande_24, self.version_tx > 6);
                    if self.emet(&t, 24, assoc::TX_FLAGS_CMD_RATE, debit).is_none() {
                        self.erreur_conn = Some("emission de la trame de gestion impossible");
                    }
                }
                ActConn::TrameEapol(corps) => {
                    let (Some(b), Some(m)) = (self.bssid, self.mac) else { continue };
                    let mut eth = Vec::with_capacity(14 + corps.len());
                    eth.extend_from_slice(&b);
                    eth.extend_from_slice(&m);
                    eth.extend_from_slice(&[0x88, 0x8e]);
                    eth.extend_from_slice(&corps);
                    // La poignee de main initiale part en clair ; un renouvellement
                    // de cle de groupe, lui, part chiffre comme toute donnee.
                    let chiffree = self.connecte;
                    if let Some(t) = assoc::eth_vers_80211(&eth, b, m, chiffree) {
                        let debit = assoc::debit_gestion(self.bande_24, self.version_tx > 6);
                        let clair = if chiffree { 0 } else { assoc::TX_FLAGS_ENCRYPT_DIS };
                        self.eapol_idx = self.emet(&t, 24, assoc::TX_FLAGS_CMD_RATE | clair | assoc::TX_FLAGS_HIGH_PRI, debit);
                    }
                }
                ActConn::Connecte => {
                    self.connecte = true;
                    self.note("connecte au point d'acces");
                }
                ActConn::Echec(m) => {
                    self.connecte = false;
                    self.erreur_conn = Some(m);
                    self.note(m);
                }
            }
        }
    }

    fn cree_file_tx(&mut self) {
        let Some(dma) = self.dma_tx.take() else { return };
        let (tfd, bc) = (dma.tfd_phys, dma.bc_phys);
        let tx = FileTx::new(assoc::QUEUE_DONNEES, dma);
        let cb = super::ctxt::cb_rx(super::tx::NB_TFD as u32) - 3;
        let cmd = assoc::scd_queue_add(1 << assoc::STATION_ID, 0, tfd, bc, cb);
        self.tx = Some(tx);
        self.file_tx_creee = true;
        match self.envoie(&cmd) {
            Ok(i) => self.queue_idx = Some(i),
            Err(_) => self.erreur_conn = Some("file de commandes pleine (file d'emission)"),
        }
    }

    /// Place une trame 802.11 dans la file d'emission et declenche le firmware. Rend l'emplacement.
    fn emet(&mut self, trame: &[u8], longueur_entete: usize, flags: u32, rate: u32) -> Option<usize> {
        let tx = self.tx.as_mut()?;
        let d = tx.envoie(trame, longueur_entete, flags, rate).ok()?;
        if let Some(m) = self.memoire.as_mut() {
            use super::tx::{TAILLE_CMD, TAILLE_DONNEES, TAILLE_TFD};
            m.vers_carte(Zone::TxTfd, d.idx * TAILLE_TFD, &tx.tfd[d.idx * TAILLE_TFD..(d.idx + 1) * TAILLE_TFD]);
            m.vers_carte(Zone::TxCmds, d.idx * TAILLE_CMD, &tx.cmds[d.idx * TAILLE_CMD..(d.idx + 1) * TAILLE_CMD]);
            let charge = trame.len().saturating_sub(longueur_entete);
            m.vers_carte(Zone::TxDonnees, d.idx * TAILLE_DONNEES, &tx.donnees[d.idx * TAILLE_DONNEES..d.idx * TAILLE_DONNEES + charge]);
            m.vers_carte(Zone::TxBc, 0, &tx.bc);
        }
        self.nic.bus.ecrit32(HBUS_TARG_WRPTR, d.wrptr);
        Some(d.idx)
    }

    /// Emet une trame Ethernet vers le point d'acces (le firmware la chiffre avec la cle installee).
    pub fn envoie_eth(&mut self, eth: &[u8]) -> Result<(), &'static str> {
        if !self.connecte {
            return Err("pas de connexion");
        }
        let (Some(b), Some(m)) = (self.bssid, self.mac) else { return Err("adresses inconnues") };
        let t = assoc::eth_vers_80211(eth, b, m, true).ok_or("trame Ethernet trop courte")?;
        let debit = assoc::debit_gestion(self.bande_24, self.version_tx > 6);
        let plein = self.tx.as_ref().map_or(true, |t| t.pleine);
        if plein {
            return Err("file d'emission pleine");
        }
        self.emet(&t, 24, assoc::TX_FLAGS_CMD_RATE, debit).map(|_| ()).ok_or("emission impossible")
    }

    /// Ce que le pilote attend en ce moment, en nommant la commande exacte.
    pub fn attente(&self) -> String {
        let commande = |quoi: &str, i: u8| {
            let (g, o, v) = self.envoyees[i as usize];
            alloc::format!("reponse a {} groupe={:#x} cmd={:#x} version={} seq={}", quoi, g, o, v, i)
        };
        if let Some(i) = self.suite_idx {
            commande("la configuration", i)
        } else if let Some(i) = self.nvm_idx {
            commande("NVM_GET_INFO", i)
        } else if let Some(i) = self.conn_idx.or(self.queue_idx) {
            commande("la connexion", i)
        } else if self.seq.phase == proto::Phase::InitEnvoyee {
            String::from("notification INIT_COMPLETE (0x0004)")
        } else if self.seq.phase == proto::Phase::Chargement {
            String::from("notification ALIVE (0x0001)")
        } else {
            String::from("rien")
        }
    }

    /// Releve complet pour `wifi etat` : tient sur quelques lignes photographiables.
    pub fn diagnostic(&mut self) -> String {
        if let Some(m) = self.memoire.as_mut() { m.depuis_carte(Zone::Etat, 0, &mut self.rx.etat); }
        let mut s = alloc::format!(
            "attente : {}\ncommandes : envoyees={} repondues={} en_vol={} prochaine_seq={} init_complete={}\nrx : ferme_par_fw={} lu={}  csr_int={:#x} fh_int={:#x} gp={:#x}\nderniers recus (code file seq type octets) :",
            self.attente(), self.nb_envoyees, self.nb_reponses, self.cmd.en_file, self.cmd.courant(), self.init_complete_recu,
            self.rx.ferme(), self.rx.cur,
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

    fn alive(&mut self, a: Alive) {
        if let Some(t) = a.table_erreurs_lmac {
            self.tables_erreurs.1 = t;
        }
        let action = self.seq.alive(&a);
        self.agit(action);
    }

    fn agit(&mut self, a: Action) {
        match a {
            Action::Rien => {}
            Action::Echec(m) => self.erreur = Some(String::from(m)),
            Action::Envoyer(_) => {
                for c in [proto::init_extended_cfg(), proto::nvm_access_complete()] {
                    if self.envoie(&c).is_err() { self.erreur = Some(String::from("file de commandes pleine")); }
                }
            }
            Action::Configurer => self.demarre_suite(),
            Action::LireNvm => match self.envoie(&nvm::nvm_get_info()) {
                Ok(i) => self.nvm_idx = Some(i),
                Err(_) => self.erreur = Some(String::from("NVM_GET_INFO : file pleine")),
            },
        }
    }

    /// Demande `NVM_GET_INFO` (apres INIT_COMPLETE) ; la reponse renseigne `nvm` et `mac`.
    pub fn demande_nvm(&mut self) {
        match self.envoie(&nvm::nvm_get_info()) {
            Ok(i) => self.nvm_idx = Some(i),
            Err(_) => self.erreur = Some(String::from("NVM_GET_INFO : file pleine")),
        }
    }

    fn recoit_nvm(&mut self, charge: &[u8]) {
        match nvm::decode_nvm_get_info(charge, self.lar_supporte) {
            Ok(d) => {
                // Adresse MAC : registres (verrou NIC requis).
                if self.nic.nic_lock().is_ok() {
                    let (s0, s1) = (self.nic.bus.lit32(nvm::MAC_STRAP0), self.nic.bus.lit32(nvm::MAC_STRAP1));
                    let (o0, o1) = (self.nic.bus.lit32(nvm::MAC_OTP0), self.nic.bus.lit32(nvm::MAC_OTP1));
                    self.nic.nic_unlock();
                    self.mac = nvm::choisit_mac(s0, s1, o0, o1);
                }
                if self.mac.is_none() {
                    self.erreur = Some(String::from("aucune adresse MAC valide"));
                }
                self.antennes_tx = d.antennes_tx;
                self.nvm = Some(d);
            }
            Err(_) => self.erreur = Some(String::from("reponse NVM_GET_INFO de taille inattendue")),
        }
    }
}
