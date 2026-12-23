// rustc --edition 2021 --test tools/lab/test_lab_gestes.rs
#[path = "../../src/net/diag_distant/gestes.rs"]
mod gestes;
use gestes::*;
fn g(x: i32, y: i32, ms: u32, courbe: i32) -> Geste { Geste { x, y, ms, boutons: 1, molette: 0, courbe } }

#[test]
fn une_main_accelere_puis_freine_et_arrive() {
    let mut f = File::neuve();
    assert!(f.ajoute(g(1100, 100, 200, 0)));
    let mut v = vec![]; let mut ici = (100, 100);
    while let Some(r) = f.rapport(1000, ici) { ici = (r.x, r.y); v.push(r.x); }
    assert_eq!((v.len(), v[0], *v.last().unwrap()), (201, 100, 1100));
    let pas: Vec<_> = v.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(pas.iter().all(|p| *p >= 0) && pas[..10].iter().sum::<i32>() < 5 && pas[95..105].iter().max().unwrap() >= &9);
}
#[test]
fn l_arc_s_ecarte_du_trajet_et_revient() {
    let mut f = File::neuve();
    f.ajoute(g(1000, 0, 100, 64));
    let mut haut = 0; let mut fin = (0, 0);
    while let Some(r) = f.rapport(1000, (0, 0)) { haut = haut.max(r.y); fin = (r.x, r.y); }
    assert!((230..=250).contains(&haut), "{haut}");
    assert_eq!(fin, (1000, 0));
}
#[test]
fn la_suite_garde_sa_duree_malgre_les_reveils_tardifs() {
    let mut f = File::neuve();
    for i in 0..10 { f.ajoute(g(i * 50, 0, 50, 0)); }
    assert_eq!(f.attente_ms(), 500);
    let mut t = 0;
    while f.rapport(3700, (0, 0)).is_some() { t += 3700; }
    assert!((495_000..=512_000).contains(&t), "{t}");
}
#[test]
fn la_file_est_bornee_et_se_vide() {
    let mut f = File::neuve();
    assert_eq!((0..200).filter(|_| f.ajoute(g(1, 1, 5, 0))).count(), 128);
    f.vide();
    assert!(f.rapport(1000, (0, 0)).is_none() && f.attente_ms() == 0);
}
