//! Banc hote de l'enceinte Bluetooth : l'automate complet contre une enceinte
//! SIMULEE, de la recherche au flux.
//!     rustc --edition 2021 --test -o /tmp/enceinte tools/bt/test_enceinte.rs && /tmp/enceinte
#[path = "../../userland/services/bluetoothd/src/enceinte.rs"]
mod enceinte;
#[path = "../../userland/services/bluetoothd/src/hci.rs"]
mod hci;
#[path = "../../userland/services/bluetoothd/src/l2cap.rs"]
mod l2cap;
#[path = "../../userland/services/bluetoothd/src/sbc.rs"]
mod sbc;
use enceinte::*;

const PAIR: [u8; 6] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
const FIL: [u8; 6] = [0x66, 0x55, 0x44, 0x33, 0x22, 0x11];
const CLE: [u8; 16] = [7; 16];

fn evt(code: u8, c: &[u8]) -> Vec<u8> { [&[code, c.len() as u8], c].concat() }

/// L'enceinte et son controleur, avec leurs travers reglables.
struct Fausse {
    retenue: Option<[u8; 16]>,
    refuse_appairage: bool,
    taille_cle: u8,
    sans_reponse: bool,
    codec: [u8; 4],
    points: Vec<u8>,
    mtu: u16,
    sans_accuse: bool,
    paquets: Vec<Vec<u8>>,
    journal: Vec<u16>,
    canaux: u16,
    recus: l2cap::Reassemblage,
}

impl Fausse {
    fn neuve() -> Self {
        Fausse { retenue: None, refuse_appairage: false, taille_cle: 16, sans_reponse: false, codec: [0xFF, 0xFF, 2, 53], points: vec![4, 0x08], mtu: 895,
            sans_accuse: false, paquets: vec![], journal: vec![], canaux: 0x80, recus: l2cap::Reassemblage::new() }
    }

    fn sdu(cid: u16, c: &[u8]) -> Vec<Result<Vec<u8>, Vec<u8>>> { l2cap::encode(0x2A, cid, c, 48).into_iter().map(Err).collect() }

    /// Reponses : `Ok` evenement, `Err` trame ACL.
    fn commande(&mut self, m: &[u8]) -> Vec<Result<Vec<u8>, Vec<u8>>> {
        let op = u16::from_le_bytes([m[0], m[1]]);
        self.journal.push(op);
        let avec = |s: &[u8]| [&FIL[..], s].concat();
        let e = |v: Vec<Vec<u8>>| v.into_iter().map(Ok).collect::<Vec<_>>();
        match op {
            0x0405 if self.sans_reponse => e(vec![evt(0x03, &[&[4, 0, 0][..], &FIL, &[1, 0]].concat())]),
            0x0405 => { assert_eq!(&m[3..9], &FIL); e(vec![evt(0x0F, &[0, 1, 5, 4]), evt(0x03, &[&[0, 0x2A, 0][..], &FIL, &[1, 0]].concat())]) }
            0x0411 => e(vec![evt(0x17, &FIL)]),
            0x040B if self.retenue.is_some_and(|k| k == m[9..25]) => e(vec![evt(0x06, &[0, 0x2A, 0])]),
            0x040B => e(vec![evt(0x06, &[6, 0x2A, 0])]),
            0x040C if self.refuse_appairage => e(vec![evt(0x06, &[5, 0x2A, 0])]),
            0x040C => e(vec![evt(0x31, &FIL)]),
            0x042B => { assert_eq!(&m[9..], &[3, 0, 4]); e(vec![evt(0x33, &avec(&[1, 2, 3, 0]))]) }
            0x042C => { self.retenue = Some(CLE); e(vec![evt(0x36, &[&[0][..], &FIL].concat()), evt(0x18, &avec(&[&CLE[..], &[4]].concat())), evt(0x06, &[0, 0x2A, 0])]) }
            0x0413 => e(vec![evt(0x08, &[0, 0x2A, 0, 1])]),
            0x1408 => e(vec![evt(0x0E, &[1, 0x08, 0x14, 0, 0x2A, 0, self.taille_cle])]),
            _ => vec![],
        }
    }

