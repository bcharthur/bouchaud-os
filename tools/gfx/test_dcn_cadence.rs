#![allow(dead_code)]
//! Preuve hote du calcul de frequence d'ecran (`src/drivers/display/dcn_cadence.rs`,
//! partie pure incluse telle quelle ; la lecture materielle est hors test).

#[path = "../../src/drivers/display/dcn_cadence.rs"]
mod dcn_cadence;

use dcn_cadence::*;

const fn r(trame: u32, t_ns: u64) -> Repere { Repere { trame, t_ns } }

#[test]
fn soixante_hz_exacts() {
    // 60 images en une seconde, reperes pris sur les fronts.
    assert_eq!(frequence_mhz(r(100, 0), r(160, 1_000_000_000)), Some(60_000));
}

#[test]
fn ecran_cea_a_59_94() {
    // 60/1,001 Hz : 1 000 images en 16,683 s.
    let duree = 1_000u64 * 1_001_000_000_000 / 60_000;
    let mhz = frequence_mhz(r(0, 5), r(1_000, 5 + duree)).unwrap();
    assert_eq!(mhz, 59_940);
}

#[test]
fn cent_quarante_quatre_et_debordement_du_compteur() {
    // Compteur 24 bits qui deborde entre les deux reperes.
    let a = r(0x00ff_ff00, 0);
    let b = r(0x0000_0010, 1_000_000_000 * 0x110 / 144);
    assert_eq!(frequence_mhz(a, b), Some(144_000));
}

#[test]
fn mesures_refusees() {
    assert_eq!(frequence_mhz(r(5, 10), r(5, 1_000_000_010)), None, "image arretee");
    assert_eq!(frequence_mhz(r(5, 10), r(65, 10)), None, "duree nulle");
    assert_eq!(frequence_mhz(r(5, 10), r(65, 5)), None, "temps qui recule");
    assert!(plausible(59_951) && plausible(240_000));
    assert!(!plausible(5_000) && !plausible(1_000_000));
}

#[test]
fn horloge_pixel_coherente() {
    // 1920x1080@60 CEA : total 2200x1125 (registres : total - 1), 148,5 MHz.
    assert_eq!(horloge_pixel_khz(60_000, 2199, 1124), 148_500);
}

#[test]
fn cent_vingt_hz_progressif_et_100_hz() {
    assert_eq!(frequence_mhz(r(100, 1), r(340, 2_000_000_001)), Some(120_000));
    assert_eq!(horloge_pixel_khz(120_000, 2199, 1124), 297_000);
    assert_eq!(horloge_pixel_khz(100_000, 2639, 1124), 297_000);
}

#[test]
fn phase_verticale_reelle_et_retour_a_zero() {
    assert_eq!(phase_ligne_ns(1100, 1100, 1125, 16_875_000), Some(0));
    assert_eq!(phase_ligne_ns(5, 1100, 1125, 16_875_000), Some(450_000));
    assert_eq!(phase_ligne_ns(1125, 0, 1125, 1), None);
    assert_eq!(phase_ligne_ns(1, 0, 0, 1), None);
    assert_eq!(phase_ligne_ns(0, u32::MAX, 1125, 1), None);
}
