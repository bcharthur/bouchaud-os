use aes_kw::KekAes128;
use wifi_hote::connexion::*;
use wifi_hote::eapol;
use wifi_hote::proto::CommandeOwned;
use wifi_hote::wpa;

const STA: [u8; 6] = [0x02, 0xbb, 0, 0, 0, 2];
const AP: [u8; 6] = [0x02, 0xaa, 0, 0, 0, 1];
const ANONCE: [u8; 32] = [0xA1; 32];
const SNONCE: [u8; 32] = [0x5E; 32];

fn params(pmk: Option<[u8; 32]>) -> Params {
    Params { mac: STA, bssid: AP, ssid: b"MonReseau".to_vec(), canal: 6, bande_24: true, rx_valides: 3, intervalle_balise: 100, pmk, rsn_ap: eapol::ie_rsn_wpa2_psk(), snonce: SNONCE, reprise: false }
}

fn pmk() -> [u8; 32] { wpa::pmk(b"MotDePasseWPA2", b"MonReseau") }

#[derive(Default)]
struct Trace {
    commandes: Vec<(u8, u8)>,
    gestion: Vec<Vec<u8>>,
    eapol: Vec<Vec<u8>>,
    cles: Vec<Vec<u8>>,
    connecte: bool,
    echec: Option<&'static str>,
    file_tx: bool,
}

fn range(c: &mut Connexion, trace: &mut Trace, acts: Vec<Action>) -> Vec<Evt> {
    let mut suite = Vec::new();
    for a in acts {
        match a {
            Action::Commande(CommandeOwned { groupe, opcode, charge, .. }) => {
                trace.commandes.push((groupe, opcode));
                if opcode == 0x17 && groupe == 1 { trace.cles.push(charge); }
                suite.push(Evt::Reponse(if opcode == 0x18 { 1 } else { 0 }));
            }
            Action::CreeFileTx => { trace.file_tx = true; suite.push(Evt::FileTxPrete); }
            Action::TrameGestion(t) => trace.gestion.push(t),
            Action::TrameEapol(t) => trace.eapol.push(t),
            Action::Connecte => trace.connecte = true,
            Action::Echec(m) => trace.echec = Some(m),
        }
    }
    let _ = c;
    suite
}

fn pompe(c: &mut Connexion, t: &mut Trace, e: Evt) {
    let mut file = vec![e];
    while let Some(e) = file.pop() {
        let a = c.evt(e);
        let mut s = range(c, t, a);
        s.reverse();
        file.extend(s);
    }
}

fn rep_auth(statut: u16) -> Vec<u8> {
    let mut r = vec![0xb0, 0, 0, 0];
    r.extend_from_slice(&STA); r.extend_from_slice(&AP); r.extend_from_slice(&AP);
    r.extend_from_slice(&[0, 0, 0, 0, 2, 0]);
    r.extend_from_slice(&statut.to_le_bytes());
    r
}

fn rep_assoc(statut: u16, aid: u16) -> Vec<u8> {
    let mut r = vec![0x10, 0, 0, 0];
    r.extend_from_slice(&STA); r.extend_from_slice(&AP); r.extend_from_slice(&AP);
    r.extend_from_slice(&[0, 0, 0x31, 0x04]);
    r.extend_from_slice(&statut.to_le_bytes());
    r.extend_from_slice(&(aid | 0xc000).to_le_bytes());
    r
}

#[test]
fn un_reseau_ouvert_se_connecte_apres_authentification_et_association() {
    let mut c = Connexion::new(params(None));
    let mut t = Trace::default();
    pompe(&mut c, &mut t, Evt::Demarre);
    assert_eq!(t.commandes, vec![(1, 0x08), (5, 0x08), (1, 0x28), (1, 0x2b), (1, 0x18), (3, 0x05)], "phy, chaines (RLC), mac, liaison, station, protection");
    assert!(t.file_tx);
    assert_eq!(t.gestion.len(), 1);
    assert_eq!(t.gestion[0][0], 0xb0);
    pompe(&mut c, &mut t, Evt::Gestion(rep_auth(0)));
    assert_eq!(t.gestion.len(), 2);
    assert_eq!(t.gestion[1][0], 0x00, "requete d'association");
    assert!(!t.gestion[1].windows(2).any(|w| w == [48, 20]), "pas d'IE RSN sur un reseau ouvert");
    pompe(&mut c, &mut t, Evt::Gestion(rep_assoc(0, 7)));
    assert_eq!(c.aid(), 7);
    assert_eq!(*t.commandes.last().unwrap(), (1, 0x28), "contexte MAC mis a jour : associe");
    assert!(t.connecte && c.etat == Etat::Connecte);
}

#[test]
fn un_refus_d_authentification_ou_d_association_arrete_la_connexion() {
    let mut c = Connexion::new(params(None));
    let mut t = Trace::default();
    pompe(&mut c, &mut t, Evt::Demarre);
    pompe(&mut c, &mut t, Evt::Gestion(rep_auth(13)));
    assert_eq!(t.echec, Some("authentification refusee par le point d'acces"));
    assert!(!t.connecte);
    let mut c = Connexion::new(params(None));
    let mut t = Trace::default();
    pompe(&mut c, &mut t, Evt::Demarre);
    pompe(&mut c, &mut t, Evt::Gestion(rep_auth(0)));
    pompe(&mut c, &mut t, Evt::Gestion(rep_assoc(17, 0)));
    assert_eq!(t.echec, Some("association refusee par le point d'acces"));
}

