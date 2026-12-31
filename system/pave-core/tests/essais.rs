//! Un faux controleur I2C et un faux pave, registre par registre.
use bouchaud_pave_core::{gestes::{Geste, Gestes}, hid::Appareil, maitre::{Maitre, Panne, Registres}, rapport::{Contact, Pave, Trame}};
use std::collections::VecDeque;

/// Celle d'un pave de precision, d'apres le modele publie par Microsoft : une
/// souris de secours (rapport 2), puis deux doigts (rapport 4) et le mode (3).
fn description() -> Vec<u8> {
    let mut d = vec![
        0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 2, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 2, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 2, 0x81, 2,
        0x95, 6, 0x81, 3, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 2, 0x81, 6, 0xC0, 0xC0,
        0x05, 0x0D, 0x09, 5, 0xA1, 1, 0x85, 4,
    ];
    for _ in 0..2 {
        d.extend([
            0x05, 0x0D, 0x09, 0x22, 0xA1, 2, 0x15, 0, 0x25, 1, 0x09, 0x47, 0x09, 0x42, 0x95, 2, 0x75, 1, 0x81, 2, 0x95, 1, 0x75, 2, 0x25, 2, 0x09, 0x51, 0x81, 2,
            0x75, 4, 0x81, 3, 0x05, 1, 0x15, 0, 0x26, 0xB0, 4, 0x75, 16, 0x55, 0x0E, 0x65, 0x11, 0x09, 0x30, 0x35, 0, 0x46, 0xB0, 4, 0x95, 1, 0x81, 2,
            0x46, 0x20, 3, 0x26, 0x20, 3, 0x09, 0x31, 0x81, 2, 0xC0,
        ]);
    }
    d.extend([
        0x55, 0x0C, 0x66, 1, 0x10, 0x47, 0xFF, 0xFF, 0, 0, 0x27, 0xFF, 0xFF, 0, 0, 0x75, 16, 0x95, 1, 0x05, 0x0D, 0x09, 0x56, 0x81, 2,
        0x09, 0x54, 0x25, 0x7F, 0x95, 1, 0x75, 8, 0x81, 2, 0x05, 9, 0x09, 1, 0x25, 1, 0x75, 1, 0x95, 1, 0x81, 2, 0x95, 7, 0x81, 3, 0xC0,
        0x05, 0x0D, 0x09, 0x0E, 0xA1, 1, 0x85, 3, 0x09, 0x22, 0xA1, 2, 0x09, 0x52, 0x15, 0, 0x25, 0x0A, 0x75, 8, 0x95, 1, 0xB1, 2, 0xC0, 0xC0,
    ]);
    d
}

fn rapport(doigts: &[(u8, u16, u16)], nombre: u8, temps: u16, bouton: bool) -> Vec<u8> {
    let mut o = vec![4];
    for i in 0..2 {
        let (n, x, y) = doigts.get(i).copied().unwrap_or((0, 0, 0));
        o.push(if i < doigts.len() { 3 | n << 2 } else { 0 });
        o.extend(x.to_le_bytes());
        o.extend(y.to_le_bytes());
    }
    o.extend(temps.to_le_bytes());
    o.extend([nombre, bouton as u8]);
    o
}

/// Le controleur, et derriere lui le pave a l'adresse 0x15.
#[derive(Default)]
struct Faux {
    r: std::collections::HashMap<u32, u32>,
    entree: VecDeque<u32>,
    sortie: VecDeque<u8>,
    ecrits: Vec<u8>,
    reponse: VecDeque<u8>,
    en_lecture: bool,
    abandon: bool,
    fins: u32,
    ordres: Vec<Vec<u8>>,
    a_dire: VecDeque<Vec<u8>>,
    remis: bool,
    bloque: bool,
}

const FILE: usize = 16;

