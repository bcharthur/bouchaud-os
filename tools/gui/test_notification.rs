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
    lit(&mut p);
    p
}

/// Une largeur de dix caracteres.
fn lit(p: &mut Pile) {
    while let Some(d) = p.a_mesurer() { p.mesure(&d, en_lignes(&d, |t| t.chars().count() <= 10)); }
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
    let c = p.cadres(L, H)[1];
    assert_eq!(p.clic(L, H, c.x - 1, c.y + 5, 1500), None);
    assert_eq!(p.clic(L, H, c.x + 5, c.y + 5, 1500), Some(Cible::Usb));
    let x = croix(p.cadres(L, H)[0]);
    assert_eq!(p.clic(L, H, x.x + 2, x.y + 2, 1500), Some(Cible::Aucune));
    p.avance(1700);
    assert_eq!(p.visibles().count(), 0);
}

#[test]
fn la_zone_couvre_tout_ce_qui_se_peint() {
    for l in [320, 800, 1920, 3840] {
        let z = zone(l, H);
        let mut p = Pile::neuve();
        for i in 0..5 { p.pose(Icone::Autre, &format!("t{i}"), &"mot ".repeat(40), Cible::Aucune); }
        lit(&mut p);
        p.avance(1);
        let cadres = p.cadres(l, H);
        assert_eq!(cadres.len(), VISIBLES);
        for c in cadres {
            assert!(c.x >= 0 && c.x - OMBRE >= z.x && c.y - OMBRE >= z.y && c.y + c.h + OMBRE <= z.y + z.h);
            assert!(z.x + z.w == l);
        }
    }
}

/// BOUCHAUD_BULLE_ENTIERE_V1
#[test]
fn une_phrase_longue_se_lit_jusqu_au_bout() {
    let l = |t: &str| en_lignes(t, |t| t.chars().count() <= 10);
    assert_eq!(l("court"), ["court"]);
    assert_eq!(l(""), [""]);
    assert_eq!(l("la clé est retirée"), ["la clé est", "retirée"]);
    // Trop longue : tout le reste est sur la derniere, que le bureau termine par « … ».
    assert_eq!(l("un deux trois quatre cinq six sept"), ["un deux", "trois", "quatre cinq six sept"]);
    // Un mot plus large que la bulle ne bloque pas les suivants.
    assert_eq!(l("anticonstitutionnellement dit"), ["anticonstitutionnellement", "dit"]);
}

#[test]
fn la_bulle_grandit_et_pousse_la_suivante() {
    let mut p = Pile::neuve();
    p.pose(Icone::Alerte, "a", "la clé est retirée", Cible::Permissions);
    p.pose(Icone::Alerte, "b", "court", Cible::Usb);
    // Pas encore mesuree : elle ne se montre pas a moitie.
    p.avance(1000);
    assert_eq!(p.visibles().count(), 0);
    lit(&mut p);
    p.avance(1000);
    p.avance(1500);
    let c = p.cadres(L, H);
    assert_eq!((c[0].h, c[1].h), (HAUTEUR + INTERLIGNE, HAUTEUR));
    assert_eq!(c[1].y, c[0].y + c[0].h + ESPACE);
    assert_eq!(p.clic(L, H, c[0].x + 5, c[0].y + c[0].h - 1, 1500), Some(Cible::Permissions));
}

#[test]
fn une_phrase_ne_se_cache_ni_ne_deborde() {
    assert_eq!(phrase("Le thé est prêt".as_bytes()).as_deref(), Some("Le thé est prêt"));
    assert_eq!(phrase("a\u{202e}b\u{200b}c\x07\nsuite".as_bytes()).as_deref(), Some("abc"));
    assert_eq!(phrase("é".repeat(500).as_bytes()).unwrap().chars().count(), 160);
    for vide in [&b""[..], b"  \n x", "\u{200b}".as_bytes(), &[0xff, 0xfe]] { assert_eq!(phrase(vide), None); }
}

#[test]
fn trois_avis_en_trente_secondes() {
    let mut c = Cadence::default();
    assert!([0, 10, 20].iter().all(|&t| c.accepte(t)));
    assert!(!c.accepte(30) && !c.accepte(29_999));
    // Un refus ne repousse pas la suite.
    assert!(c.accepte(30_001) && !c.accepte(30_002) && c.accepte(30_010));
}

#[test]
fn la_meme_annonce_ne_se_repete_pas() {
    let mut p = pile(1);
    p.pose(Icone::Souris, "t0", "d", Cible::Usb);
    p.avance(1);
    assert_eq!(p.visibles().count(), 1);
}
