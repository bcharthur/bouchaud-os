//! BOUCHAUD_FUSEAU_PARIS_V1 : decalage de Paris contre des instants connus.
//!   rustc --edition 2021 --test tools/perf/test_fuseau.rs && ./test_fuseau
#[path = "../../src/arch/x86_64/fuseau.rs"]
mod fuseau;
use fuseau::{date_de, decalage_paris_s, jours_depuis_1970};

fn t(a: i64, mo: u32, j: u32, h: i64, mi: i64) -> i64 {
    jours_depuis_1970(a, mo, j) * 86_400 + h * 3600 + mi * 60
}

#[test]
fn jours_connus() {
    assert_eq!(jours_depuis_1970(1970, 1, 1), 0);
    assert_eq!(jours_depuis_1970(2000, 2, 29), 11_016);
    assert_eq!(t(2026, 12, 8, 16, 27) / 60, 1_796_747_249 / 60);
    for z in (-800_000..800_000).step_by(17) {
        let (a, m, j) = date_de(z);
        assert_eq!(jours_depuis_1970(a, m, j), z);
        assert!((1..=12).contains(&m) && (1..=31).contains(&j));
    }
}

#[test]
fn hiver_et_ete() {
    // Le Trigkey, 8 decembre 2026 : UTC+1.
    assert_eq!(decalage_paris_s(t(2026, 12, 8, 16, 52)), 3600);
    assert_eq!(decalage_paris_s(t(2026, 7, 14, 12, 0)), 7200);
    assert_eq!(decalage_paris_s(t(2026, 1, 1, 0, 0)), 3600);
}

#[test]
fn bascules_2026_et_2027() {
    // 2026 : dimanche 29 mars et dimanche 25 octobre ; 2027 : 28 mars, 31 octobre.
    for (a, mars, octobre) in [(2026, 29, 25), (2027, 28, 31), (2024, 31, 27)] {
        assert_eq!(decalage_paris_s(t(a, 3, mars, 0, 59)), 3600);
        assert_eq!(decalage_paris_s(t(a, 3, mars, 1, 0)), 7200);
        assert_eq!(decalage_paris_s(t(a, 10, octobre, 0, 59)), 7200);
        assert_eq!(decalage_paris_s(t(a, 10, octobre, 1, 0)), 3600);
    }
}