impl Faux {
    /// Le fil avance d'un octet.
    fn avance(&mut self) {
        if self.bloque || self.abandon { return; }
        let Some(&m) = self.entree.front() else { return };
        assert_eq!(self.r[&0] & 0x61, 0x61, "maitre, reprise, pas d'esclave");
        if self.r[&4] != 0x15 { self.abandon = true; self.entree.clear(); return; }
        if m & 0x100 != 0 {
            assert!(self.sortie.len() < FILE, "la file d'arrivee deborde");
            if !self.en_lecture {
                assert_eq!(m & 0x400 != 0, !self.ecrits.is_empty(), "reprise entre ecrire et lire, et la seulement");
                self.en_lecture = true;
                self.reponse = self.repond().into();
            }
            self.sortie.push_back(self.reponse.pop_front().unwrap_or(0xFF));
        } else { self.ecrits.push(m as u8); }
        self.entree.pop_front();
        if m & 0x200 != 0 {
            self.fins += 1;
            if !self.en_lecture { let o = std::mem::take(&mut self.ecrits); if o[..2] == [5, 0] && o[3] == 1 { self.remis = true; } self.ordres.push(o); }
            self.ecrits.clear();
            self.en_lecture = false;
        }
    }

    fn repond(&mut self) -> Vec<u8> {
        match self.ecrits[..] {
            [0x20, 0] => {
                let mut f = vec![30, 0, 0, 1];
                for m in [description().len() as u16, 0x21, 3, 32, 4, 0, 5, 6, 0x04F3, 0x1234, 1, 0, 0] { f.extend(m.to_le_bytes()); }
                f
            }
            [0x21, 0] => description(),
            [] if std::mem::take(&mut self.remis) => vec![0, 0],
            [] => match self.a_dire.pop_front() {
                Some(r) => { let mut o = (r.len() as u16 + 2).to_le_bytes().to_vec(); o.extend(r); o }
                None => vec![0, 0],
            },
            _ => panic!("lecture inattendue {:?}", self.ecrits),
        }
    }
}

impl Registres for Faux {
    fn lit(&mut self, r: u32) -> u32 {
        match r {
            0xFC => 0x4457_0140,
            0xF4 => (FILE as u32 - 1) << 8 | (FILE as u32 - 1) << 16,
            0x9C => self.r.get(&0x6C).copied().unwrap_or(0),
            0x34 => (self.abandon as u32) << 6,
            0x54 => { self.abandon = false; 0 }
            0x70 => {
                self.avance();
                (self.entree.len() < FILE) as u32 * 2 | (self.entree.is_empty()) as u32 * 4 | (!self.sortie.is_empty()) as u32 * 8 | (!self.entree.is_empty()) as u32 * 32
            }
            0x10 => self.sortie.pop_front().expect("rien a lire") as u32,
            _ => self.r.get(&r).copied().unwrap_or(0),
        }
    }
    fn ecrit(&mut self, r: u32, v: u32) {
        if r == 0x10 { assert_eq!(self.r[&0x6C], 1); assert!(self.entree.len() < FILE, "la file de depart deborde"); self.entree.push_back(v); return; }
        if r == 4 || r == 0 || r == 0x1C { assert_eq!(self.r.get(&0x6C).copied().unwrap_or(0), 0, "l'adresse ne change qu'a l'arret"); }
        if r == 0x6C && v == 0 { self.entree.clear(); self.sortie.clear(); }
        self.r.insert(r, v);
    }
    fn patiente(&mut self, n: u32) -> bool { n < 100 }
}

#[test]
fn le_pave_s_ouvre_et_parle() {
    let mut f = Faux::default();
    f.a_dire.push_back(rapport(&[(1, 600, 400)], 1, 10, false));
    let (mut a, d) = Appareil::ouvre(Maitre::ouvre(f, 0x15, 400_000, Some((100, 200, 40))).unwrap(), 0x20, &mut |_| {}).unwrap();
    assert_eq!(d, description(), "relue entiere, plus longue que les files");
    let mut p = Pave::lis(&d).unwrap();
    assert_eq!(p.par_cm, (100, 100), "douze centimetres sur huit");
    let (id, ordre) = p.ordre_precision().unwrap();
    a.regle(id, &ordre).unwrap();
    let r = a.rapport().unwrap().unwrap().to_vec();
    assert_eq!(p.decode(&r), Some(Trame { contacts: vec![Contact { numero: 1, x: 600, y: 400 }], bouton: false, temps: 10 }));
    assert_eq!(a.rapport(), Ok(None));
}

