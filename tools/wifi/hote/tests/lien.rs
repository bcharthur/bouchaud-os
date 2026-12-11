use std::collections::VecDeque;
use wifi_hote::hci::Transport;
use wifi_hote::l2cap::{self, Reassemblage};
use wifi_hote::lien::*;
use wifi_hote::smp;

const PAIR: [u8; 6] = [9, 8, 7, 6, 5, 4];
const LOCALE: [u8; 6] = [1, 2, 3, 4, 5, 6];
const H: u16 = 0x0040;

/// Controleur + peripherique simules : repond aux commandes HCI et joue le role de repondeur SMP.
#[derive(Default)]
struct Sim {
    evts: VecDeque<Vec<u8>>,
    acl: VecDeque<Vec<u8>>,
    reass: Reassemblage,
    commandes: Vec<u16>,
    stk_recu: Option<[u8; 16]>,
    preq: [u8; 7],
    pres: [u8; 7],
    mconf: [u8; 16],
    salea: [u8; 16],
    requetes_att: Vec<Vec<u8>>,
    refuse_connexion: bool,
    stk_attendu: Option<[u8; 16]>,
}

impl Sim {
    fn envoie_vers_hote(&mut self, cid: u16, charge: &[u8]) {
        for t in l2cap::encode(H, cid, charge, 27) { self.acl.push_back(t); }
    }
}

impl Transport for Sim {
    fn envoie_commande(&mut self, o: &[u8]) -> bool {
        let op = u16::from_le_bytes([o[0], o[1]]);
        self.commandes.push(op);
        match op {
            OP_LE_CREER_CONNEXION => {
                if self.refuse_connexion { self.evts.push_back(vec![0x0F, 4, 0x0C, 1, 0x0D, 0x20]); }
                else { self.evts.push_back(vec![0x3E, 19, 0x01, 0, H as u8, (H >> 8) as u8, 0, 0, 1, 2, 3, 4, 5, 6]); }
            }
            OP_LE_DEMARRE_CHIFFREMENT => {
                let mut k = [0u8; 16];
                k.copy_from_slice(&o[3 + 2 + 8 + 2..3 + 2 + 8 + 2 + 16]);
                self.stk_recu = Some(k);
                self.evts.push_back(vec![0x08, 4, 0, H as u8, (H >> 8) as u8, 1]);
            }
            _ => {}
        }
        true
    }
    fn lit_evenement(&mut self) -> Option<Vec<u8>> { self.evts.pop_front() }
}

impl Liaison for Sim {
    fn envoie_acl(&mut self, trame: &[u8]) -> bool {
        let Some(sdu) = self.reass.recoit(trame) else { return true };
        let tk = [0u8; 16];
        match sdu.cid {
            l2cap::CID_SMP => match sdu.charge[0] {
                smp::OP_DEMANDE => {
                    self.preq.copy_from_slice(&sdu.charge);
                    self.pres = [smp::OP_REPONSE, 0x03, 0x00, 0x01, 16, 0x00, 0x01];
                    let p = self.pres;
                    self.envoie_vers_hote(l2cap::CID_SMP, &p);
                }
                smp::OP_CONFIRMATION => {
                    self.mconf.copy_from_slice(&sdu.charge[1..]);
                    self.salea = [0x77; 16];
                    // ia = adresse de l'initiateur (locale), ra = celle du repondeur (pair).
                    let mut p = vec![smp::OP_CONFIRMATION];
                    p.extend_from_slice(&smp::c1(&tk, &self.salea, &self.preq, &self.pres, 0, &LOCALE, 0, &PAIR));
                    self.envoie_vers_hote(l2cap::CID_SMP, &p);
                }
                smp::OP_ALEA => {
                    let mut m = [0u8; 16];
                    m.copy_from_slice(&sdu.charge[1..]);
                    assert_eq!(smp::c1(&tk, &m, &self.preq, &self.pres, 0, &LOCALE, 0, &PAIR), self.mconf, "confirmation de l'initiateur");
                    let mut p = vec![smp::OP_ALEA];
                    p.extend_from_slice(&self.salea);
                    self.envoie_vers_hote(l2cap::CID_SMP, &p);
                    self.stk_attendu = Some(smp::s1(&tk, &self.salea, &m));
                }
                _ => {}
            },
            l2cap::CID_ATT => self.requetes_att.push(sdu.charge),
            _ => {}
        }
        true
    }
    fn lit_acl(&mut self) -> Option<Vec<u8>> { self.acl.pop_front() }
}

#[test]
fn connexion_appairage_chiffrement_puis_decouverte_hogp() {
    let mut s = Sim::default();
    let mut l = connecte(&mut s, PAIR, 0, LOCALE, [0x11; 16], 10).expect("connexion");
    assert_eq!(l.handle, H);
    assert!(l.appaire(&mut s));
    let mut rapports = 0;
    for _ in 0..30 {
        if !l.pompe(&mut s, &mut |_| rapports += 1) { break; }
        if !s.requetes_att.is_empty() { break; }
    }
    assert_eq!(l.etat, Etat::Chiffre);
    assert_eq!(s.stk_recu, s.stk_attendu, "la meme STK des deux cotes");
    assert!(s.stk_recu.is_some());
    // Apres le chiffrement, la decouverte des services HID commence par une requete ATT.
    assert_eq!(s.requetes_att[0][0], 0x10, "Read By Group Type");
}

#[test]
fn un_refus_du_controleur_remonte() {
    let mut s = Sim { refuse_connexion: true, ..Default::default() };
    assert_eq!(connecte(&mut s, PAIR, 0, LOCALE, [0; 16], 5).err(), Some("connexion refusee par le controleur"));
    let mut s = Sim::default();
    s.evts.clear();
    // Sans reponse du tout : delai.
    struct Muet; 
    impl Transport for Muet { fn envoie_commande(&mut self, _: &[u8]) -> bool { true } fn lit_evenement(&mut self) -> Option<Vec<u8>> { None } }
    impl Liaison for Muet { fn envoie_acl(&mut self, _: &[u8]) -> bool { true } fn lit_acl(&mut self) -> Option<Vec<u8>> { None } }
    assert_eq!(connecte(&mut Muet, PAIR, 0, LOCALE, [0; 16], 5).err(), Some("pas de connexion (delai)"));
}

#[test]
fn une_deconnexion_arrete_la_liaison() {
    let mut s = Sim::default();
    let mut l = connecte(&mut s, PAIR, 0, LOCALE, [0x11; 16], 10).unwrap();
    s.evts.push_back(vec![0x05, 4, 0, H as u8, (H >> 8) as u8, 0x13]);
    assert!(!l.pompe(&mut s, &mut |_| {}));
    assert_eq!(l.etat, Etat::Echec("deconnecte"));
}
