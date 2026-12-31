// SPDX-License-Identifier: MIT OR Apache-2.0
//! Machine d'etats de la connexion a un point d'acces (BOUCHAUD_IWX_CONNEXION_V1) : contextes du
//! firmware, authentification, association, poignee de main WPA2 et installation des cles.
//! PURE : elle consomme des evenements (reponses de commandes, trames recues) et rend des actions
//! (commandes, trames a emettre) ; le moteur fait le transport. Suit `iwx_auth()` / `iwx_run()` d'OpenBSD.

extern crate alloc;
use alloc::vec::Vec;

use super::assoc::{self, RepAssoc, RepAuth};
use super::eapol::{self, Demandeur};
use super::proto::CommandeOwned;

pub enum Action {
    Commande(CommandeOwned),
    /// Cree la file d'emission de donnees et l'active (`SCD_QUEUE_CONFIG_CMD`) ; le moteur repond par `Evt::FileTxPrete`.
    CreeFileTx,
    /// Trame de gestion 802.11 complete.
    TrameGestion(Vec<u8>),
    /// Trame EAPOL (corps EAPOL seul) a envoyer a l'AP, hors chiffrement.
    TrameEapol(Vec<u8>),
    Connecte,
    Echec(&'static str),
}

pub enum Evt {
    Demarre,
    /// Reponse a la derniere commande : statut du firmware (0 ou `ADD_STA_SUCCESS` = bon).
    Reponse(u32),
    FileTxPrete,
    Gestion(Vec<u8>),
    Eapol(Vec<u8>),
    /// La trame EAPOL envoyee est partie (reponse `TX_CMD`).
    EapolEnvoye,
    /// Desauthentification / dissociation recue de l'AP, ou perte jugee par l'appelant : demontage propre.
    Perdue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    Repos, Phy, Chaines, Mac, Liaison, Station, Protection, FileTx, Auth, Assoc, MacAssocie, Eapol, CleSol, CleGroupe, Connecte, Echec,
    DemonteSta, DemonteLiaison, DemonteMac, Perdue,
}

#[derive(Clone)]
pub struct Params {
    pub mac: [u8; 6],
    pub bssid: [u8; 6],
    pub ssid: Vec<u8>,
    pub canal: u8,
    pub bande_24: bool,
    pub rx_valides: u8,
    pub intervalle_balise: u32,
    /// PMK WPA2-PSK ; `None` : reseau ouvert.
    pub pmk: Option<[u8; 32]>,
    pub rsn_ap: Vec<u8>,
    pub snonce: [u8; 32],
    /// Reconnexion : le contexte PHY existe deja (MODIFY) et la file d'emission aussi.
    pub reprise: bool,
}

pub struct Connexion {
    pub etat: Etat,
    p: Params,
    dem: Option<Demandeur>,
    aid: u16,
    gtk_attente: Option<eapol::Gtk>,
    ptk_attente: Option<eapol::Ptk>,
    /// Le message 1 arrive souvent avant que le firmware ait pris l'association.
    en_avance: Option<Vec<u8>>,
}

fn bon(statut: u32) -> bool { statut == 0 || statut == assoc::ADD_STA_SUCCESS }

impl Connexion {
    pub fn new(p: Params) -> Self {
        Connexion { etat: Etat::Repos, p, dem: None, aid: 0, gtk_attente: None, ptk_attente: None, en_avance: None }
    }

    fn echec(&mut self, m: &'static str) -> Vec<Action> {
        self.etat = Etat::Echec;
        alloc::vec![Action::Echec(m)]
    }

    pub fn aid(&self) -> u16 { self.aid }

