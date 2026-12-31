//! Banc hote de la couche HCI Bluetooth contre un controleur SIMULE.
//!     rustc --edition 2021 --test -o /tmp/hci tools/bt/test_hci.rs && /tmp/hci
#[path = "../../src/drivers/bluetooth/choix.rs"]
mod choix;
#[path = "../../userland/services/bluetoothd/src/hci.rs"]
mod hci;
#[path = "../../userland/services/bluetoothd/src/intel.rs"]
mod intel;
#[path = "../../userland/services/bluetoothd/src/att.rs"]
mod att;
#[path = "../../src/drivers/usb/hid/decodage.rs"]
mod decodage;
#[path = "../../userland/services/bluetoothd/src/l2cap.rs"]
mod l2cap;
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
    assert_eq!(t.journal, vec![OP_RESET, OP_MASQUE_EVENEMENTS, OP_LIRE_VERSION, OP_LIRE_ADRESSE]);
    assert_eq!(MASQUE_EVENEMENTS[7] & 0x20, 0x20, "bit 61 : les annonces LE sont remontees");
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
fn une_foule_d_annonces_n_use_pas_l_attente() {
    let mut t = faux();
    // Trois cents appareils s'annoncent avant chaque reponse.
    for i in 0..300u16 { t.evts.push_back(annonce([0xC0, 0, 0, 0, (i >> 8) as u8, i as u8], -60, &[])); }
    assert!(amorce(&mut t, 5).is_ok());
    t.vues = (0..300u16).map(|i| annonce([0xC0, 0, 0, 0, (i >> 8) as u8, i as u8], -60, &[])).collect();
    assert_eq!(scanne(&mut t, 5, || true).unwrap().len(), 300);
    // Des annonces sans fin n'allongent pas l'ecoute.
    let reste = std::cell::Cell::new(10);
    assert_eq!(scanne(&mut t, 5, || reste.replace(reste.get() - 1) > 0).unwrap().len(), 10);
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
    let vus = scanne(&mut t, 20, || true).expect("scan");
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

// ─── Firmware Intel (.sfi) ────────────────────────────────────────────────

#[test]
fn un_sfi_synthetique_est_decoupe_en_secure_send() {
    let mut f = vec![0u8; intel::TAILLE_ENTETE];
    for i in 0..128 { f[i] = 1; }
    // 3 commandes de 3+1, 3+5 et 3+4 octets (4 | 8 | 7) + demarrage (3+4).
    for (op, pl) in [(0xFC8Eu16, vec![9u8]), (0xFC8E, vec![1, 2, 3, 4, 5]), (0xFC8E, vec![1, 2, 3, 4]),
                     (0xFC0E, vec![0x78, 0x56, 0x34, 0x12])] {
        f.extend_from_slice(&op.to_le_bytes()); f.push(pl.len() as u8); f.extend(pl);
    }
    let s = intel::Sfi::analyse(f).unwrap();
    assert_eq!((s.nb_commandes, s.param_demarrage), (4, 0x1234_5678));
    let cmds = s.commandes_secure_send();
    // CSS (128 -> 1 morceau de 128), cle (256 -> 2), signature (256 -> 2), puis les donnees.
    let types: Vec<u8> = cmds.iter().map(|c| c[3]).collect();
    assert_eq!(&types[..5], &[0, 3, 3, 2, 2]);
    assert!(types[5..].iter().all(|&t| t == 1));
    for c in &cmds {
        assert_eq!(u16::from_le_bytes([c[0], c[1]]), intel::OP_SECURE_SEND);
        assert!(c[2] as usize <= 1 + intel::MORCEAU_MAX && c[2] as usize == c.len() - 3);
    }
    assert_eq!(s.commande_demarrage(), vec![0x01, 0xFC, 8, 0, 1, 0, 1, 0x78, 0x56, 0x34, 0x12]);
}

#[test]
fn un_sfi_invalide_est_refuse() {
    assert_eq!(intel::Sfi::analyse(vec![0; 100]).err(), Some(intel::ErreurSfi::Court));
    let mut f = vec![0u8; intel::TAILLE_ENTETE];
    f.extend_from_slice(&[0x8E, 0xFC, 50, 1, 2]);
    assert!(matches!(intel::Sfi::analyse(f).err(), Some(intel::ErreurSfi::Troncature { .. })));
    let mut g = vec![0u8; intel::TAILLE_ENTETE];
    g.extend_from_slice(&[0x8E, 0xFC, 1, 7]);
    assert_eq!(intel::Sfi::analyse(g).err(), Some(intel::ErreurSfi::SansDemarrage));
}

#[test]
fn le_vrai_firmware_bluetooth_est_decoupe_et_recompose_sans_reste() {
    let Ok(chemin) = std::env::var("BO_SFI") else { eprintln!("NOT_RUN : BO_SFI absent"); return; };
    let octets = std::fs::read(chemin).unwrap();
    let total = octets.len();
    let s = intel::Sfi::analyse(octets.clone()).expect("vrai .sfi");
    // Compte exact par revision connue de `ibt-20-1-3.sfi` (taille du fichier).
    let attendu = match total {
        801_224 => 3234,
        800_036 => 3229, // paquet linux-firmware d'Ubuntu 24.04
        _ => panic!("revision inconnue de {} octets : relever son nombre de commandes", total),
    };
    assert_eq!(s.nb_commandes, attendu);
    println!("demarrage {:#x}", s.param_demarrage);
    let cmds = s.commandes_secure_send();
    // Recomposition : les donnees (type 1) bout a bout redonnent EXACTEMENT la charge.
    let mut donnees = Vec::new();
    for c in &cmds { if c[3] == intel::TYPE_DONNEES { donnees.extend_from_slice(&c[4..]); } }
    assert_eq!(donnees, octets[intel::TAILLE_ENTETE..], "aucun octet perdu ni ajoute ({} octets)", total);
    for c in &cmds { assert!(c.len() - 4 <= intel::MORCEAU_MAX); }
}

// ─── HID sur GATT (HOGP) contre un serveur GATT simule ─────────────────────

/// Serveur simule : un service HID (0x0010..0x001F) avec clavier et souris
/// d'amorcage, leurs CCCD et le mode de protocole.
struct Serveur {
    ecrits: Vec<(u16, Vec<u8>)>,
    cccd_actives: Vec<u16>,
}

impl Serveur {
    fn repond(&mut self, req: &[u8]) -> Vec<u8> {
        let u16at = |o: usize| u16::from_le_bytes([req[o], req[o + 1]]);
        let erreur = |op: u8, h: u16, code: u8| vec![att::OP_ERREUR, op, h as u8, (h >> 8) as u8, code];
        match req[0] {
            att::OP_LIT_PAR_GROUPE_REQ => {
                if u16at(1) <= 0x0001 {
                    // GAP (0x1800) puis HID (0x1812)
                    vec![att::OP_LIT_PAR_GROUPE_REP, 6, 1, 0, 0x0F, 0, 0x00, 0x18, 0x10, 0, 0x1F, 0, 0x12, 0x18]
                } else { erreur(req[0], u16at(1), att::ERR_ATTRIBUT_ABSENT) }
            }
            att::OP_LIT_PAR_TYPE_REQ => {
                // Deux pages : la premiere donne deux caracteristiques, la seconde la derniere.
                if u16at(1) <= 0x0010 {
                    vec![att::OP_LIT_PAR_TYPE_REP, 7,
                        0x11, 0, 0x1A, 0x12, 0, 0x22, 0x2A,   // clavier d'amorcage, valeur 0x12
                        0x14, 0, 0x1A, 0x15, 0, 0x33, 0x2A]   // souris d'amorcage, valeur 0x15
                } else if u16at(1) <= 0x0015 {
                    vec![att::OP_LIT_PAR_TYPE_REP, 7, 0x17, 0, 0x06, 0x18, 0, 0x4E, 0x2A] // mode de protocole
                } else { erreur(req[0], u16at(1), att::ERR_ATTRIBUT_ABSENT) }
            }
            att::OP_TROUVE_INFO_REQ => {
                if u16at(1) <= 0x0010 {
                    vec![att::OP_TROUVE_INFO_REP, 1, 0x11, 0, 0x03, 0x28, 0x12, 0, 0x22, 0x2A, 0x13, 0, 0x02, 0x29,
                         0x14, 0, 0x03, 0x28, 0x15, 0, 0x33, 0x2A, 0x16, 0, 0x02, 0x29]
                } else { erreur(req[0], u16at(1), att::ERR_ATTRIBUT_ABSENT) }
            }
            att::OP_ECRIT_REQ => {
                self.ecrits.push((u16at(1), req[3..].to_vec()));
                if req[3..] == [1, 0] { self.cccd_actives.push(u16at(1)); }
                vec![att::OP_ECRIT_REP]
            }
            op => panic!("requete inattendue {op:#x}"),
        }
    }
}

fn notification(h: u16, rapport: &[u8]) -> Vec<u8> {
    let mut v = vec![att::OP_NOTIFICATION, h as u8, (h >> 8) as u8];
    v.extend_from_slice(rapport);
    v
}

#[test]
fn le_client_decouvre_le_service_hid_configure_et_recoit_les_rapports() {
    let mut c = att::Hogp::new();
    let mut srv = Serveur { ecrits: vec![], cccd_actives: vec![] };
    let mut garde = 0;
    while let Some(req) = c.prochaine_requete() {
        garde += 1; assert!(garde < 40, "la decouverte ne converge pas");
        let rep = srv.repond(&req);
        assert!(c.recoit(&rep).is_empty());
    }
    assert!(c.actif() && !c.echec());
    assert_eq!(srv.cccd_actives, vec![0x13, 0x16], "notifications clavier puis souris");
    assert_eq!(c.commandes_sans_reponse, vec![vec![att::OP_ECRIT_CMD, 0x18, 0, 0]], "protocole d'amorcage");
    // Rapport clavier : touche 'a' (usage 0x04) puis relachement ; passe par le decodeur USB existant.
    let r = c.recoit(&notification(0x12, &[0, 0, 0x04, 0, 0, 0, 0, 0]));
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].genre, att::GenreRapport::Clavier);
    let mut etat = decodage::EtatClavier::default();
    let mut ev = [decodage::Evenement { code: 0, etendu: false, appui: false }; decodage::EVENEMENTS_MAX];
    let n = decodage::evenements_clavier(&mut etat, 0, &r[0].octets, &mut ev).unwrap();
    assert!(n >= 1 && ev[0].appui, "un appui de touche");
    // Rapport souris : bouton gauche, dx=5, dy=-3.
    let m = c.recoit(&notification(0x15, &[1, 5, 0xFD]));
    assert_eq!(m[0].genre, att::GenreRapport::Souris);
    let s = decodage::decode_souris(0, &m[0].octets).unwrap();
    assert_eq!((s.boutons, s.dx, s.dy), (1, 5, -3));
    // Une notification d'une autre caracteristique ne produit rien.
    assert!(c.recoit(&notification(0x40, &[1, 2, 3])).is_empty());
}