#[test]
fn un_refus_du_firmware_pendant_la_configuration_arrete_la_connexion() {
    let mut c = Connexion::new(params(None));
    let mut t = Trace::default();
    let a = c.evt(Evt::Demarre);
    range(&mut c, &mut t, a);
    let a = c.evt(Evt::Reponse(0xdead));
    range(&mut c, &mut t, a);
    assert_eq!(c.etat, Etat::Echec);
    assert_eq!(t.echec, Some("le firmware a refuse une commande de connexion"));
}

#[test]
fn wpa2_derive_les_cles_envoie_le_message_4_puis_installe_les_cles() {
    let mut c = Connexion::new(params(Some(pmk())));
    let mut t = Trace::default();
    pompe(&mut c, &mut t, Evt::Demarre);
    pompe(&mut c, &mut t, Evt::Gestion(rep_auth(0)));
    assert!(t.gestion[1].windows(2).any(|w| w == [48, 20]), "IE RSN WPA2-PSK dans la requete");
    pompe(&mut c, &mut t, Evt::Gestion(rep_assoc(0, 3)));
    assert!(!t.connecte && c.etat == Etat::Eapol);
    // Message 1 -> message 2.
    let m1 = eapol::construit_pour_banc(eapol::INFO_MSG1, 1, &ANONCE, &[], None);
    pompe(&mut c, &mut t, Evt::Eapol(m1));
    assert_eq!(t.eapol.len(), 1);
    // Message 3 (cote AP, memes primitives).
    let ptk = wpa::ptk(&pmk(), &AP, &STA, &ANONCE, &SNONCE);
    let (kck, kek): ([u8; 16], [u8; 16]) = (ptk[0..16].try_into().unwrap(), ptk[16..32].try_into().unwrap());
    let mut clair = eapol::ie_rsn_wpa2_psk();
    clair.extend_from_slice(&[0xdd, 22, 0x00, 0x0f, 0xac, 0x01, 1, 0]);
    clair.extend_from_slice(&[0x66; 16]);
    while clair.len() % 8 != 0 { clair.push(0xdd); if clair.len() % 8 != 0 { clair.push(0); } }
    let mut enveloppe = vec![0u8; clair.len() + 8];
    KekAes128::from(kek).wrap(&clair, &mut enveloppe).unwrap();
    let m3 = eapol::construit_pour_banc(eapol::INFO_MSG3, 2, &ANONCE, &enveloppe, Some(&kck));
    pompe(&mut c, &mut t, Evt::Eapol(m3));
    assert_eq!(t.eapol.len(), 2, "message 4 emis");
    assert!(t.cles.is_empty(), "aucune cle installee avant le depart du message 4");
    pompe(&mut c, &mut t, Evt::EapolEnvoye);
    assert_eq!(t.cles.len(), 2, "PTK puis GTK");
    assert_eq!(&t.cles[0][4..20], &ptk[32..48], "TK pairwise");
    assert_eq!(t.cles[0][1], 0, "offset 0 = pairwise");
    assert_eq!((&t.cles[1][4..20], t.cles[1][1]), (&[0x66u8; 16][..], 1), "GTK, offset 1");
    assert!(t.connecte && c.etat == Etat::Connecte);
}

#[test]
fn une_trame_eapol_forgee_est_ignoree_sans_casser_la_connexion() {
    let mut c = Connexion::new(params(Some(pmk())));
    let mut t = Trace::default();
    pompe(&mut c, &mut t, Evt::Demarre);
    pompe(&mut c, &mut t, Evt::Gestion(rep_auth(0)));
    pompe(&mut c, &mut t, Evt::Gestion(rep_assoc(0, 3)));
    pompe(&mut c, &mut t, Evt::Eapol(vec![1, 2, 3]));
    assert!(t.eapol.is_empty() && t.echec.is_none() && c.etat == Etat::Eapol);
}

#[test]
fn une_desauthentification_demonte_station_liaison_et_contexte_mac_dans_l_ordre() {
    let mut c = Connexion::new(params(None));
    let mut t = Trace::default();
    pompe(&mut c, &mut t, Evt::Demarre);
    pompe(&mut c, &mut t, Evt::Gestion(rep_auth(0)));
    pompe(&mut c, &mut t, Evt::Gestion(rep_assoc(0, 7)));
    assert!(t.connecte);
    t.commandes.clear();
    pompe(&mut c, &mut t, Evt::Perdue);
    assert_eq!(t.commandes, vec![(1, 0x19), (1, 0x2b), (1, 0x28)], "retrait de la station, de la liaison puis du contexte MAC");
    assert_eq!(t.echec, Some("connexion perdue"));
    assert_eq!(c.etat, Etat::Perdue);
}

#[test]
fn la_reconnexion_reutilise_le_contexte_phy_et_la_file_d_emission() {
    let mut p = params(None);
    p.reprise = true;
    let mut c = Connexion::new(p);
    let mut t = Trace::default();
    pompe(&mut c, &mut t, Evt::Demarre);
    // Phy en MODIFY (action 2), pas de creation de file : l'authentification part directement.
    assert!(!t.file_tx, "la file d'emission existe deja");
    assert_eq!(t.gestion.len(), 1);
    assert_eq!(t.gestion[0][0], 0xb0);
}
