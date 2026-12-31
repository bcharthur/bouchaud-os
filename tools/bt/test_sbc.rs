//! Banc hote du codeur SBC : longueurs, en-tete, signaux extremes.
//!     rustc --edition 2021 --test -o /tmp/sbc tools/bt/test_sbc.rs && /tmp/sbc
//! Avec `BO_SBC_SORTIE=dossier`, ecrit aussi `essai.pcm` et `essai.sbc`, pour les
//! passer a un decodeur exterieur (libsbc 1.3.1, 2026-12-30 : 44 a 49 dB).
#[path = "../../userland/services/bluetoothd/src/sbc.rs"]
mod sbc;
use sbc::*;

fn melodie(n: usize) -> Vec<i16> {
    let mut v = Vec::new();
    for i in 0..n * TRAMES {
        let t = i as f64 / 48000.0;
        let s = |f: f64, a: f64| (t * f * std::f64::consts::TAU).sin() * a;
        v.push((s(440.0, 9000.0) + s(3100.0, 3000.0)) as i16);
        v.push((s(660.0, 9000.0) + s(9500.0, 1500.0)) as i16);
    }
    v
}

#[test]
fn une_trame_a_la_longueur_de_la_norme() {
    for bitpool in [2u8, 32, 51, 53] {
        let mut c = Codeur::new(bitpool);
        for pcm in [melodie(1), vec![0; 256], vec![i16::MAX; 256], vec![i16::MIN; 256], Vec::new()] {
            let mut s = Vec::new();
            c.code(&pcm, &mut s);
            assert_eq!(s.len(), longueur(bitpool), "bitpool {bitpool}");
            assert_eq!(&s[..3], &[0x9C, 0xFD, bitpool]);
        }
    }
    assert_eq!(longueur(51), 115);
}

#[test]
fn un_fort_signal_ne_deborde_pas() {
    let mut c = Codeur::new(51);
    let carre: Vec<i16> = (0..256 * 20).map(|i| if (i / 14) % 2 == 0 { i16::MAX } else { i16::MIN }).collect();
    let mut s = Vec::new();
    for p in carre.chunks(256) { c.code(p, &mut s); }
    assert_eq!(s.len(), 20 * 115);
}

#[test]
fn ecrit_un_essai_pour_un_decodeur_exterieur() {
    let Ok(d) = std::env::var("BO_SBC_SORTIE") else { return };
    let pcm = melodie(750);
    let (mut c, mut s) = (Codeur::new(51), Vec::new());
    for p in pcm.chunks(256) { c.code(p, &mut s); }
    std::fs::write(format!("{d}/essai.sbc"), &s).unwrap();
    std::fs::write(format!("{d}/essai.pcm"), pcm.iter().flat_map(|e| e.to_le_bytes()).collect::<Vec<_>>()).unwrap();
}
