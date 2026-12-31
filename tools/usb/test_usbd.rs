//! `/bin/usbd` face a des appareils de papier : clavier, concentrateur, cle, et ce qu'un
//! appareil hostile peut inventer. Le noyau de papier refuse ce que le vrai refuse.
#![allow(dead_code)]
extern crate alloc;

#[path = "../../src/drivers/usb/concentrateur/decodage.rs"]
mod concentrateur;
#[path = "../../userland/services/usbd/src/descripteurs.rs"]
mod descripteurs;
#[path = "../../userland/services/usbd/src/enumeration.rs"]
mod enumeration;
#[path = "../../src/drivers/usb/hid/decodage.rs"]
mod hid;
#[path = "../../src/drivers/usb/inventaire.rs"]
mod inventaire;
#[path = "../../userland/services/usbd/src/protocole.rs"]
mod protocole;
#[path = "../../userland/services/usbd/src/rapports.rs"]
mod rapports;
#[path = "../../src/drivers/usb/stockage/decodage.rs"]
mod stockage;

use protocole::{de, Chemin, Point};
use std::collections::HashMap;

#[derive(Clone, Default)]
struct Papier {
    appareil: Vec<u8>,
    config: Vec<u8>,
    rapport: Vec<u8>,
    /// Concentrateur : route de l'enfant branche sur chaque port, zero si vide.
    ports: Vec<bool>,
}

#[derive(Default)]
struct Banc {
    /// Par route.
    monde: HashMap<u32, Papier>,
    slots: Vec<(u8, u32)>,
    remis: HashMap<u8, bool>,
    noeuds: Vec<(u8, u8, String)>,
    points: Vec<Point>,
    disques: Vec<Vec<u8>>,
    concentrateurs: Vec<u8>,
    abandonnes: usize,
    demandes: usize,
    journal: Vec<String>,
}

impl enumeration::Bus for Banc {
    fn demande(&mut self, genre: u8, morceaux: &[&[u8]]) -> Option<Vec<u8>> {
        self.demandes += 1;
        assert!(self.demandes < 20_000, "l'enumeration ne finit pas");
        let m = morceaux.concat();
        assert!(m.len() <= 4096);
        if genre == de::ADRESSE {
            let c = Chemin::lit(&m[1..]).expect("chemin");
            self.monde.get(&c.route)?;
            if self.slots.iter().any(|s| s.1 == c.route) || self.slots.len() >= 40 { return None; }
            let slot = self.slots.len() as u8 + 1;
            self.slots.push((slot, c.route));
            return Some(vec![slot]);
        }
        let (slot, m) = (m[1], &m[2..]);
        let route = self.slots.iter().find(|s| s.0 == slot)?.1;
        let papier = self.monde[&route].clone();
        match genre {
            de::CONTROLE => {
                let (lecture, l, s) = (m[0] == 1, u16::from_le_bytes([m[1], m[2]]) as usize, &m[3..11]);
                assert_eq!(s[6..8], m[1..3], "la requete ne dit pas sa longueur");
                assert!(l <= protocole::DONNEES_MAX && (s[0] & 0x80 != 0) == lecture && (lecture || l == 0));
                let port = s[4] as usize;
                let lu = match (s[0], s[1], s[3]) {
                    (0x80, 6, 1) => papier.appareil,
                    (0x80, 6, 2) => papier.config,
                    (0x80, 6, 3) => if s[2] == 0 { vec![4, 3, 9, 4] } else { vec![6, 3, b'C', 0, b'l', 0] },
                    (0x81, 6, 0x22) => papier.rapport,
                    (0xa0, 6, _) => vec![9, 0x29, papier.ports.len() as u8, 0, 0, 1, 0, 0, 0xff],
                    (0xa3, 0, _) => {
                        let la = papier.ports.get(port - 1).copied().unwrap_or(false);
                        let actif = la && self.remis.get(&(port as u8)).copied().unwrap_or(false);
                        vec![la as u8 | (actif as u8) << 1, 1, 0, 0]
                    }
                    (0x23, 3, _) if s[2] == 4 => { self.remis.insert(port as u8, true); vec![] }
                    (0x23 | 0, _, _) => vec![],
                    _ => return None,
                };
                Some(lu[..lu.len().min(l)].to_vec())
            }
            de::PAQUET => matches!(m, [8 | 16 | 32 | 64, 0]).then(Vec::new),
            de::CONCENTRATEUR => { self.concentrateurs.push(m[0]); self.remis.clear(); Some(vec![]) }
            de::NOEUD => { inventaire::Genre::du_code(m[6])?; self.noeuds.push((slot, m[6], String::from_utf8(m[7..].to_vec()).unwrap())); Some(vec![]) }
            de::STOCKAGE => { self.disques.push(m.to_vec()); Some(vec![]) }
            de::POINTS => { self.points.extend(Point::liste(m)?); Some(vec![]) }
            de::ABANDONNE => { self.abandonnes += 1; Some(vec![]) }
            _ => panic!("demande {genre} inconnue"),
        }
    }
    fn attends(&mut self, _: u64) {}
    fn journal(&mut self, l: &str) { self.journal.push(l.into()); }
}

