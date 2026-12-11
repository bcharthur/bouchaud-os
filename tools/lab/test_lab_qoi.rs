extern crate alloc;
#[path = "../../src/net/diag_distant/qoi.rs"]
mod qoi;

/// Motif qui passe par tous les codes : aplats, degrade doux, sauts, rappels.
fn motif(x: usize, y: usize) -> u32 {
    match y % 4 {
        0 => 0x102030,
        1 => (x as u32 % 256) * 0x010101,
        2 => (x as u32).wrapping_mul(2_654_435_761) & 0xffffff,
        _ => [0xff0000, 0x00ff00, 0x0000ff][x % 3],
    }
}

#[test]
fn entete_fin_et_aplat_compresse() {
    let s = qoi::encode(100, 50, |_, _| 0x334455).unwrap();
    assert_eq!(&s[..4], b"qoif");
    assert_eq!(&s[4..12], &[0, 0, 0, 100, 0, 0, 0, 50]);
    assert_eq!(&s[s.len() - 8..], &[0, 0, 0, 0, 0, 0, 0, 1]);
    assert!(s.len() < 14 + 8 + 100, "aplat : {} octets", s.len());
}

#[test]
fn ecrit_un_temoin_pour_le_decodeur_python() {
    let s = qoi::encode(317, 41, motif).unwrap();
    if let Ok(chemin) = std::env::var("QOI_TEMOIN") {
        std::fs::write(chemin, &s).unwrap();
    }
}