#[test]
fn sans_service_hid_ou_sans_cccd_la_decouverte_echoue_proprement() {
    let mut c = att::Hogp::new();
    c.prochaine_requete().unwrap();
    // Un seul service (GAP), puis plus rien.
    c.recoit(&[att::OP_LIT_PAR_GROUPE_REP, 6, 1, 0, 0x0F, 0, 0x00, 0x18]);
    c.prochaine_requete().unwrap();
    c.recoit(&[att::OP_ERREUR, 0x10, 0x10, 0, att::ERR_ATTRIBUT_ABSENT]);
    assert!(c.echec() && c.prochaine_requete().is_none());
    // Une reponse sans requete en vol est ignoree.
    assert!(c.recoit(&[att::OP_ECRIT_REP]).is_empty());
}

#[test]
fn la_version_de_l_ax200_se_lit_au_format_d_origine() {
    use intel::Mode;
    // plateforme 0x37, variante 0x14 (AX200), materiel 1, boot loader 0x06, firmware 3.
    let boot = [0x37, 0x14, 0x01, 0x06, 0x03, 0, 0, 0, 0];
    let v = intel::lit_version(&boot).unwrap();
    assert_eq!((v.variante, v.revision_materiel, v.mode, v.revision_firmware), (0x14, 1, Mode::BootLoader, 3));
    assert_eq!(v.fichier_sfi(), "ibt-20-1-3.sfi");
    let op = [0x37, 0x14, 0x01, 0x23, 0x03, 0, 0, 0, 0];
    assert_eq!(intel::lit_version(&op).unwrap().mode, Mode::Operationnel);
    assert_eq!(intel::lit_version(&boot[..8]), None, "tronquee");
    assert_eq!(intel::lit_version(&[0x38, 0x14, 1, 6, 3, 0, 0, 0, 0]), None, "autre plateforme");
    // Reponse reelle de l'AX200 du Trigkey, micrologiciel deja lance (2026-12-30).
    let champs = [0x10, 4, 0x30, 5, 0x10, 0, 0x11, 4, 0x32, 5, 0, 0, 0x12, 4, 0xf0, 0x37, 0x14, 0, 0x13, 4, 0x20, 0x37, 0x12, 0,
        0x15, 2, 0x11, 0x14, 0x16, 2, 1, 0, 0x17, 2, 0x87, 0x80, 0x18, 2, 0x29, 0, 0x1c, 1, 3, 0x1d, 2, 7, 0x1a, 0x1e, 1, 1,
        0x1f, 4, 0x53, 0xd2, 0, 0, 0x20, 1, 4, 0x21, 1, 4, 0x22, 1, 0xb0, 0x34, 0];
    let v = intel::lit_version(&champs).unwrap();
    assert_eq!((v.variante, v.mode), (0x14, Mode::Operationnel));
    assert_eq!(intel::lit_version(&champs[..41]), None, "champs tronques");
}

