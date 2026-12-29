//! Banc hote de `place_de_depart` : le nouveau demarrage ecrit apres le dernier.
//! `rustc --test --edition 2021 tools/blackbox/test_blackbox_depart.rs`
#[path = "../../src/kernel/debug/blackbox_depart.rs"]
mod blackbox_depart;
use blackbox_depart::{fin_a_garder, place_de_depart, places_anneau, COFFRE};

type Volume = Vec<Option<(u64, u64)>>;

fn demarre(v: &mut Volume, id: u64, enregistrements: u64) -> (u64, u32) {
    let mut lectures = 0;
    let n = v.len() as u64;
    let depart = place_de_depart(n, |p| { lectures += 1; v[p as usize] });
    for seq in 1..=enregistrements {
        v[((depart + seq - 1) % n) as usize] = Some((id, seq));
    }
    (depart, lectures)
}

#[test]
fn les_demarrages_se_suivent_et_gardent_la_fin_du_precedent() {
    for places in [7u64, 64, 1000, 16384] {
        let mut v: Volume = vec![None; places as usize];
        let mut attendu = 0;
        let mut graine = 12345u64;
        for id in 100..160 {
            graine = graine.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = 1 + (graine >> 33) % (places * 2);
            let precedent: Vec<_> = v.iter().flatten().filter(|e| e.0 == id - 1).copied().collect();
            let (depart, lectures) = demarre(&mut v, id, n);
            assert_eq!(depart, attendu, "places={places} id={id}");
            assert!(lectures <= 64 * 16, "{lectures} lectures");
            attendu = (depart + n) % places;
            // Tant qu'il reste de la place, le dernier mot du precedent survit.
            if n < places {
                if let Some(dernier) = precedent.iter().max() {
                    assert!(v.iter().flatten().any(|e| e == dernier), "fin de {} perdue", id - 1);
                }
            }
        }
    }
}

#[test]
fn volume_neuf_ou_illisible() {
    assert_eq!(place_de_depart(100, |_| None), 0);
    assert_eq!(place_de_depart(0, |_| None), 0);
}

/// L'etat laisse par l'ancien noyau : place = numero % places, depuis zero.
#[test]
fn volume_ecrit_par_l_ancien_noyau() {
    let n = 16384u64;
    let mut v: Volume = vec![None; n as usize];
    for seq in 1..=98_700u64 { v[(seq % n) as usize] = Some((1, seq)); }
    assert_eq!(place_de_depart(n, |p| v[p as usize]), 98_701 % n);
    for seq in 1..=11_945u64 { v[(seq % n) as usize] = Some((2, seq)); }
    assert_eq!(place_de_depart(n, |p| v[p as usize]), 11_946);
}

#[test]
fn la_fin_d_un_demarrage_panique_part_au_coffre() {
    let n = places_anneau(16384);
    assert_eq!(n, 16384 - COFFRE);
    assert_eq!(places_anneau(100), 100);
    // Le demarrage 2 occupe les places 5..205 et finit par sa panique, suivie
    // de dix enregistrements du journal ; `depart` peut etre passe par zero.
    for decalage in [0, n - 100] {
        let ou = |seq: u64| (5 + decalage + seq) % n;
        let lit = |fatale: u64| move |p: u64| (0..200).find(|s| ou(*s) == p).map(|s| (2, s == fatale));
        assert_eq!(fin_a_garder(n, ou(200), lit(189)), COFFRE);
        assert_eq!(fin_a_garder(n, ou(200), lit(999)), 0, "aucune panique : rien a garder");
        assert_eq!(fin_a_garder(n, ou(200), lit(20)), 0, "une fin trop ancienne n'est pas celle du demarrage");
    }
    // Un demarrage court : on s'arrete au precedent.
    let lit = |p: u64| match p { 0..=9 => Some((1, true)), 10..=14 => Some((2, p == 12)), _ => None };
    assert_eq!(fin_a_garder(n, 15, lit), 5);
    assert_eq!(fin_a_garder(n, 10, |p| lit(p)), 10);
    assert_eq!(fin_a_garder(50, 10, lit), 0);
}