fn appareil(classe: u8) -> Vec<u8> { vec![18, 1, 0, 2, classe, 0, 0, 8, 0x6b, 0x1d, 4, 1, 0, 0, 1, 2, 0, 1] }

fn config(corps: &[&[u8]]) -> Vec<u8> {
    let corps = corps.concat();
    let l = (9 + corps.len()) as u16;
    [&[9, 2, l as u8, (l >> 8) as u8, 1, 1, 0, 0x80, 50], corps.as_slice()].concat()
}

fn clavier() -> Papier {
    Papier { appareil: appareil(0), config: config(&[&[9, 4, 0, 0, 1, 3, 1, 1, 0], &[9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0], &[7, 5, 0x81, 3, 8, 0, 10]]), ..Default::default() }
}

fn banc(monde: &[(u32, Papier)]) -> Banc {
    let mut b = Banc { monde: monde.iter().cloned().collect(), ..Default::default() };
    enumeration::port(&mut b, 0, 1, 2);
    b
}

#[test]
fn un_clavier_est_nomme_puis_ecoute() {
    let b = banc(&[(0, clavier())]);
    assert_eq!(b.points, [Point { interface: 0, protocole: 1, genre: 1, rapport: 0, adresse: 0x81, paquet: 8, intervalle: 10 }]);
    assert_eq!(b.noeuds.len(), 1);
    assert!(b.noeuds[0].2.contains("Cl"), "{:?}", b.noeuds);
    assert_eq!(b.abandonnes, 0);
}

#[test]
fn derriere_un_concentrateur_chacun_a_sa_route() {
    let hub = Papier { appareil: appareil(9), config: config(&[]), ports: vec![false, true, true, false], ..Default::default() };
    let b = banc(&[(0, hub), (2, clavier()), (3, clavier())]);
    assert_eq!(b.concentrateurs, [4]);
    assert_eq!(b.slots.iter().map(|s| s.1).collect::<Vec<_>>(), [0, 2, 3]);
    assert_eq!((b.points.len(), b.noeuds.len()), (2, 3));
}

#[test]
fn des_concentrateurs_sans_fin_s_arretent() {
    // Chaque route repond « concentrateur, quinze ports occupes ».
    let hub = Papier { appareil: appareil(9), config: config(&[]), ports: vec![true; 15], ..Default::default() };
    let mut monde = vec![(0, hub.clone())];
    for a in 1..16u32 { monde.push((a, hub.clone())); for b in 1..16u32 { monde.push((a | b << 4, hub.clone())); } }
    let b = banc(&monde);
    assert!(b.slots.len() <= 32);
    assert!(b.journal.iter().any(|l| l.contains("ARBRE_TRONQUE")));
}

#[test]
fn une_cle_usb3_rend_ses_rafales() {
    let c = config(&[&[9, 4, 0, 0, 2, 8, 6, 0x50, 0], &[7, 5, 0x81, 2, 0, 4, 0], &[6, 0x30, 15, 0, 0, 0], &[7, 5, 0x02, 2, 0, 4, 0], &[6, 0x30, 7, 0, 0, 0]]);
    let b = banc(&[(0, Papier { appareil: appareil(0), config: c, ..Default::default() })]);
    assert_eq!(b.disques, [vec![0, 0x81, 0x02, 0, 4, 0, 4, 15, 7]]);
}

