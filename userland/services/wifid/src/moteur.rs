// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Le protocole du firmware iwx (BOUCHAUD_IWX_MOTEUR_V1) : sequence d'initialisation
//! (`proto`), NVM (`nvm`), balayage (`scan`), connexion (`connexion`). Generique sur
//! `Carte` : dans `wifid`, le noyau au bout d'un tube ; dans les bancs, les vrais
//! anneaux du noyau devant un firmware SIMULE.
//!
//! Adapte de `iwx_rx_pkt()` et `iwx_cmd_done()` d'OpenBSD (`if_iwx.c`, ISC).

extern crate alloc;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use super::assoc;
use super::connexion::{Action as ActConn, Connexion, Evt as EvtConn, Params as ParamsConn};
use super::nvm::{self, DonneesNvm};
use super::proto::{self, Action, Alive, CommandeOwned, Sequence};
use super::protocole::Recu;
use super::regs::*;
use super::scan::{self, FinScan};

/// Codes de notification (groupe << 8 | opcode). Les deux sont dans le groupe 0 :
/// `INIT_COMPLETE_NOTIF` vaut 0x0004 (Linux et OpenBSD), pas 0x0204.
pub const CODE_ALIVE: u16 = 0x0001;
pub const CODE_INIT_COMPLETE: u16 = INIT_COMPLETE_NOTIF as u16;
/// Bit du groupe d'une reponse : le firmware a refuse la commande.
const REPONSE_REFUSEE: u16 = 0x40 << 8;

/// Ce que le moteur demande a la carte. Les emplacements reviennent dans les reponses.
pub trait Carte {
    fn commande(&mut self, c: &CommandeOwned) -> Option<u8>;
    fn cree_file_tx(&mut self) -> Option<u8>;
    /// Trame 802.11, longueur de son en-tete, drapeaux, debit.
    fn emet(&mut self, trame: &[u8], longueur_entete: usize, flags: u32, rate: u32) -> Option<usize>;
    fn file_pleine(&self) -> bool;
    /// La reponse vient par `Moteur::adresse_lue`.
    fn lit_mac(&mut self);
    fn table_erreurs(&mut self, lmac: u32);
}

pub struct Moteur<C: Carte> {
    pub carte: C,
    pub seq: Sequence,
    pub soc: (u32, u32),
    pub antennes_tx: u8,
    pub nvm: Option<DonneesNvm>,
    pub mac: Option<[u8; 6]>,
    pub erreur: Option<String>,
    pub journal: Vec<String>,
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
    conn: Option<Connexion>,
    conn_idx: Option<u8>,
    queue_idx: Option<u8>,
    eapol_idx: Option<usize>,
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
    pub init_complete_recu: bool,
}

impl<C: Carte> Moteur<C> {
    pub fn new(carte: C, lire_nvm: bool, lar: bool) -> Self {
        Moteur {
            carte, seq: Sequence::new(lire_nvm), soc: (1, 0), antennes_tx: 3, nvm: None, mac: None, erreur: None, journal: Vec::new(),
            suite: VecDeque::new(), suite_idx: None, config_complete: false, version_scan_cfg: 5, version_scan_req: 15,
            lar, dqa: false, balises: Vec::new(), scan_en_cours: false, scan_fini: None, statuts: Vec::new(), conn: None, conn_idx: None,
            queue_idx: None, eapol_idx: None, bssid: None, bande_24: true, version_tx: 7, connecte: false, perdue: false, derniere: None,
            file_tx_creee: false, erreur_conn: None, rx_eth: VecDeque::new(), nvm_idx: None, lar_supporte: lar,
            envoyees: alloc::vec![(0, 0, 0); 256], init_complete_recu: false,
        }
    }

    fn note(&mut self, m: &str) { self.journal.push(String::from(m)); }

    fn envoie(&mut self, c: &CommandeOwned) -> Result<u8, ()> {
        let idx = self.carte.commande(c).ok_or(())?;
        self.envoyees[idx as usize] = (c.groupe, c.opcode, c.version);
        Ok(idx)
    }

    /// Un paquet du firmware.
    pub fn recoit(&mut self, p: Recu) {
        // Reponse d'emission (TX_CMD) sur la file de donnees.
        if p.qid != 0 && p.est_reponse && (p.code & 0xff) as u8 == assoc::TX_CMD {
            if self.eapol_idx == Some(p.idx as usize) {
                self.eapol_idx = None;
                self.evt_conn(EvtConn::EapolEnvoye);
            }
            return;
        }
        if p.est_reponse && p.qid == 0 {
            // Reponse a une commande (groupe 0 envoye en LONG_GROUP : le code revient etroit).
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
        self.suite.push_back(scan::soc_config(self.soc));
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

    /// Demarre la connexion : contextes du firmware, authentification, association, WPA2 si `pmk`.
    pub fn connecte_ap(&mut self, p: ParamsConn) -> Result<(), &'static str> {
        let mut p = p;
        p.reprise = self.file_tx_creee;
        if !self.config_complete {
            return Err("configuration du firmware incomplete");
        }
        self.bssid = Some(p.bssid);
        self.bande_24 = p.bande_24;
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
                    if self.carte.emet(&t, 24, assoc::TX_FLAGS_CMD_RATE, debit).is_none() {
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
                        self.eapol_idx = self.carte.emet(&t, 24, assoc::TX_FLAGS_CMD_RATE | clair | assoc::TX_FLAGS_HIGH_PRI, debit);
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
        self.file_tx_creee = true;
        self.queue_idx = self.carte.cree_file_tx();
        match self.queue_idx {
            Some(i) => self.envoyees[i as usize] = (assoc::DATA_PATH_GROUP, 0x17, 0),
            None => self.erreur_conn = Some("la file d'emission n'a pas pu etre creee"),
        }
    }

    /// Emet une trame Ethernet vers le point d'acces (le firmware la chiffre avec la cle installee).
    pub fn envoie_eth(&mut self, eth: &[u8]) -> Result<(), &'static str> {
        if !self.connecte {
            return Err("pas de connexion");
        }
        let (Some(b), Some(m)) = (self.bssid, self.mac) else { return Err("adresses inconnues") };
        let t = assoc::eth_vers_80211(eth, b, m, true).ok_or("trame Ethernet trop courte")?;
        let debit = assoc::debit_gestion(self.bande_24, self.version_tx > 6);
        if self.carte.file_pleine() {
            return Err("file d'emission pleine");
        }
        self.carte.emet(&t, 24, assoc::TX_FLAGS_CMD_RATE, debit).map(|_| ()).ok_or("emission impossible")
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

    fn alive(&mut self, a: Alive) {
        if let Some(t) = a.table_erreurs_lmac {
            self.carte.table_erreurs(t);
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
                self.carte.lit_mac();
                self.antennes_tx = d.antennes_tx;
                self.nvm = Some(d);
            }
            Err(_) => self.erreur = Some(String::from("reponse NVM_GET_INFO de taille inattendue")),
        }
    }

    /// Les registres d'adresse : fusibles OEM puis OTP.
    pub fn adresse_lue(&mut self, r: [u32; 4]) {
        self.mac = nvm::choisit_mac(r[0], r[1], r[2], r[3]);
        if self.mac.is_none() {
            self.erreur = Some(String::from("aucune adresse MAC valide"));
        }
    }
}