/// Boot loader simule : n'accepte le « secure send » que par le bulk, n'emet pas
/// de Command Complete au reset de demarrage et ne se reenumere pas.
#[derive(Default)]
struct Amorceur {
    attendus: usize,
    recus: usize,
    verdict: u8,
    muet_au_demarrage: bool,
    file: std::collections::VecDeque<Vec<u8>>,
    par_controle: Vec<u16>,
}

impl hci::Transport for Amorceur {
    fn envoie_commande(&mut self, o: &[u8]) -> bool {
        let op = u16::from_le_bytes([o[0], o[1]]);
        self.par_controle.push(op);
        if op == intel::OP_RESET_INTEL && !self.muet_au_demarrage {
            self.file.push_back(vec![0xFF, 2, intel::SOUS_EVT_DEMARRE, 0]);
        }
        true
    }
    fn lit_evenement(&mut self) -> Option<Vec<u8>> { self.file.pop_front() }
}

impl intel::TransportAmorce for Amorceur {
    fn envoie_secure_send(&mut self, _c: &[u8]) -> bool {
        self.recus += 1;
        self.file.push_back(vec![0x0E, 4, 1, 0x09, 0xFC, 0]);
        if self.recus == self.attendus {
            self.file.push_back(vec![0xFF, 5, intel::SOUS_EVT_FIN_CHARGEMENT, self.verdict, 0x09, 0xFC, 0]);
        }
        true
    }
}

