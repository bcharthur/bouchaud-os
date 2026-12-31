//! BOUCHAUD_NOYAU_RELEVE_V1 : combien de fois un morceau du noyau peut-il retomber ?
#[path = "../../src/kernel/releve.rs"]
#[allow(dead_code)]
mod releve;
use releve::{Decision::*, Essais};

#[test]
fn la_troisieme_ferme_tout_et_la_quatrieme_arrete() {
    let mut e = Essais::neufs();
    assert_eq!([0, 5_000, 9_000, 12_000, 13_000].map(|t| e.decide(t)), [Garde, Garde, Ferme, Arret, Arret]);
}

#[test]
fn une_minute_de_calme_efface_l_ardoise() {
    let mut e = Essais::neufs();
    assert_eq!([1_000, 2_000, 70_000, 71_000, 72_000, 200_000].map(|t| e.decide(t)), [Garde, Garde, Garde, Garde, Ferme, Garde]);
}