#[test]
fn qui_ne_se_presente_pas_est_rendu() {
    let b = banc(&[(0, Papier { appareil: vec![18, 1, 0], ..Default::default() })]);
    assert_eq!((b.abandonnes, b.noeuds.len(), b.points.len()), (1, 0, 0));
}

#[test]
fn une_touche_tenue_se_relache_au_debranchement() {
    let (mut r, mut dit) = (rapports::Rapports::default(), Vec::new());
    r.ajoute([0, 3, 3], 1, 0, 0);
    r.lit([0, 3, 3], &[2, 0, 4, 0, 0, 0, 0, 0], &mut |g, m| dit.push((g, m.concat())));
    let appuis = dit.iter().filter(|d| d.0 == de::TOUCHE && d.1[2] == 1).count();
    assert_eq!(appuis, 2);
    r.retire([0, 3], &mut |g, m| dit.push((g, m.concat())));
    assert_eq!(dit.iter().filter(|d| d.0 == de::TOUCHE && d.1[2] == 0).count(), appuis);
    let avant = dit.len();
    r.lit([0, 3, 3], &[0, 0, 5, 0, 0, 0, 0, 0], &mut |g, m| dit.push((g, m.concat())));
    assert_eq!(dit.len(), avant, "un appareil parti ne tape plus");
}

#[test]
fn un_clavier_a_identifiant_de_rapport_se_relache_aussi() {
    let (mut r, mut dit) = (rapports::Rapports::default(), Vec::new());
    r.ajoute([0, 1, 5], 1, 7, 0);
    r.lit([0, 1, 5], &[7, 0, 0, 4, 0, 0, 0, 0, 0], &mut |g, m| dit.push((g, m.concat())));
    r.retire([0, 1], &mut |g, m| dit.push((g, m.concat())));
    assert_eq!(dit.iter().filter(|d| d.0 == de::TOUCHE).map(|d| d.1[2]).collect::<Vec<_>>(), [1, 0]);
}

#[test]
fn chemins_et_points_incoherents_sont_refuses() {
    let c = Chemin { port_racine: 1, route: 0x32, profondeur: 2, vitesse: 3, tt_slot: 0, tt_port: 0 };
    assert_eq!(Chemin::lit(&c.ecrit()), Some(c));
    for faux in [Chemin { port_racine: 0, ..c }, Chemin { route: 0x30, ..c }, Chemin { profondeur: 1, ..c }, Chemin { profondeur: 6, ..c },
                 Chemin { profondeur: 255, ..c }, Chemin { vitesse: 9, ..c }, Chemin { tt_slot: 4, ..c }] {
        assert_eq!(Chemin::lit(&faux.ecrit()), None, "{faux:?}");
    }
    let p = Point { interface: 0, protocole: 1, genre: 1, rapport: 0, adresse: 0x81, paquet: 8, intervalle: 10 };
    assert_eq!(Point::liste(&p.ecrit()), Some(vec![p]));
    for faux in [Point { genre: 3, ..p }, Point { adresse: 0x01, ..p }, Point { adresse: 0x80, ..p }, Point { paquet: 0, ..p }, Point { paquet: 2000, ..p }] {
        assert_eq!(Point::liste(&faux.ecrit()), None, "{faux:?}");
    }
    assert_eq!(Point::liste(&[p.ecrit(), p.ecrit()].concat()), None, "deux fois le meme point");
    assert_eq!(Point::liste(&[]), None);
}