    fn acl(&mut self, t: &[u8]) -> Vec<Result<Vec<u8>, Vec<u8>>> {
        let mut r = if self.sans_accuse { vec![] } else { vec![Ok(evt(0x13, &[1, 0x2A, 0, 1, 0]))] };
        let Some(s) = self.recus.recoit(t) else { return r };
        let signal = |code: u8, id: u8, c: &[u8]| Self::sdu(1, &[&[code, id, c.len() as u8, 0], c].concat());
        match s.cid {
            1 => {
                let (code, id, c) = (s.charge[0], s.charge[1], &s.charge[4..]);
                match code {
                    2 => {
                        assert_eq!(&c[..2], &[0x19, 0]);
                        self.canaux += 1;
                        let d = self.canaux.to_le_bytes();
                        // D'abord « en attente », puis accepte, comme une vraie enceinte.
                        r.extend(signal(3, id, &[0, 0, c[2], c[3], 1, 0, 0, 0]));
                        r.extend(signal(3, id, &[d[0], d[1], c[2], c[3], 0, 0, 0, 0]));
                        // Puis elle regle le canal, et demande un annuaire que nous n'avons pas.
                        let m = self.mtu.to_le_bytes();
                        r.extend(signal(4, 90, &[c[2], c[3], 0, 0, 1, 2, m[0], m[1]]));
                        r.extend(signal(2, 91, &[1, 0, 0x55, 0]));
                    }
                    4 => { let l = if u16::from_le_bytes([c[0], c[1]]) == 0x81 { 0x40 } else { 0x41 }; r.extend(signal(5, id, &[l, 0, 0, 0, 0, 0])); }
                    3 => assert_eq!(&c[2..6], &[0x55, 0, 2, 0], "un canal non prevu est refuse"),
                    _ => {}
                }
            }
            0x81 => {
                let (t, s, c) = (s.charge[0], s.charge[1], &s.charge[2..]);
                if t & 3 != 0 { return r; }
                let corps = match s {
                    1 => self.points.clone(),
                    2 => [&[1, 0, 7, 6, 0, 0][..], &self.codec, &[8, 0]].concat(),
                    3 => { assert_eq!(&c[2..], &[1, 0, 7, 6, 0, 0, 0x11, 0x15, 2, self.codec[3].min(51)]); vec![] }
                    _ => vec![],
                };
                r.extend(Self::sdu(0x40, &[&[t | 2, s][..], &corps].concat()));
            }
            0x82 => self.paquets.push(s.charge),
            _ => panic!("canal {:#x}", s.cid),
        }
        r
    }

    fn converse(&mut self, e: &mut Enceinte) {
        for _ in 0..500 {
            let Some(envoi) = e.envoi() else { return };
            let r = match envoi { Envoi::Commande(m) => self.commande(&m), Envoi::Acl(t) => self.acl(&t) };
            for r in r { match r { Ok(v) => e.evenement(&v), Err(t) => e.acl(&t) } }
        }
        panic!("l'echange ne finit pas");
    }
}

const TAILLES: [u8; 7] = [0xFD, 3, 0x40, 4, 0, 1, 0];

fn va(f: &mut Fausse, cle: Option<[u8; 16]>) -> Enceinte {
    let mut e = Enceinte::appelle(PAIR, cle, &TAILLES);
    f.converse(&mut e);
    e
}

#[test]
fn une_enceinte_inconnue_s_apparie_et_joue() {
    let mut f = Fausse::neuve();
    let mut e = va(&mut f, None);
    assert_eq!(e.etat, Etat::Joue);
    assert_eq!(e.cle_neuve, Some(CLE));
    let n = e.par_paquet();
    assert_eq!((n, e.bitpool()), (7, 51));
    let mut c = sbc::Codeur::new(e.bitpool());
    for _ in 0..3 {
        let mut s = Vec::new();
        for _ in 0..n { c.code(&[], &mut s); }
        e.joue(&s, n);
        f.converse(&mut e);
    }
    assert_eq!(f.paquets.len(), 3);
    for (i, p) in f.paquets.iter().enumerate() {
        assert!(p.len() <= 895);
        assert_eq!(&p[..4], &[0x80, 0x60, 0, i as u8]);
        assert_eq!(u32::from_be_bytes(p[4..8].try_into().unwrap()), (i * n * 128) as u32);
        assert_eq!((p[12] as usize, p[13]), (n, 0x9C));
    }
}

