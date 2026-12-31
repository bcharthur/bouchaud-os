// SPDX-License-Identifier: MIT OR Apache-2.0
//! ATT (Attribute Protocol) et client GATT pour HID sur GATT (HOGP)
//! (BOUCHAUD_BT_HOGP_V1). PUR et « sans E/S » : la machine d'etats rend les
//! requetes ATT a envoyer et consomme les reponses/notifications ; le transport
//! (L2CAP sur HCI) est ailleurs. Formats : Bluetooth Core, volume 3, partie F
//! (ATT) et partie G (GATT) ; profil HOGP 1.0.
//!
//! Les rapports HID recus en notification (clavier/souris d'amorcage) ont la
//! meme disposition que les rapports USB : ils passent par
//! `drivers::usb::hid::decodage`, sans second decodeur.
//!
//! NIVEAU : HOST contre un serveur GATT SIMULE (`tools/bt/test_hci.rs`).

extern crate alloc;
use alloc::vec::Vec;

pub const OP_ERREUR: u8 = 0x01;
pub const OP_TROUVE_INFO_REQ: u8 = 0x04;
pub const OP_TROUVE_INFO_REP: u8 = 0x05;
pub const OP_LIT_PAR_TYPE_REQ: u8 = 0x08;
pub const OP_LIT_PAR_TYPE_REP: u8 = 0x09;
pub const OP_LIT_PAR_GROUPE_REQ: u8 = 0x10;
pub const OP_LIT_PAR_GROUPE_REP: u8 = 0x11;
pub const OP_ECRIT_REQ: u8 = 0x12;
pub const OP_ECRIT_REP: u8 = 0x13;
pub const OP_NOTIFICATION: u8 = 0x1B;
pub const OP_ECRIT_CMD: u8 = 0x52;
pub const ERR_ATTRIBUT_ABSENT: u8 = 0x0A;

pub const UUID_SERVICE_PRIMAIRE: u16 = 0x2800;
pub const UUID_CARACTERISTIQUE: u16 = 0x2803;
pub const UUID_CCCD: u16 = 0x2902;
pub const UUID_HID: u16 = 0x1812;
pub const UUID_CLAVIER_AMORCAGE_ENTREE: u16 = 0x2A22;
pub const UUID_SOURIS_AMORCAGE_ENTREE: u16 = 0x2A33;
pub const UUID_MODE_PROTOCOLE: u16 = 0x2A4E;

fn u16le(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }

