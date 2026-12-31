//! La batterie et l'embarque, sans machine.
use bouchaud_aml_core::{batterie::{reunit, Alertes, Batterie, Mesure}, embarque, Valeur};

fn paquet(v: &[u64]) -> Valeur { Valeur::paquet(v.iter().map(|&n| Valeur::Entier(n)).collect()) }

#[test]
fn une_batterie_dit_son_reste_et_son_temps() {
    let fiche = paquet(&[1, 5000, 4000, 1, 11400]);
    let m = |etat: &[u64]| Mesure::lis(&fiche, false, &paquet(etat)).unwrap();
    assert_eq!(reunit(&[m(&[1, 1000, 2000, 11000])], None), Some(Batterie { pourcent: 50, charge: false, secteur: false, minutes: Some(120) }));
    assert_eq!(reunit(&[m(&[2, 2000, 3000, 11000])], Some(true)), Some(Batterie { pourcent: 75, charge: true, secteur: true, minutes: Some(30) }));
    // Debit inconnu, puis negatif sur seize bits, puis batterie pleine.
    assert_eq!(reunit(&[m(&[1, 0xFFFF_FFFF, 2000, 0])], None).unwrap().minutes, None);
    assert_eq!(reunit(&[m(&[1, 0xFC18, 2000, 0])], None).unwrap().minutes, Some(120));
    assert_eq!(reunit(&[m(&[0, 0, 4200, 0])], None), Some(Batterie { pourcent: 100, charge: false, secteur: true, minutes: None }));
    // Deux batteries : la grande pese plus que la petite.
    let petite = Mesure::lis(&paquet(&[0, 1, 1000, 1000]), true, &paquet(&[0, 0, 1000, 0])).unwrap();
    assert_eq!(reunit(&[m(&[1, 1000, 1000, 0]), petite], None).unwrap().pourcent, 40);
    assert_eq!(reunit(&[], None), None);
    for mauvais in [paquet(&[1, 0, 0]), paquet(&[]), Valeur::Entier(3), paquet(&[1, 0xFFFF_FFFF, 0xFFFF_FFFF])] {
        assert_eq!(Mesure::lis(&mauvais, false, &paquet(&[1, 1, 1, 1])), None);
    }
}

#[test]
fn chaque_alerte_ne_se_dit_qu_une_fois() {
    let b = |pourcent, secteur| Batterie { pourcent, secteur, ..Default::default() };
    let mut a = Alertes::default();
    let dit: Vec<_> = [(16, false), (15, false), (14, false), (15, false), (5, false), (4, false), (4, true), (5, false)]
        .iter().map(|&(p, s)| a.avance(&b(p, s))).collect();
    assert_eq!(dit, [None, Some(15), None, None, Some(5), None, None, Some(5)]);
}

/// Un embarque lent : chaque octet pris apres trois regards, reponse apres deux.
#[derive(Default)]
struct Puce { memoire: Vec<u8>, recus: Vec<u8>, occupe: u8, reponse: Option<(u8, u8)>, faits: Vec<u8>, muet: bool }

impl embarque::Bus for Puce {
    fn etat(&mut self) -> u8 {
        if self.muet { return 2; }
        if self.occupe > 0 { self.occupe -= 1; return 2; }
        match self.recus[..] {
            [0x80, a] => { self.recus.clear(); self.reponse = Some((2, self.memoire[a as usize])); }
            [0x81, a, v] => { self.recus.clear(); self.memoire[a as usize] = v; }
            [0x84] => { self.recus.clear(); self.reponse = Some((2, self.faits.pop().unwrap_or(0))); }
            _ => {}
        }
        let fait = if self.faits.is_empty() { 0 } else { 0x20 };
        match &mut self.reponse { Some((0, _)) => 1 | fait, Some((n, _)) => { *n -= 1; fait } None => fait }
    }
    fn lit(&mut self) -> u8 { self.reponse.take().unwrap().1 }
    fn ecrit(&mut self, v: u8) { assert_eq!(self.occupe, 0); self.recus.push(v); self.occupe = 3; }
    fn commande(&mut self, v: u8) { self.ecrit(v) }
    fn patiente(&mut self, n: u32) -> bool { n < 50 }
}

#[test]
fn l_embarque_lit_ecrit_et_previent() {
    let mut p = Puce { memoire: (0..=255).collect(), faits: vec![0x66, 0x15], ..Default::default() };
    assert_eq!(embarque::lit(&mut p, 0x42), Some(0x42));
    assert_eq!(embarque::ecrit(&mut p, 0x42, 9), Some(()));
    p.reponse = Some((0, 77));
    assert_eq!(embarque::lit(&mut p, 0x42), Some(9), "une vieille reponse ne passe pas pour la nouvelle");
    assert_eq!((embarque::evenement(&mut p), embarque::evenement(&mut p), embarque::evenement(&mut p)), (Some(0x15), Some(0x66), None));
    let mut p = Puce { muet: true, ..Default::default() };
    assert_eq!((embarque::lit(&mut p, 0), embarque::ecrit(&mut p, 0, 0)), (None, None), "une puce muette ne bloque pas");
}
