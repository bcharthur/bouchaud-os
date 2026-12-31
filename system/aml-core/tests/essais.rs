//! Un programme compile par le compilateur de reference (`iasl`), execute ici sur
//! une fausse machine.
use bouchaud_aml_core::{identifiant_eisa, Chemin, Erreur, Espace, Machine, Materiel, Valeur};
use bouchaud_aml_core::ressources::{lis, Ressource};
use std::collections::HashMap;

const DSDT: &[u8] = include_bytes!("essais.aml");

#[derive(Default)]
struct Faux { memoire: HashMap<(u8, u64), u8>, index: u8, avis: Vec<(String, u64)>, pci: Vec<u64> }

fn e(espace: Espace) -> u8 { match espace { Espace::Memoire => 0, Espace::Ports => 1, Espace::Pci => 2, Espace::Embarque => 3, _ => 9 } }

impl Materiel for Faux {
    fn lit(&mut self, espace: Espace, a: u64, octets: u8) -> Option<u64> {
        if espace == Espace::Pci { self.pci.push(a); }
        if espace == Espace::Ports && a == 0x71 { return Some(self.index as u64 + 0x40); }
        Some((0..octets as u64).fold(0, |v, i| v | (*self.memoire.get(&(e(espace), a.wrapping_add(i))).unwrap_or(&0) as u64) << (8 * i)))
    }
    fn ecrit(&mut self, espace: Espace, a: u64, octets: u8, v: u64) -> bool {
        if espace == Espace::Ports && a == 0x70 { self.index = v as u8; return true; }
        for i in 0..octets as u64 { self.memoire.insert((e(espace), a.wrapping_add(i)), (v >> (8 * i)) as u8); }
        true
    }
    fn previent(&mut self, a: &Chemin, n: u64) { self.avis.push((a.to_string(), n)); }
}

fn machine() -> Machine<Faux> {
    let mut m = Machine::neuve(Faux::default());
    m.charge(DSDT).unwrap();
    m
}
fn n(m: &mut Machine<Faux>, c: &str) -> u64 { m.evalue(&Chemin::lis(c), &[]).unwrap().entier().unwrap() }
fn t(m: &mut Machine<Faux>, c: &str, a: &[Valeur]) -> String { m.evalue(&Chemin::lis(c), a).unwrap().chaine().unwrap() }

#[test]
fn les_champs_lisent_et_gardent_leurs_voisins() {
    let mut m = machine();
    for (i, o) in [0x11u8, 0x5C, 0xAB].iter().enumerate() { m.materiel.memoire.insert((0, 0x1000 + i as u64), *o); }
    assert_eq!((n(&mut m, "A008"), n(&mut m, "B004"), n(&mut m, "C012")), (0x11, 0xC, 0xAB5));
    for i in 0..16 { m.materiel.memoire.insert((0, 0x1014 + i), i as u8); }
    assert_eq!(m.evalue(&Chemin::lis("E128"), &[]).unwrap().brut().unwrap(), (0..16).collect::<Vec<u8>>());
    assert_eq!((n(&mut m, "IX04"), n(&mut m, "IX05")), (0x44, 0x4645), "registre et donnee");
}

#[test]
fn une_batterie_et_un_capot() {
    let mut m = machine();
    let bat = Chemin::lis("\\_SB.BAT0");
    assert!(!m.present(&bat), "le controleur embarque n'est pas encore annonce");
    m.demarre();
    assert!(m.present(&bat) && m.porte(&bat, "PNP0C0A") && !m.porte(&bat, "PNP0C0D"));
    for (i, o) in [2u8, 0xE8, 3, 0xD0, 7, 0x10, 0x2E, 1].iter().enumerate() { m.materiel.memoire.insert((3, 0x10 + i as u64), *o); }
    let v: Vec<u64> = m.evalue(&bat.plus("_BST"), &[]).unwrap().liste().unwrap().iter().map(|v| v.entier().unwrap()).collect();
    assert_eq!(v, [2, 1000, 2000, 11792]);
    let f = m.evalue(&bat.plus("_BIF"), &[]).unwrap().liste().unwrap();
    assert_eq!((f.len(), f[2].entier(), f[9].chaine()), (13, Some(4500), Some("MODELE".into())));
    assert_eq!(n(&mut m, "\\_SB.LID0._LID"), 1);
    let trouves: Vec<String> = m.appareils().into_iter().filter(|a| m.porte(a, "PNP0C50")).map(|a| a.to_string()).collect();
    assert_eq!(trouves, ["\\_SB_.TPD0"]);
}