fn sfi_court() -> intel::Sfi {
    let mut f = vec![0u8; intel::TAILLE_ENTETE];
    f.extend_from_slice(&[0x0E, 0xFC, 5, 0x78, 0x56, 0x34, 0x12, 0]);
    intel::Sfi::analyse(f).unwrap()
}

#[test]
fn le_firmware_part_par_bulk_puis_demarre_sur_les_evenements_constructeur() {
    let s = sfi_court();
    let n = s.commandes_secure_send().len();
    let mut a = Amorceur { attendus: n, ..Default::default() };
    assert_eq!(intel::charge(&mut a, &s, 10), Ok(n));
    assert_eq!(a.recus, n);
    assert_eq!(a.par_controle, vec![intel::OP_RESET_INTEL], "seul le reset passe par le controle");
}

#[test]
fn les_echecs_du_chargement_sont_distingues() {
    use intel::ErreurChargement as E;
    let s = sfi_court();
    let n = s.commandes_secure_send().len();
    let mut a = Amorceur { attendus: n, verdict: 3, ..Default::default() };
    assert_eq!(intel::charge(&mut a, &s, 10), Err(E::Rejete { resultat: 3 }));
    assert!(a.par_controle.is_empty(), "on ne demarre pas une image rejetee");
    let mut a = Amorceur { attendus: n + 1, ..Default::default() };
    assert_eq!(intel::charge(&mut a, &s, 10), Err(E::SansVerdict));
    let mut a = Amorceur { attendus: n, muet_au_demarrage: true, ..Default::default() };
    assert_eq!(intel::charge(&mut a, &s, 10), Err(E::PasDeDemarrage));
}

#[test]
fn l2cap_fragmente_et_reassemble_une_sdu() {
    let charge: Vec<u8> = (0..100u8).collect();
    let trames = l2cap::encode(0x0040, l2cap::CID_ATT, &charge, 27);
    assert!(trames.len() > 1);
    // Premiere trame : debut (PB = 2) ; les suivantes : continuation (PB = 1).
    assert_eq!(u16::from_le_bytes([trames[0][0], trames[0][1]]) >> 12 & 3, 2);
    assert_eq!(u16::from_le_bytes([trames[1][0], trames[1][1]]) >> 12 & 3, 1);
    let mut r = l2cap::Reassemblage::new();
    let mut sdu = None;
    for t in &trames { sdu = r.recoit(t).or(sdu); }
    let sdu = sdu.expect("sdu");
    assert_eq!((sdu.handle, sdu.cid, sdu.charge), (0x0040, l2cap::CID_ATT, charge));
}