    pub fn evt(&mut self, e: Evt) -> Vec<Action> {
        use Etat::*;
        match (self.etat, e) {
            (Repos, Evt::Demarre) => {
                self.etat = Phy;
                alloc::vec![Action::Commande(assoc::phy_ctxt(if self.p.reprise { assoc::ACTION_MODIFY } else { assoc::ACTION_ADD }, self.p.canal, self.p.bande_24))]
            }
            (Phy, Evt::Reponse(s)) if bon(s) => {
                self.etat = Chaines;
                alloc::vec![Action::Commande(assoc::rlc_config(self.p.rx_valides, 1, 1))]
            }
            (Chaines, Evt::Reponse(s)) if bon(s) => {
                self.etat = Mac;
                alloc::vec![Action::Commande(assoc::mac_ctxt(assoc::ACTION_ADD, self.p.mac, self.p.bssid, false, 0, self.p.intervalle_balise, 1))]
            }
            (Mac, Evt::Reponse(s)) if bon(s) => {
                self.etat = Liaison;
                alloc::vec![Action::Commande(assoc::binding(assoc::ACTION_ADD))]
            }
            (Liaison, Evt::Reponse(s)) if bon(s) => {
                self.etat = Station;
                alloc::vec![Action::Commande(assoc::add_sta(self.p.bssid, false))]
            }
            (Station, Evt::Reponse(s)) if bon(s) => {
                self.etat = Protection;
                alloc::vec![Action::Commande(assoc::session_protection(300))]
            }
            (Protection, Evt::Reponse(_)) if self.p.reprise => {
                self.etat = Auth;
                alloc::vec![Action::TrameGestion(assoc::trame_auth(self.p.mac, self.p.bssid))]
            }
            (Protection, Evt::Reponse(_)) => {
                self.etat = FileTx;
                alloc::vec![Action::CreeFileTx]
            }
            (FileTx, Evt::FileTxPrete) => {
                self.etat = Auth;
                alloc::vec![Action::TrameGestion(assoc::trame_auth(self.p.mac, self.p.bssid))]
            }
            (Auth, Evt::Gestion(t)) => match assoc::decode_auth(&t, self.p.bssid) {
                RepAuth::Acceptee => {
                    self.etat = Assoc;
                    let rsn = if self.p.pmk.is_some() { eapol::ie_rsn_wpa2_psk() } else { Vec::new() };
                    alloc::vec![Action::TrameGestion(assoc::trame_assoc_req(self.p.mac, self.p.bssid, &self.p.ssid, self.p.bande_24, &rsn))]
                }
                RepAuth::Refusee(_) => self.echec("authentification refusee par le point d'acces"),
                RepAuth::Autre => Vec::new(),
            },
            (Assoc, Evt::Gestion(t)) => match assoc::decode_assoc_resp(&t, self.p.bssid) {
                RepAssoc::Acceptee { aid } => {
                    self.aid = aid;
                    self.etat = MacAssocie;
                    alloc::vec![Action::Commande(assoc::mac_ctxt(assoc::ACTION_MODIFY, self.p.mac, self.p.bssid, true, aid, self.p.intervalle_balise, 1))]
                }
                RepAssoc::Refusee(_) => self.echec("association refusee par le point d'acces"),
                RepAssoc::Autre => Vec::new(),
            },
            (MacAssocie, Evt::Reponse(s)) if bon(s) => match self.p.pmk {
                None => {
                    self.etat = Connecte;
                    alloc::vec![Action::Connecte]
                }
                Some(pmk) => {
                    self.etat = Eapol;
                    self.dem = Some(Demandeur::new(pmk, self.p.mac, self.p.bssid, eapol::ie_rsn_wpa2_psk(), self.p.rsn_ap.clone(), self.p.snonce));
                    match self.en_avance.take() { Some(t) => self.evt(Evt::Eapol(t)), None => Vec::new() }
                }
            },
            (MacAssocie, Evt::Eapol(t)) => {
                self.en_avance = Some(t);
                Vec::new()
            }
            (Eapol, Evt::Eapol(t)) => {
                let Some(d) = self.dem.as_mut() else { return self.echec("demandeur absent") };
                match d.recoit(&t) {
                    Err(_) => Vec::new(), // trame refusee : on attend la retransmission de l'AP
                    Ok(s) => {
                        let mut a = Vec::new();
                        if let Some(m) = s.envoyer { a.push(Action::TrameEapol(m)); }
                        if s.termine {
                            self.ptk_attente = s.ptk;
                            self.gtk_attente = s.gtk;
                            self.etat = CleSol; // les cles partent apres le depart du message 4
                        }
                        a
                    }
                }
            }
            (CleSol, Evt::EapolEnvoye) => {
                let ptk = self.ptk_attente.take().expect("ptk");
                // Cle pairwise d'abord ; la reponse fait passer a la GTK.
                self.etat = CleGroupe;
                alloc::vec![Action::Commande(assoc::add_sta_key(&ptk.tk, 0, false, 0))]
            }
            (CleGroupe, Evt::Reponse(s)) if bon(s) => match self.gtk_attente.take() {
                Some(g) if g.cle.len() == 16 => {
                    let mut k = [0u8; 16];
                    k.copy_from_slice(&g.cle);
                    self.etat = Connecte;
                    alloc::vec![Action::Commande(assoc::add_sta_key(&k, g.index, true, 0)), Action::Connecte]
                }
                Some(_) => self.echec("GTK de taille inattendue"),
                None => {
                    self.etat = Connecte;
                    alloc::vec![Action::Connecte]
                }
            },
            // Perte de la liaison : demontage dans l'ordre inverse de la mise en place.
            (Auth | Assoc | MacAssocie | Eapol | CleSol | CleGroupe | Connecte, Evt::Perdue) => {
                self.etat = DemonteSta;
                alloc::vec![Action::Commande(assoc::rm_sta())]
            }
            (DemonteSta, Evt::Reponse(_)) => {
                self.etat = DemonteLiaison;
                alloc::vec![Action::Commande(assoc::binding(assoc::ACTION_REMOVE))]
            }
            (DemonteLiaison, Evt::Reponse(_)) => {
                self.etat = DemonteMac;
                alloc::vec![Action::Commande(assoc::mac_ctxt(assoc::ACTION_REMOVE, self.p.mac, self.p.bssid, false, 0, 0, 0))]
            }
            (DemonteMac, Evt::Reponse(_)) => {
                self.etat = Perdue;
                alloc::vec![Action::Echec("connexion perdue")]
            }
            // Un echec de commande, quelle que soit l'etape, arrete la connexion.
            (Phy | Chaines | Mac | Liaison | Station | CleGroupe | MacAssocie, Evt::Reponse(_)) => self.echec("le firmware a refuse une commande de connexion"),
            // Gestion de groupe apres l'etablissement (renouvellement de GTK) : transmise au demandeur.
            (Connecte, Evt::Eapol(t)) => {
                let Some(d) = self.dem.as_mut() else { return Vec::new() };
                match d.recoit(&t) {
                    Ok(s) => {
                        let mut a = Vec::new();
                        if let Some(m) = s.envoyer { a.push(Action::TrameEapol(m)); }
                        if let Some(g) = s.gtk {
                            if g.cle.len() == 16 {
                                let mut k = [0u8; 16];
                                k.copy_from_slice(&g.cle);
                                a.push(Action::Commande(assoc::add_sta_key(&k, g.index, true, 0)));
                            }
                        }
                        a
                    }
                    Err(_) => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }
}