#[test]
fn un_pave_tactile_dit_son_adresse() {
    let mut m = machine();
    let p = Chemin::lis("\\_SB.TPD0");
    let crs = m.evalue(&p.plus("_CRS"), &[]).unwrap().brut().unwrap();
    assert_eq!((crs[0], crs[crs.len() - 2]), (0x8E, 0x79), "bus serie, puis une seule fin");
    assert!(crs.windows(9).any(|f| f == b"\\_SB.PCI0"));
    assert_eq!(lis(&crs), [Ressource::I2c { adresse: 0x15, vitesse: 400_000, maitre: "\\_SB.PCI0".into() }]);
    let guide = [0xF7, 0xF6, 0xDF, 0x3C, 0x67, 0x42, 0x55, 0x45, 0xAD, 5, 0xB3, 0x0A, 0x3D, 0x89, 0x38, 0xDE];
    let a = [Valeur::tampon(&guide), Valeur::Entier(1), Valeur::Entier(1), Valeur::paquet(vec![])];
    assert_eq!(m.evalue(&p.plus("_DSM"), &a).unwrap().entier(), Some(0x20));
}

#[test]
fn le_calcul_et_les_boucles() {
    let mut m = machine();
    assert_eq!(m.evalue(&Chemin::lis("FACT"), &[Valeur::Entier(10)]).unwrap().entier(), Some(3_628_800));
    assert_eq!((n(&mut m, "BOUC"), n(&mut m, "DIVI"), n(&mut m, "REFS")), (650, 32, 9));
    assert_eq!((n(&mut m, "OSOK"), n(&mut m, "COND")), (1, 2));
    assert_eq!(m.evalue(&Chemin::lis("TAMP"), &[]).unwrap().brut().unwrap(), [0x11, 0, 0xEF, 0xBE, 0xB0, 0x0A, 0, 0]);
    assert!(!m.existe(&Chemin::lis("TAMP.TMP0")), "ce qu'une methode nomme disparait");
    for (a, v) in [(1, "un"), (3, "peu"), (9, "trop")] { assert_eq!(t(&mut m, "CHOI", &[Valeur::Entier(a)]), v); }
    assert_eq!(t(&mut m, "TEXT", &[]), "ab0x1F");
    // Dans un paquet : la valeur d'une donnee, le nom d'un appareil ou d'une methode.
    let p = m.evalue(&Chemin::lis("PAQN"), &[]).unwrap().liste().unwrap();
    assert_eq!((p[0].entier(), p[1].entier()), (Some(7), Some(0x42)));
    assert!(matches!((&p[2], &p[3]), (Valeur::Nom(_), Valeur::Nom(_))));
    n(&mut m, "AVIS");
    assert_eq!(m.materiel.avis, [("\\_SB_.BAT0".to_string(), 0x80)]);
}

#[test]
fn ce_que_les_vrais_portables_ont_appris() {
    let mut m = machine();
    assert_eq!(n(&mut m, "REFL"), 0x942, "l'appele ecrit dans la variable, et sa copie ne bouge plus");
    assert_eq!(m.evalue(&Chemin::lis("LTOU"), &[]).err(), Some(Erreur::Trop), "un champ de 256 Kio se declare, mais ne se lit pas");
    assert_eq!(n(&mut m, "APRE"), 7, "une condition inconnue ne cache pas la suite de la table");
    assert!(!m.existe(&Chemin::lis("JAMA")) && !m.existe(&Chemin::lis("JAMB")));
}