/// Des appareils tires au hasard : rien ne panique, tout finit, et le noyau ne recoit
/// que des demandes bien formees (le `Banc` le verifie).
#[test]
fn appareils_hostiles() {
    let mut g = 0x9e3779b97f4a7c15u64;
    let mut hasard = move || { g ^= g << 13; g ^= g >> 7; g ^= g << 17; g };
    for tour in 0..20_000 {
        let mut p = clavier();
        if tour % 3 == 0 { p = Papier { appareil: appareil(9), config: config(&[]), ports: vec![hasard() & 1 == 1; hasard() as usize % 16], ..Default::default() }; }
        if tour % 5 == 0 { p.config = (0..hasard() as usize % 300).map(|_| hasard() as u8).collect(); if p.config.len() > 2 { p.config[1] = 2; } }
        p.rapport = (0..hasard() as usize % 80).map(|_| hasard() as u8).collect();
        for _ in 0..hasard() % 8 {
            let cible = if hasard() & 1 == 0 { &mut p.appareil } else { &mut p.config };
            if !cible.is_empty() { let i = hasard() as usize % cible.len(); cible[i] = hasard() as u8; }
        }
        banc(&[(0, p.clone()), (1, p.clone()), (2, p)]);
        let mut r = rapports::Rapports::default();
        r.ajoute([0, 1, 1], 1 + (tour % 2) as u8, hasard() as u8 % 3, 1);
        for _ in 0..4 {
            let o: Vec<u8> = (0..hasard() as usize % 70).map(|_| hasard() as u8).collect();
            r.lit([0, 1, 1], &o, &mut |g, m| match (g, m.concat().as_slice()) {
                (de::TOUCHE, &[c, e, a]) => assert!((1..=0x7f).contains(&c) && e <= 1 && a <= 1),
                (de::SOURIS, &[s, b, ..]) => assert!(s != 0 && b <= 7, "source={s} boutons={b}"),
                _ => {}
            });
        }
    }
}

/// BOUCHAUD_ENTREE_CERTIFIEE_V1 : `usbd` designe un point ; le noyau le lit dans la
/// configuration de l'appareil, et refuse tout ce qui n'est pas un clavier ou une souris.
#[test]
fn un_point_ne_se_certifie_que_dans_la_configuration_active() {
    let interface = |n: u8, reglage: u8, c: [u8; 3]| vec![9, 4, n, reglage, 1, c[0], c[1], c[2], 0];
    let point = |a: u8, attributs: u8| vec![7, 5, a, attributs, 8, 0, 10];
    let monte = |morceaux: &[Vec<u8>]| {
        let corps = morceaux.concat();
        let n = (9 + corps.len()) as u16;
        [vec![9, 2, n as u8, (n >> 8) as u8, 1, 1, 0, 0xa0, 50], corps].concat()
    };
    let hid = vec![9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0];
    let bon = monte(&[interface(0, 0, [3, 1, 1]), hid.clone(), point(0x81, 3), interface(1, 0, [3, 1, 2]), hid, point(0x82, 3),
        interface(2, 0, [8, 6, 0x50]), point(0x83, 2), interface(3, 0, [3, 0, 0]), point(0x84, 3)]);
    let ok = |c: &[u8], active, i, g, a| hid::point_d_amorcage(c, active, i, g, a);
    assert!(ok(&bon, 1, 0, 1, 0x81) && ok(&bon, 1, 1, 2, 0x82));
    // Un clavier dit souris, le point d'une autre interface, une cle, un HID sans role, une
    // configuration qui n'est pas l'active, une sortie.
    for (active, i, g, a) in [(1, 0, 2, 0x81), (1, 0, 1, 0x82), (1, 2, 2, 0x83), (1, 3, 2, 0x84), (2, 0, 1, 0x81), (0, 0, 1, 0x81), (1, 0, 1, 0x01), (1, 0, 9, 0x81)] {
        assert!(!ok(&bon, active, i, g, a), "{active} {i} {g} {a:#x}");
    }
    // Un second reglage, ou le meme point deux fois : on ne sait plus ce qui parle.
    assert!(!ok(&monte(&[interface(0, 0, [3, 1, 2]), point(0x81, 3), interface(0, 1, [3, 0, 0]), point(0x83, 3)]), 1, 0, 2, 0x81));
    assert!(!ok(&monte(&[interface(0, 0, [3, 1, 2]), point(0x81, 3), point(0x81, 3)]), 1, 0, 2, 0x81));
    // Coupee n'importe ou, ou abimee : jamais de panique.
    let mut g = 0x9e3779b97f4a7c15u64;
    let mut hasard = move || { g ^= g << 13; g ^= g >> 7; g ^= g << 17; g as usize };
    for n in 0..bon.len() { ok(&bon[..n], 1, 1, 2, 0x82); }
    for _ in 0..50_000 {
        let mut c = bon.clone();
        for _ in 0..1 + hasard() % 4 { let i = hasard() % c.len(); c[i] = hasard() as u8; }
        ok(&c, 1, 0, 1, 0x81);
    }
}