#[test]
fn la_cle_retenue_evite_l_appairage() {
    let mut f = Fausse::neuve();
    f.retenue = Some(CLE);
    let e = va(&mut f, Some(CLE));
    assert_eq!((e.etat, e.cle_neuve, e.cle_perimee), (Etat::Joue, None, false));
    assert!(!f.journal.contains(&0x042C));
}

#[test]
fn une_cle_perimee_est_remplacee() {
    let mut f = Fausse::neuve();
    let e = va(&mut f, Some([1; 16]));
    assert_eq!((e.etat, e.cle_neuve, e.cle_perimee), (Etat::Joue, Some(CLE), false));
}

#[test]
fn une_cle_trop_courte_arrete_tout_avant_la_premiere_donnee() {
    for (taille, passe) in [(1, false), (6, false), (7, true), (16, true)] {
        let mut f = Fausse::neuve();
        (f.retenue, f.taille_cle) = (Some(CLE), taille);
        let e = va(&mut f, Some(CLE));
        assert!(f.journal.contains(&0x1408));
        assert_eq!(e.etat == Etat::Joue, passe, "{taille} octets : {:?}", e.etat);
        assert_eq!(f.canaux > 0x80, passe, "aucun canal ne s'ouvre");
    }
}

#[test]
fn chaque_refus_a_son_message_et_ne_boucle_pas() {
    let echec = |f: &mut Fausse, k| match va(f, k).etat { Etat::Echec(m) => m, e => panic!("{e:?}") };
    let mut f = Fausse::neuve();
    f.sans_reponse = true;
    assert!(echec(&mut f, None).contains("ne r\u{e9}pond pas"));
    let mut f = Fausse::neuve();
    f.refuse_appairage = true;
    assert!(echec(&mut f, Some([1; 16])).contains("mode appairage"));
    for (points, codec) in [(vec![], [0xFF; 4]), (vec![4, 0], [0xFF, 0xFF, 2, 53]), (vec![6, 8], [0xFF, 0xFF, 2, 53]), (vec![4, 8, 8, 8], [0x22, 0xFF, 2, 53])] {
        let mut f = Fausse::neuve();
        (f.points, f.codec) = (points, codec);
        assert!(echec(&mut f, None).contains("ne joue pas de son"));
    }
}

#[test]
fn une_enceinte_modeste_est_respectee() {
    let mut f = Fausse::neuve();
    (f.codec, f.mtu) = ([0x3F, 0xFF, 2, 35], 200);
    let e = va(&mut f, None);
    assert_eq!((e.etat, e.bitpool()), (Etat::Joue, 35));
    assert!(e.par_paquet() * sbc::longueur(35) + 13 <= 200);
}

#[test]
fn sans_accuse_rien_ne_deborde_et_la_coupure_est_vue() {
    let mut f = Fausse::neuve();
    let mut e = va(&mut f, None);
    f.sans_accuse = true;
    let mut envoyes = 0;
    for _ in 0..40 {
        if !e.engorgee() { e.joue(&[0; 115], 1); envoyes += 1; }
        f.converse(&mut e);
    }
    assert_eq!((f.paquets.len(), envoyes), (4, 12), "quatre en l'air, huit en attente");
    e.evenement(&evt(0x05, &[0, 0x2B, 0, 0x13]));
    assert_eq!(e.etat, Etat::Joue, "la fin d'un autre lien ne compte pas");
    e.evenement(&evt(0x05, &[0, 0x2A, 0, 0x13]));
    assert!(matches!(e.etat, Etat::Echec(_)));
}

#[test]
fn un_autre_appareil_ne_s_apparie_pas_dans_notre_dos() {
    let mut f = Fausse::neuve();
    let mut e = va(&mut f, None);
    let autre = [9u8, 9, 9, 9, 9, 9];
    e.evenement(&evt(0x33, &[&autre[..], &[0; 4]].concat()));
    let Some(Envoi::Commande(m)) = e.envoi() else { panic!() };
    assert_eq!((&m[..2], &m[3..9]), (&[0x2D, 0x04][..], &autre[..]));
    for code in [0x17u8, 0x16, 0x31] { e.evenement(&evt(code, &autre)); }
    e.evenement(&evt(0x33, &[&FIL[..], &[0; 4]].concat()));
    let Some(Envoi::Commande(m)) = e.envoi() else { panic!() };
    assert_eq!(&m[..2], &[0x2D, 0x04], "hors appairage, meme elle est refusee");
    assert!(e.envoi().is_none());
}