fn requete_plage(op: u8, debut: u16, fin: u16, type_: Option<u16>) -> Vec<u8> {
    let mut v = alloc::vec![op];
    v.extend_from_slice(&debut.to_le_bytes());
    v.extend_from_slice(&fin.to_le_bytes());
    if let Some(t) = type_ { v.extend_from_slice(&t.to_le_bytes()); }
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenreRapport {
    Clavier,
    Souris,
}

/// Un rapport HID recu : genre et octets bruts (a decoder par `decodage`).
#[derive(Debug, PartialEq, Eq)]
pub struct Rapport {
    pub genre: GenreRapport,
    pub octets: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Etape {
    Services,
    Caracteristiques,
    Descripteurs,
    Configuration,
    Actif,
    Echec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Car {
    uuid: u16,
    valeur: u16,
    cccd: Option<u16>,
}

/// Un clavier ou une souris en annonce une vingtaine.
const CARACTERISTIQUES_MAX: usize = 128;

/// Client HOGP : decouverte du service HID, configuration, reception.
pub struct Hogp {
    etape: Etape,
    plage: Option<(u16, u16)>,
    curseur: u16,
    cars: Vec<Car>,
    /// Requetes d'ecriture restantes a envoyer (CCCD des rapports d'amorcage).
    a_ecrire: Vec<Vec<u8>>,
    attente: Option<Vec<u8>>,
    /// `WRITE_CMD` (mode amorcage) a envoyer sans attendre de reponse.
    pub commandes_sans_reponse: Vec<Vec<u8>>,
}

impl Hogp {
    pub fn new() -> Self {
        Hogp { etape: Etape::Services, plage: None, curseur: 1, cars: Vec::new(), a_ecrire: Vec::new(), attente: None, commandes_sans_reponse: Vec::new() }
    }

    pub fn actif(&self) -> bool { self.etape == Etape::Actif }
    pub fn echec(&self) -> bool { self.etape == Etape::Echec }

    /// Prochaine requete ATT a envoyer (une seule en vol a la fois), ou `None`.
    pub fn prochaine_requete(&mut self) -> Option<Vec<u8>> {
        if self.attente.is_some() {
            return None;
        }
        let r = match self.etape {
            Etape::Services => requete_plage(OP_LIT_PAR_GROUPE_REQ, self.curseur, 0xFFFF, Some(UUID_SERVICE_PRIMAIRE)),
            Etape::Caracteristiques => {
                let (_, fin) = self.plage?;
                requete_plage(OP_LIT_PAR_TYPE_REQ, self.curseur, fin, Some(UUID_CARACTERISTIQUE))
            }
            Etape::Descripteurs => {
                let (_, fin) = self.plage?;
                requete_plage(OP_TROUVE_INFO_REQ, self.curseur, fin, None)
            }
            Etape::Configuration => {
                let r = self.a_ecrire.first()?.clone();
                r
            }
            Etape::Actif | Etape::Echec => return None,
        };
        self.attente = Some(r.clone());
        Some(r)
    }

    /// Consomme une PDU ATT recue. Rend les rapports HID qu'elle porte.
    pub fn recoit(&mut self, pdu: &[u8]) -> Vec<Rapport> {
        let mut sortie = Vec::new();
        if pdu.is_empty() {
            return sortie;
        }
        if pdu[0] == OP_NOTIFICATION && pdu.len() >= 3 {
            let h = u16le(pdu, 1);
            for c in &self.cars {
                if c.valeur == h {
                    let genre = match c.uuid {
                        UUID_CLAVIER_AMORCAGE_ENTREE => GenreRapport::Clavier,
                        UUID_SOURIS_AMORCAGE_ENTREE => GenreRapport::Souris,
                        _ => continue,
                    };
                    sortie.push(Rapport { genre, octets: pdu[3..].to_vec() });
                }
            }
            return sortie;
        }
        // Une reponse sans requete en vol est ignoree.
        let Some(req) = self.attente.take() else { return sortie };
        let absent = pdu[0] == OP_ERREUR && pdu.len() >= 5 && pdu[4] == ERR_ATTRIBUT_ABSENT;
        match self.etape {
            Etape::Services => self.services(pdu, absent),
            Etape::Caracteristiques => self.caracteristiques(pdu, absent),
            Etape::Descripteurs => self.descripteurs(pdu, absent),
            Etape::Configuration => {
                if pdu[0] == OP_ECRIT_REP && req.first() == Some(&OP_ECRIT_REQ) {
                    self.a_ecrire.remove(0);
                    if self.a_ecrire.is_empty() { self.etape = Etape::Actif; }
                } else {
                    self.etape = Etape::Echec;
                }
            }
            _ => {}
        }
        sortie
    }

    fn services(&mut self, pdu: &[u8], absent: bool) {
        if absent {
            // Fin de la liste sans service HID.
            self.etape = if self.plage.is_some() { Etape::Caracteristiques } else { Etape::Echec };
            if let Some((d, _)) = self.plage { self.curseur = d; }
            return;
        }
        if pdu[0] != OP_LIT_PAR_GROUPE_REP || pdu.len() < 2 {
            self.etape = Etape::Echec;
            return;
        }
        let lg = pdu[1] as usize;
        let mut dernier_fin = 0;
        for e in pdu[2..].chunks_exact(lg.max(1)) {
            if lg == 6 && e.len() >= 6 {
                let (d, f, u) = (u16le(e, 0), u16le(e, 2), u16le(e, 4));
                dernier_fin = f;
                if u == UUID_HID { self.plage = Some((d, f)); }
            }
        }
        if self.plage.is_some() {
            self.etape = Etape::Caracteristiques;
            self.curseur = self.plage.unwrap().0;
        } else if dernier_fin == 0xFFFF || dernier_fin < self.curseur {
            // Une reponse qui n'avance pas ferait durer la decouverte sans fin.
            self.etape = Etape::Echec;
        } else {
            self.curseur = dernier_fin + 1;
        }
    }

    fn caracteristiques(&mut self, pdu: &[u8], absent: bool) {
        let fin_plage = self.plage.map_or(0, |p| p.1);
        if absent {
            return self.passe_aux_descripteurs();
        }
        if pdu[0] != OP_LIT_PAR_TYPE_REP || pdu.len() < 2 {
            self.etape = Etape::Echec;
            return;
        }
        let lg = pdu[1] as usize;
        let mut dernier = 0;
        for e in pdu[2..].chunks_exact(lg.max(1)) {
            if lg == 7 {
                dernier = u16le(e, 0);
                self.cars.push(Car { uuid: u16le(e, 5), valeur: u16le(e, 3), cccd: None });
            }
        }
        if dernier < self.curseur || self.cars.len() > CARACTERISTIQUES_MAX {
            self.etape = Etape::Echec;
        } else if dernier >= fin_plage {
            self.passe_aux_descripteurs();
        } else {
            self.curseur = dernier + 1;
        }
    }

    fn passe_aux_descripteurs(&mut self) {
        self.etape = Etape::Descripteurs;
        self.curseur = self.plage.map_or(1, |p| p.0);
    }

    fn descripteurs(&mut self, pdu: &[u8], absent: bool) {
        let fin_plage = self.plage.map_or(0, |p| p.1);
        let mut dernier = 0;
        if !absent {
            if pdu[0] != OP_TROUVE_INFO_REP || pdu.len() < 2 || pdu[1] != 1 {
                self.etape = Etape::Echec;
                return;
            }
            for e in pdu[2..].chunks_exact(4) {
                let (h, u) = (u16le(e, 0), u16le(e, 2));
                dernier = h;
                if u == UUID_CCCD {
                    // Le CCCD appartient a la derniere caracteristique dont la valeur le precede.
                    if let Some(c) = self.cars.iter_mut().filter(|c| c.valeur < h).max_by_key(|c| c.valeur) {
                        c.cccd = Some(h);
                    }
                }
            }
        }
        if !absent && dernier < self.curseur {
            self.etape = Etape::Echec;
        } else if absent || dernier >= fin_plage {
            self.configure();
        } else {
            self.curseur = dernier + 1;
        }
    }

    /// Mode amorcage (si annonce) et notifications des rapports clavier/souris.
    fn configure(&mut self) {
        let mut a_ecrire = Vec::new();
        for c in &self.cars {
            if c.uuid == UUID_MODE_PROTOCOLE {
                // WRITE_CMD sans reponse : protocole d'amorcage (0).
                let mut v = alloc::vec![OP_ECRIT_CMD];
                v.extend_from_slice(&c.valeur.to_le_bytes());
                v.push(0);
                a_ecrire.push(v);
            }
        }
        // Les WRITE_CMD ne demandent pas de reponse : on ne garde que les WRITE_REQ.
        let mut reqs = Vec::new();
        for c in &self.cars {
            if matches!(c.uuid, UUID_CLAVIER_AMORCAGE_ENTREE | UUID_SOURIS_AMORCAGE_ENTREE) {
                if let Some(h) = c.cccd {
                    let mut v = alloc::vec![OP_ECRIT_REQ];
                    v.extend_from_slice(&h.to_le_bytes());
                    v.extend_from_slice(&[0x01, 0x00]);
                    reqs.push(v);
                }
            }
        }
        self.commandes_sans_reponse = a_ecrire;
        self.a_ecrire = reqs;
        self.etape = if self.a_ecrire.is_empty() { Etape::Echec } else { Etape::Configuration };
    }
}
