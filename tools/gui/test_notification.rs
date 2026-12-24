//! `rustc --edition 2021 --test tools/gui/test_notification.rs`
#![allow(dead_code)]
extern crate alloc;
#[path = "../../src/gui/atelier/notification.rs"]
mod notification;
use notification::*;

const L: i32 = 1920;
const H: i32 = 30;

fn pile(n: usize) -> Pile {
    let mut p = Pile::neuve();
    for i in 0..n { p.pose(Icone::Souris, &format!("t{i}"), "d", Cible::Usb); }
    p
}

#[test]
fn une_bulle_entre_reste_puis_sort() {
    let mut p = pile(1);
    let (change, prochaine) = p.avance(1000);
    assert!(change && prochaine == Some(1001));
    assert!(p.visibles().next().unwrap().decalage(1000) > LARGEUR);
    // Immobile et lisible : aucune trame demandee avant la sortie.
    let (change, prochaine) = p.avance(2000);
    assert!(!change);
    assert_eq!(prochaine, Some(7000));
    assert_eq!(p.visibles().next().unwrap().decalage(2000), 0);
    assert!(p.avance(7000).0);
    // Partie : un dernier changement l'efface, puis plus rien.
    assert_eq!(p.avance(7200), (true, None));
    assert_eq!(p.avance(7300), (false, None));
}

#[test]
fn l_arrivee_exacte_est_peinte() {
    let mut p = pile(1);
    p.avance(1000);
    p.avance(1215);
    // Le tour qui suit l'animation peint la position finale.
    assert!(p.avance(1222).0);
    assert_eq!(p.visibles().next().unwrap().decalage(1222), 0);
}

#[test]
fn au_plus_trois_bulles_les_autres_attendent() {
    let mut p = pile(5);
    p.avance(1000);
    assert_eq!(p.visibles().count(), VISIBLES);
    p.avance(7300);
    assert_eq!(p.visibles().count(), 2);
    let mut p = pile(100);
    p.avance(1);
    assert_eq!(p.visibles().next().unwrap().titre, "t84");
}

#[test]
fn un_clic_ouvre_la_croix_ferme() {
    let mut p = pile(2);
    p.avance(1000);
    p.avance(1500);
    let c = cadre(L, H, 1);
    assert_eq!(p.clic(L, H, c.x - 1, c.y + 5, 1500), None);
    assert_eq!(p.clic(L, H, c.x + 5, c.y + 5, 1500), Some(Cible::Usb));
    let x = croix(cadre(L, H, 0));
    assert_eq!(p.clic(L, H, x.x + 2, x.y + 2, 1500), Some(Cible::Aucune));
    p.avance(1700);
    assert_eq!(p.visibles().count(), 0);
}

#[test]
fn la_zone_couvre_tout_ce_qui_se_peint() {
    for l in [320, 800, 1920, 3840] {
        let z = zone(l, H);
        for r in 0..VISIBLES {
            let c = cadre(l, H, r);
            assert!(c.x >= 0 && c.x - OMBRE >= z.x && c.y - OMBRE >= z.y && c.y + c.h + OMBRE <= z.y + z.h);
            assert!(z.x + z.w == l);
        }
    }
}

#[test]
fn la_meme_annonce_ne_se_repete_pas() {
    let mut p = pile(1);
    p.pose(Icone::Souris, "t0", "d", Cible::Usb);
    p.avance(1);
    assert_eq!(p.visibles().count(), 1);
}
