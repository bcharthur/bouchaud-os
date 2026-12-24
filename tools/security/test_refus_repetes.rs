//! Le journal des refus : rien de nouveau n'est tu, une boucle ne l'inonde pas.
#[path = "../../src/kernel/security/repetition.rs"]
mod repetition;
use repetition::{cle, Repetitions};

#[test]
fn une_boucle_ne_remplit_plus_le_journal() {
    let mut r = Repetitions::new();
    let k = cle(74, 0, "open-path", 2, "/dev/input/event0", "privileged-device");
    let ecrites: Vec<u64> = (0..9196).filter_map(|_| r.note(k)).collect();
    assert_eq!(ecrites, [1, 2, 3, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192]);
}

#[test]
fn un_refus_different_s_ecrit_toujours() {
    let base = (74, 0, "open-path", 2u64, "/dev/input/event0", "privileged-device");
    let k = |b: (u32, u32, &str, u64, &str, &str)| cle(b.0, b.1, b.2, b.3, b.4, b.5);
    let variantes = [
        (75, 0, base.2, base.3, base.4, base.5),
        (74, 1, base.2, base.3, base.4, base.5),
        (74, 0, "fs-create", base.3, base.4, base.5),
        (74, 0, base.2, 3, base.4, base.5),
        (74, 0, base.2, base.3, "/dev/input/event1", base.5),
        (74, 0, base.2, base.3, base.4, "outside-sandbox"),
    ];
    let mut r = Repetitions::new();
    for _ in 0..1000 {
        r.note(k(base));
    }
    for v in variantes {
        assert_eq!(r.note(k(v)), Some(1), "{v:?}");
    }
}

#[test]
fn seize_peripheriques_sondes_en_boucle_restent_bornes() {
    let mut r = Repetitions::new();
    let mut lignes = 0;
    for _ in 0..1000 {
        for e in 0..16 {
            let c = format!("/dev/input/event{e}");
            lignes += r.note(cle(74, 0, "open-path", 2, &c, "x")).is_some() as u32;
        }
    }
    assert_eq!(lignes, 16 * 11);
}

#[test]
fn une_table_pleine_reecrit_au_lieu_de_taire() {
    let mut r = Repetitions::new();
    for tour in 0..3 {
        for n in 0..65u64 {
            assert_eq!(r.note(n + 1), Some(1), "tour {tour}");
        }
    }
}
