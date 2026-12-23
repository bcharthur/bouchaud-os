// rustc --edition 2021 --test tools/gui/test_ressenti.rs
#[path = "../../src/gui/ressenti.rs"]
mod ressenti;
use ressenti::*;
const MS: u64 = 1_000_000;
const P: u64 = 10 * MS;

/// Joue `n` trames de 10 ms ; `fond(i)` et `main(i)` decident de chacune.
fn joue(n: u64, fond: impl Fn(u64) -> Option<bool>, age: impl Fn(u64) -> Option<u64>) -> Vec<Releve> {
    let mut r = Ressenti::neuf();
    let mut v = vec![];
    for i in 1..=n {
        let t = 1000 * MS + i * P;
        v.extend(r.passe(t, P, fond(i).is_some()));
        r.trame(t, t + 5 * MS, P, fond(i), age(i).map(|a| t + 5 * MS - a));
    }
    v
}
fn pire(v: &[Releve]) -> u8 { v.iter().map(|r| r.indice).min().unwrap() }

#[test]
fn parfait_vaut_cent() {
    let v = joue(400, |_| Some(true), |_| Some(12 * MS));
    assert!(v.len() >= 6 && pire(&v) == 100, "{v:?}");
}
#[test]
fn un_fond_fige_sous_cent_trames_par_seconde_se_voit() {
    // Le defaut du 23/12 : toutes les trames partent, le fond n'avance plus.
    let v = joue(400, |i| Some(i < 100), |_| Some(12 * MS));
    let r = v.last().unwrap();
    assert!(r.trames >= 49 && r.indice == 0 && r.cause == Cause::FondFige, "{r:?}");
}
#[test]
fn les_reperes_annonces() {
    let trente = pire(&joue(400, |i| Some(i % 3 == 0), |_| None));
    assert!((20..=45).contains(&trente), "{trente}");
    let gel = pire(&joue(400, |i| Some(!(200..209).contains(&i)), |_| None));
    assert!((55..=80).contains(&gel), "{gel}");
    let long = pire(&joue(400, |i| Some(!(200..230).contains(&i)), |_| None));
    assert!(long < 10, "{long}");
}
#[test]
fn une_main_en_retard_se_voit() {
    let v = joue(400, |_| Some(true), |_| Some(55 * MS));
    assert!(pire(&v) < 40 && v.last().unwrap().cause == Cause::Main, "{v:?}");
}
#[test]
fn un_fond_immobile_expres_ne_coute_rien() {
    assert_eq!(pire(&joue(400, |_| None, |_| None)), 100);
    // Menu ouvert une seconde, puis referme : le temps de pause n'est pas un gel.
    assert_eq!(pire(&joue(400, |i| if (100..200).contains(&i) { None } else { Some(true) }, |_| None)), 100);
}
#[test]
fn les_releves_se_relisent_par_numero() {
    let r = |i: u32| Releve { t_ms: i as u64, indice: 42, cause: Cause::Main, gestes: 500, trames: 50, avances: 49, trou_us: 123_456, main_us: 9_000, main_max_us: 300_000 + i };
    for i in 0..60 { publie(&r(i)); }
    let (n, suite) = depuis(57);
    let v: Vec<_> = suite.collect();
    assert_eq!((n, v.len()), (60, 3));
    assert_eq!(format!("{:?}", v[2]), format!("{:?}", r(59)));
    assert_eq!(depuis(0).1.count(), GARDEES - 1);
}