#[test]
fn un_registre_pci_est_celui_du_bon_appareil() {
    let mut m = machine();
    let pont = 0x1Cu64 << 15 | 2 << 12;
    m.materiel.memoire.insert((2, pont | 0x19), 7);
    n(&mut m, "\\_SB.PCI0.BRG0.CART.REGC");
    assert_eq!(m.materiel.pci, [pont | 0x19, 7 << 20 | 0x40]);
}

#[test]
fn ce_qui_boucle_ou_s_emboite_s_arrete() {
    let mut m = machine();
    for (c, f) in [("FINI", Erreur::Trop), ("SANS", Erreur::Trop), ("DIV0", Erreur::Abimee), ("RIEN", Erreur::Absent)] {
        assert_eq!(m.evalue(&Chemin::lis(c), &[]).map(|_| ()), Err(f), "{c}");
    }
    assert_eq!(n(&mut m, "BOUC"), 650, "et la machine sert encore");
}

/// Une table abimee n'importe ou : une erreur, jamais une panique.
#[test]
fn une_table_abimee_ne_casse_rien() {
    let mut hasard = 0x9E37_79B9u32;
    let mut tire = move || { hasard ^= hasard << 13; hasard ^= hasard >> 17; hasard ^= hasard << 5; hasard as usize };
    std::thread::Builder::new().stack_size(1 << 20).spawn(move || {
        for tour in 0..4000 {
            let mut d = DSDT.to_vec();
            for _ in 0..1 + tour % 8 { let i = 36 + tire() % (d.len() - 36); d[i] = tire() as u8; }
            if tour % 5 == 0 { d.truncate(36 + tire() % (d.len() - 36)); let l = (d.len() as u32).to_le_bytes(); d[4..8].copy_from_slice(&l); }
            let mut m = Machine::neuve(Faux::default());
            let _ = m.charge(&d);
            m.demarre();
            for c in ["\\_SB.BAT0._BST", "\\_SB.LID0._LID", "\\_SB.TPD0._CRS", "BOUC", "TAMP", "REFS", "TEXT"] { let _ = m.evalue(&Chemin::lis(c), &[]); }
        }
    }).unwrap().join().unwrap();
    // Des operateurs emboites a l'infini : la pile tient.
    let mut d = DSDT[..36].to_vec();
    d.extend(std::iter::repeat(0x92).take(60_000));
    let l = (d.len() as u32).to_le_bytes();
    d[4..8].copy_from_slice(&l);
    assert_eq!(Machine::neuve(Faux::default()).charge(&d), Err(Erreur::Trop));
}

#[test]
fn les_ressources_se_lisent() {
    // Ceux d'un controleur embarque, puis la memoire d'un controleur I2C.
    let r = [0x47, 1, 0x62, 0, 0x62, 0, 0, 1, 0x47, 1, 0x66, 0, 0x66, 0, 0, 1, 0x86, 9, 0, 1, 0, 0x20, 0xDC, 0xFE, 0, 0x10, 0, 0, 0x79, 0, 0x47, 1];
    assert_eq!(lis(&r), [Ressource::Port(0x62), Ressource::Port(0x66), Ressource::Memoire { base: 0xFEDC_2000, octets: 0x1000 }]);
    for n in 0..r.len() { lis(&r[..n]); }
    assert_eq!(lis(&[0x8E, 3, 0, 2, 0, 1]), [], "tronquee");
}

#[test]
fn les_identifiants_se_relisent() {
    assert_eq!((identifiant_eisa(0x0A0C_D041), identifiant_eisa(0x080A_D041)), ("PNP0C0A".into(), "PNP0A08".into()));
}