#[test]
fn les_ordres_sont_ceux_de_la_norme() {
    let faux = std::rc::Rc::new(std::cell::RefCell::new(Faux::default()));
    struct Prete(std::rc::Rc<std::cell::RefCell<Faux>>);
    impl Registres for Prete {
        fn lit(&mut self, r: u32) -> u32 { self.0.borrow_mut().lit(r) }
        fn ecrit(&mut self, r: u32, v: u32) { self.0.borrow_mut().ecrit(r, v) }
        fn patiente(&mut self, n: u32) -> bool { n < 100 }
    }
    let (mut a, _) = Appareil::ouvre(Maitre::ouvre(Prete(faux.clone()), 0x15, 400_000, None).unwrap(), 0x20, &mut |_| {}).unwrap();
    a.regle(3, &[3]).unwrap();
    assert_eq!(faux.borrow().ordres, [vec![5, 0, 0, 8], vec![5, 0, 0, 1], vec![5, 0, 0x33, 3, 6, 0, 4, 0, 3, 3]]);
    assert_eq!((faux.borrow().r[&0x1C], faux.borrow().r[&0x20]), (130, 280), "aucune cadence connue : la prudente");
}

#[test]
fn un_bus_muet_ou_coince_se_dit() {
    let ouvre = |f: Faux, adresse| Appareil::ouvre(Maitre::ouvre(f, adresse, 400_000, None).unwrap(), 0x20, &mut |_| {}).err();
    assert_eq!(ouvre(Faux::default(), 0x2C), Some(Panne::Muet));
    assert_eq!(ouvre(Faux { bloque: true, ..Default::default() }, 0x15), Some(Panne::Delai));
}

fn trame(contacts: &[(u32, i32, i32)], temps: u32, bouton: bool) -> Trame {
    Trame { contacts: contacts.iter().map(|&(numero, x, y)| Contact { numero, x, y }).collect(), bouton, temps }
}

fn joue(g: &mut Gestes, suite: &[(u64, Trame)]) -> Geste {
    suite.iter().filter_map(|(t, trame)| g.avance(trame, *t)).fold(Geste::default(), |s, g| Geste {
        dx: s.dx + g.dx, dy: s.dy + g.dy, roue: s.roue + g.roue, boutons: s.boutons | g.boutons, touche: s.touche | g.touche })
}

#[test]
fn un_doigt_deux_doigts() {
    // Un centimetre vers la droite en vingt pas : lentement, 130 pixels et un peu plus.
    let mut g = Gestes::neufs((100, 100));
    let lent: Vec<_> = (0..=100).map(|i| (i * 8, trame(&[(0, 100 + i as i32, 50)], i as u32, false))).collect();
    let r = joue(&mut g, &lent);
    assert!((130..=150).contains(&r.dx) && r.dy == 0 && r.touche == 0, "{r:?}");
    // Le meme trajet d'un coup va plus loin.
    let mut g = Gestes::neufs((100, 100));
    let vite = joue(&mut g, &[(0, trame(&[(0, 100, 50)], 0, false)), (8, trame(&[(0, 200, 50)], 1, false))]);
    assert!(vite.dx > 300 && vite.dx <= 325, "{vite:?}");
    // Deux doigts descendent de deux centimetres : cinq crans, le contenu suit.
    let mut g = Gestes::neufs((100, 100));
    let r = joue(&mut g, &(0..=50).map(|i| (i * 8, trame(&[(0, 100, i as i32 * 4), (1, 300, i as i32 * 4)], i as u32, false))).collect::<Vec<_>>());
    assert_eq!((r.dx, r.dy, r.roue), (0, 0, 5));
}

