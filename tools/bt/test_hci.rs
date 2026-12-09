//! Banc hote de la couche HCI Bluetooth contre un controleur SIMULE.
//!     rustc --edition 2021 --test -o /tmp/hci tools/bt/test_hci.rs && /tmp/hci
#[path = "../../src/drivers/bluetooth/hci.rs"]
mod hci;
use hci::*;
use std::collections::VecDeque;

/// Controleur simule : repond a chaque commande par un Command Complete, et
/// peut annoncer des peripheriques apres le scan.
struct Faux {
    evts: VecDeque<Vec<u8>>,
    vues: Vec<Vec<u8>>,
    refuse: Option<u16>,
    muet: bool,
    journal: Vec<u16>,
}

fn complete(opcode: u16, statut: u8, retour: &[u8]) -> Vec<u8> {
    let mut c = vec![1u8];
    c.extend_from_slice(&opcode.to_le_bytes());
    c.push(statut);
    c.extend_from_slice(retour);
    let mut v = vec![EVT_COMMAND_COMPLETE, c.len() as u8];
    v.extend(c);
    v
}

fn annonce(adr_msb: [u8; 6], rssi: i8, donnees: &[u8]) -> Vec<u8> {
    let mut c = vec![LE_ANNONCE, 1, 0, 0];
    for k in (0..6).rev() { c.push(adr_msb[k]); } // poids faible d'abord sur le fil
    c.push(donnees.len() as u8);
    c.extend_from_slice(donnees);
    c.push(rssi as u8);
    let mut v = vec![EVT_LE_META, c.len() as u8];
    v.extend(c);
    v
}

impl Transport for Faux {
    fn envoie_commande(&mut self, o: &[u8]) -> bool {
        let opcode = u16::from_le_bytes([o[0], o[1]]);
        assert_eq!(o[2] as usize, o.len() - 3, "longueur de commande coherente");
        self.journal.push(opcode);
        if self.muet { return true; }
        let statut = if self.refuse == Some(opcode) { 0x0C } else { 0 };
        let retour: Vec<u8> = match opcode {
            OP_LIRE_VERSION => vec![0x0B, 0x00, 0x00, 0x0B, 0x34, 0x12, 0x00, 0x00],
            OP_LIRE_ADRESSE => vec![0x66, 0x55, 0x44, 0x33, 0x22, 0x11],
            _ => vec![],
        };
        self.evts.push_back(complete(opcode, statut, &retour));
        if opcode == OP_LE_ACTIVE_SCAN && o[3] == 1 {
            for v in self.vues.clone() { self.evts.push_back(v); }
        }
        true
    }
    fn lit_evenement(&mut self) -> Option<Vec<u8>> { self.evts.pop_front() }
}

fn faux() -> Faux {
    Faux { evts: VecDeque::new(), vues: vec![], refuse: None, muet: false, journal: vec![] }
}

#[test]
fn la_commande_est_encodee_comme_la_specification() {
    assert_eq!(commande(OP_RESET, &[]), vec![0x03, 0x0C, 0x00]);
    assert_eq!(commande(OP_LE_ACTIVE_SCAN, &[1, 0]), vec![0x0C, 0x20, 0x02, 0x01, 0x00]);
}

#[test]
fn l_amorce_lit_version_et_adresse() {
    let mut t = faux();
    let infos = amorce(&mut t, 8).expect("amorce");
    assert_eq!(infos.version_hci, 0x0B);
    assert_eq!(infos.fabricant, 0x1234);
    assert_eq!(infos.adresse, [0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
    assert_eq!(t.journal, vec![OP_RESET, OP_LIRE_VERSION, OP_LIRE_ADRESSE]);
}

#[test]
fn un_refus_du_controleur_est_rapporte_avec_son_code() {
    let mut t = faux();
    t.refuse = Some(OP_LIRE_VERSION);
    assert_eq!(amorce(&mut t, 8), Err(Erreur::Refus(OP_LIRE_VERSION, 0x0C)));
}

#[test]
fn un_controleur_muet_donne_un_delai_pas_un_succes() {
    let mut t = faux();
    t.muet = true;
    assert_eq!(amorce(&mut t, 5), Err(Erreur::Delai(OP_RESET)));
}

#[test]
fn le_scan_rassemble_les_peripheriques_et_leurs_noms() {
    let mut t = faux();
    let nom = [7u8, 0x09, b'C', b'a', b's', b'q', b'u', b'e'];
    t.vues = vec![
        annonce([0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF], -70, &nom),
        annonce([0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF], -50, &[]),
        annonce([1, 2, 3, 4, 5, 6], -90, &[]),
    ];
    let vus = scanne(&mut t, 20).expect("scan");
    assert_eq!(vus.len(), 2);
    let casque = vus.iter().find(|v| v.adresse == [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]).unwrap();
    assert_eq!(casque.rssi, -50, "meilleur signal retenu");
    assert_eq!(casque.nom.as_deref(), Some(&b"Casque"[..]));
    // Le scan est arrete a la fin.
    assert_eq!(*t.journal.last().unwrap(), OP_LE_ACTIVE_SCAN);
}

#[test]
fn un_evenement_tronque_est_ignore_sans_panique() {
    assert!(decode(&[]).is_none());
    assert!(decode(&[EVT_COMMAND_COMPLETE, 9, 1]).is_none());
    assert!(decode(&[EVT_LE_META, 3, LE_ANNONCE, 1, 0]).is_none());
}