#[test]
fn la_recherche_garde_les_appareils_audio_et_demande_les_noms_manquants() {
    let mut r = Recherche::default();
    let mut vu = |a: u8, classe: u8, rssi: i8, nom: &[u8]| {
        let mut c = vec![1, a, 2, 3, 4, 5, 6, 1, 0, 0x14, classe, 0x24, 0x34, 0x12, rssi as u8];
        c.extend_from_slice(nom);
        c.resize(255, 0);
        assert_eq!(r.evenement(&evt(0x2F, &c)), Ok(None));
    };
    vu(1, 4, -60, b"\x05\x09Flip");
    vu(2, 4, -50, b"");
    vu(3, 1, -40, b"\x03\x09PC");
    vu(1, 4, -45, b"");
    let nom = r.evenement(&evt(0x01, &[0])).unwrap().expect("le nom de la seconde");
    assert_eq!(nom, [&[0x19u8, 4, 10, 2, 2, 3, 4, 5, 6, 1, 0, 0x34, 0x92][..]].concat());
    assert_eq!(r.evenement(&evt(0x07, &[&[0u8, 2, 2, 3, 4, 5, 6][..], b"Charge\0\0"].concat())), Err(()));
    let v: Vec<_> = r.vues.iter().map(|v| (v.adresse[5], v.rssi, v.nom.clone().unwrap())).collect();
    assert_eq!(v, [(1, -45, b"Flip".to_vec()), (2, -50, b"Charge".to_vec())]);
}

#[test]
fn la_cle_se_relit_et_un_fichier_abime_est_ignore() {
    let t = retient(&PAIR, &CLE);
    assert_eq!(relit(t.as_bytes()), Some((PAIR, CLE)));
    for i in 0..t.len() - 1 { assert_eq!(relit(&t.as_bytes()[..i]), None); }
    assert_eq!(relit("bouchaud-bluetooth/1\n\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\n".as_bytes()), None);
}

#[test]
fn les_morceaux_usb_se_recollent() {
    let grand = evt(0x2F, &(0..255).map(|i| i as u8).collect::<Vec<_>>());
    let court = evt(0x0E, &[1, 2, 3, 0]);
    let juste = evt(0x3E, &[5; 62]);
    // Une cle de liaison (25 octets) sur un point a 16 octets : deux morceaux.
    let cle = evt(0x18, &[7; 23]);
    let mut r = hci::Remontage::new();
    for paquet in [16, 64, 512] {
        for e in [&grand, &court, &juste, &cle] {
            let m: Vec<_> = e.chunks(paquet).collect();
            for (i, c) in m.iter().enumerate() { assert_eq!(r.recoit(false, c, paquet).as_ref(), (i + 1 == m.len()).then_some(e)); }
        }
        // Un transfert ampute ne decale pas le suivant.
        assert_eq!(r.recoit(false, &grand[..70], paquet), None);
    }
    let acl = l2cap::encode(0x2A, 0x40, &[3; 200], 1000).remove(0);
    let mut r = hci::Remontage::new();
    let recus: Vec<_> = acl.chunks(64).filter_map(|c| r.recoit(true, c, 64)).collect();
    assert_eq!(recus, [acl]);
}

#[test]
fn des_octets_au_hasard_ne_font_pas_paniquer() {
    let mut x = 0x9E3779B97F4A7C15u64;
    let mut alea = || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x };
    for tour in 0..3000 {
        let mut f = Fausse::neuve();
        let mut e = if tour % 3 == 0 { Enceinte::appelle(PAIR, None, &[]) } else { va(&mut f, None) };
        let mut r = Recherche::default();
        for _ in 0..20 {
            let mut o: Vec<u8> = (0..alea() % 40).map(|_| alea() as u8).collect();
            if o.len() > 8 && alea() % 2 == 0 { let l = o.len() as u8; o[..8].copy_from_slice(&[0x2A, 0x20, l - 4, 0, l - 8, 0, if alea() % 2 == 0 { 1 } else { 0x40 }, 0]); }
            e.acl(&o);
            if o.len() > 5 { o[0] = (alea() % 0x40) as u8; o[3] = 0x2A; o[4] = 0; }
            e.evenement(&o);
            let _ = r.evenement(&o);
            while e.envoi().is_some() {}
        }
    }
}