#[test]
fn l2cap_refuse_une_suite_orpheline_ou_une_sdu_trop_longue() {
    let mut r = l2cap::Reassemblage::new();
    // Continuation sans debut.
    assert!(r.recoit(&[0x40, 0x10, 2, 0, 9, 9]).is_none());
    // Debut annoncant 2 octets mais en portant 3.
    assert!(r.recoit(&[0x40, 0x20, 7, 0, 2, 0, 4, 0, 1, 2, 3]).is_none());
    // Trame ACL tronquee.
    assert!(r.recoit(&[0x40, 0x20, 9]).is_none());
}

/// Controleur qui refuse `Read Version` avec parametre, et la refuse sans
/// parametre tant qu'il n'a pas vu `HCI Reset` si `exige_reset`.
struct Capricieux {
    exige_reset: bool,
    /// Ne connait pas du tout la commande d'Intel.
    jamais: bool,
    reset_vu: bool,
    recues: Vec<Vec<u8>>,
    evenements: VecDeque<Vec<u8>>,
}

impl hci::Transport for Capricieux {
    fn envoie_commande(&mut self, c: &[u8]) -> bool {
        self.recues.push(c.to_vec());
        let opcode = u16::from_le_bytes([c[0], c[1]]);
        let (statut, retour): (u8, &[u8]) = match (opcode, c[2]) {
            (0x0C03, _) => { self.reset_vu = true; (0, &[]) }
            (0x1001, _) => (0, &[9, 0, 0, 9, 2, 0, 0, 0]),
            (0xFC05, 0) if !self.jamais && (!self.exige_reset || self.reset_vu) => (0, &[0x37, 0x14, 0, 0, 0x06, 0, 0, 0, 0]),
            _ => (1, &[]),
        };
        let mut e = vec![0x0E, 4 + retour.len() as u8, 1, c[0], c[1], statut];
        e.extend_from_slice(retour);
        self.evenements.push_back(e);
        true
    }
    fn lit_evenement(&mut self) -> Option<Vec<u8>> { self.evenements.pop_front() }
}

#[test]
fn la_version_est_lue_sous_la_forme_que_le_controleur_accepte() {
    for exige_reset in [false, true] {
        let mut c = Capricieux { exige_reset, jamais: false, reset_vu: false, recues: vec![], evenements: VecDeque::new() };
        let v = intel::demande_version(&mut c, 4).expect("version");
        assert_eq!(v[..2], [0x37, 0x14]);
        assert_eq!(c.recues[0], [0x05, 0xFC, 1, 0xFF], "la forme de Linux d'abord");
        assert_eq!(c.reset_vu, exige_reset, "reset seulement s'il le faut");
    }
}

#[test]
fn un_controleur_qui_ignore_la_commande_intel_mais_parle_hci_est_identifie() {
    let mut c = Capricieux { exige_reset: false, jamais: true, reset_vu: false, recues: vec![], evenements: VecDeque::new() };
    match intel::sonde(&mut c, 4).expect("sonde") {
        intel::Sonde::Standard { fabricant, refus_intel } => {
            assert_eq!(fabricant, 2);
            assert!(refus_intel.contains("apres reset"));
        }
        intel::Sonde::Intel(_) => panic!("la commande Intel n'existe pas"),
    }
}

#[test]
fn la_puce_intel_integree_passe_avant_une_cle_usb() {
    // Trigkey, physique 2026-12-10 : la cle TP-Link (Realtek) est enumeree
    // avant l'AX200 integree, et recevait les commandes Intel.
    let (cle, intel_) = (0x2357_0604, 0x8087_0029);
    assert!(choix::preferer(0, cle), "faute de mieux");
    assert!(choix::preferer(cle, intel_));
    assert!(!choix::preferer(intel_, cle));
    assert!(choix::preferer(intel_, intel_), "re-enumeration apres chargement du firmware");
}

#[test]
fn le_service_n_obtient_que_des_firmwares_bluetooth() {
    assert!(choix::firmware_permis(b"ibt-20-1-3.sfi"));
    for non in [&b"ibt-../../../etc/ombre.sfi"[..], b"ibt-20/1.sfi", b"iwlwifi-cc.ucode", b"/ibt-20-1-3.sfi", b"ibt-20-1-3.sfi\0", b"ibt-.sf", b""] {
        assert!(!choix::firmware_permis(non), "{non:?}");
    }
}