#[test]
fn toucher_et_cliquer() {
    let leve = |t| trame(&[], t, false);
    let mut g = Gestes::neufs((100, 100));
    assert_eq!(joue(&mut g, &[(0, trame(&[(0, 500, 500)], 1, false)), (90, leve(2))]).touche, 1);
    // Le deuxieme doigt arrive et part un peu apres le premier.
    assert_eq!(joue(&mut g, &[(200, trame(&[(0, 500, 500)], 3, false)), (210, trame(&[(0, 500, 500), (1, 700, 500)], 4, false)), (290, trame(&[(1, 700, 500)], 5, false)), (300, leve(6))]).touche, 2);
    // Trop long, ou trop loin : ce n'est pas un clic.
    assert_eq!(joue(&mut g, &[(400, trame(&[(0, 500, 500)], 7, false)), (900, leve(8))]).touche, 0);
    assert_eq!(joue(&mut g, &[(1000, trame(&[(0, 500, 500)], 9, false)), (1040, trame(&[(0, 560, 500)], 10, false)), (1080, leve(11))]).touche, 0);
    // Enfonce, le pave tient le bouton, et l'autre doigt tire.
    let r = joue(&mut g, &[(2000, trame(&[(0, 500, 500)], 12, true)), (2010, trame(&[(0, 500, 500), (1, 600, 500)], 13, true)), (2020, trame(&[(0, 500, 500), (1, 650, 500)], 14, true))]);
    assert!(r.boutons == 1 && r.dx > 50 && r.roue == 0, "{r:?}");
    assert_eq!(joue(&mut g, &[(2100, leve(15))]), Geste::default(), "relache sans toucher");
    let mut g = Gestes::neufs((100, 100));
    assert_eq!(joue(&mut g, &[(0, trame(&[(0, 500, 500), (1, 700, 500)], 1, true))]).boutons, 2, "a deux doigts : le droit");
    assert_eq!(g.oublie(), Some(Geste::default()), "un pave qui se tait lache tout");
}

#[test]
fn un_rapport_relu_ne_bouge_rien() {
    let mut g = Gestes::neufs((100, 100));
    let t = trame(&[(0, 100, 100)], 7, false);
    assert!(g.avance(&t, 0).is_some());
    assert_eq!((g.avance(&t, 8), g.avance(&t, 16)), (None, None));
}

#[test]
fn trois_doigts_en_deux_rapports() {
    let mut p = Pave::lis(&description()).unwrap();
    assert_eq!(p.decode(&rapport(&[(0, 1, 1), (1, 2, 2)], 3, 5, false)), None, "il en manque un");
    let t = p.decode(&rapport(&[(2, 3, 3)], 0, 5, false)).unwrap();
    assert_eq!(t.contacts.iter().map(|c| c.x).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(p.decode(&rapport(&[], 0, 6, false)).unwrap().contacts, []);
    assert_eq!((p.decode(&[]), p.decode(&[4, 1]), p.decode(&[9; 20])), (None, None, None));
}

/// Un appareil defectueux ou hostile : jamais de panique.
#[test]
fn n_importe_quels_octets() {
    let mut hasard = 0x1234_5677u32;
    let mut tire = move || { hasard ^= hasard << 13; hasard ^= hasard >> 17; hasard ^= hasard << 5; hasard };
    for tour in 0..20_000 {
        let mut d = if tour % 4 == 0 { (0..tire() % 300).map(|_| tire() as u8).collect() } else { description() };
        for _ in 0..tour % 6 { if !d.is_empty() { let i = tire() as usize % d.len(); d[i] = tire() as u8; } }
        if let Some(mut p) = Pave::lis(&d) {
            let _ = p.ordre_precision();
            let mut g = Gestes::neufs(p.par_cm);
            for t in 0..6 {
                let mut r: Vec<u8> = (0..tire() % 40).map(|_| tire() as u8).collect();
                if let Some(o) = r.first_mut() { *o = 4; }
                if let Some(t2) = p.decode(&r) { let _ = g.avance(&t2, t * 8); }
            }
        }
    }
}
