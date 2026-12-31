//! `rustc --edition 2021 --test tools/gui/test_sceau.rs`
extern crate alloc;
#[path = "../../src/drivers/display/sceau_image.rs"]
mod sceau_image;
use sceau_image::*;

const L: usize = 200;
const H: usize = 120;
const PANNEAU: u32 = 0x00_11_22_33;
const BUREAU: u32 = 0x00_ff_00_ff;

fn image() -> Image { Image::prise(&vec![PANNEAU; L * H], L, (40, 30, 100, 60), 16).unwrap() }

/// Un bureau hostile a tout repeint : aucune de ses lignes n'atteint le panneau.
#[test]
fn le_bureau_ne_recouvre_jamais_le_panneau() {
    let (i, dessous) = (image(), vec![BUREAU; L]);
    for (x0, x1) in [(0, L), (40, 140), (50, 60), (0, 41), (139, 200), (90, 200)] {
        for y in 0..H {
            let mut ligne = vec![0xffff_ffffu32; L];
            i.ligne(y, x0, x1, &dessous, None, |x, p| ligne[x..x + p.len()].copy_from_slice(p));
            for x in 0..L {
                let nous = i.colonnes(y).is_some_and(|(a, b)| (a..b).contains(&x));
                let attendu = if !(x0..x1).contains(&x) { 0xffff_ffff } else if nous { PANNEAU } else { BUREAU };
                assert_eq!(ligne[x], attendu, "x={x} y={y} {x0}..{x1}");
            }
        }
    }
}

/// Seuls les coins arrondis restent au bureau : jamais plus de `rayon` + 1 points.
#[test]
fn les_coins_seuls_sont_laisses() {
    let i = image();
    for y in 30..90 {
        let bord = (y - 30).min(89 - y);
        match i.colonnes(y) {
            Some((a, b)) => {
                assert_eq!(a - 40, 140 - b);
                assert!(if bord >= 16 { a == 40 } else { a <= 40 + 17 });
                // Dedans : tout le segment est a moins d'un rayon du centre du coin.
                if bord < 16 { let (dx, dy) = (56 - a.min(56), 16 - bord); assert!(dx * dx + dy * dy <= 256, "y={y}"); }
            }
            None => assert!(bord == 0),
        }
    }
    assert!(i.colonnes(29).is_none() && i.colonnes(90).is_none());
}

#[test]
fn le_pointeur_passe_dessus_et_nulle_part_ailleurs() {
    let i = image();
    let mut fleche = vec![0u32; COTE_CURSEUR * COTE_CURSEUR];
    for y in 0..12 { for x in 0..8 { fleche[y * COTE_CURSEUR + x] = 0xffff_ffff; } }
    let c = Curseur { x: 135, y: 50, image: &fleche };
    let mut ligne = vec![0u32; L];
    i.ligne(55, 0, L, &vec![BUREAU; L], Some(&c), |x, p| ligne[x..x + p.len()].copy_from_slice(p));
    assert!(ligne[135..140].iter().all(|p| *p == 0x00ff_ffff));
    // Hors du panneau, le bureau dessine le sien.
    assert!(ligne[140..].iter().all(|p| *p == BUREAU) && ligne[134] == PANNEAU);
}

#[test]
fn une_demande_hors_de_l_ecran_est_refusee() {
    let v = vec![0; L * H];
    assert!(Image::prise(&v, L, (150, 0, 100, 60), 16).is_none());
    assert!(Image::prise(&v, L, (0, 100, 100, 60), 16).is_none());
    assert!(Image::prise(&v, L, (0, 0, 20, 20), 16).is_none());
    assert!(image().couverte((0, 0, L, H)) && image().couverte((40, 30, 140, 90)) && !image().couverte((41, 30, 140, 90)));
}
