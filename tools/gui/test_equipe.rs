// rustc --edition 2021 --test -O tools/gui/test_equipe.rs -o /tmp/t && /tmp/t
#[path = "../../src/gui/equipe.rs"]
mod equipe;
use equipe::Partage;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};

#[test]
fn chaque_lot_est_fait_une_fois_et_fini_au_retour() {
    static P: Partage = Partage::neuf();
    static FIN: AtomicBool = AtomicBool::new(false);
    let aides: Vec<_> = (0..4).map(|_| std::thread::spawn(|| while !FIN.load(Acquire) { P.aide() })).collect();
    for tour in 0..40_000usize {
        // Sur la pile : un aide en retard lirait une tache perimee.
        let vus: [AtomicU32; 37] = std::array::from_fn(|_| AtomicU32::new(0));
        let n = tour % 38;
        P.par_lots(n, &|i| { vus[i].fetch_add(1, Relaxed); }, || {}, std::thread::yield_now);
        for (i, v) in vus.iter().enumerate() {
            assert_eq!(v.load(Relaxed), (i < n) as u32, "tour {tour} lot {i}");
        }
    }
    FIN.store(true, Release);
    aides.into_iter().for_each(|a| a.join().unwrap());
    assert!(P.aides.load(Relaxed) > 0, "personne n'a aide");
}

#[test]
fn sans_aide_l_appelant_fait_tout() {
    let p = Partage::neuf();
    let n = AtomicU32::new(0);
    p.par_lots(100, &|_| { n.fetch_add(1, Relaxed); }, || {}, || panic!("rien a attendre"));
    assert_eq!(n.load(Relaxed), 100);
}

#[test]
fn un_appel_imbrique_ne_bloque_pas() {
    let p = Partage::neuf();
    let n = AtomicU32::new(0);
    p.par_lots(4, &|_| p.par_lots(5, &|_| { n.fetch_add(1, Relaxed); }, || {}, || {}), || {}, || {});
    assert_eq!(n.load(Relaxed), 20);
}

/// BOUCHAUD_BUREAU_RELEVE_V1 : l'appelant meurt au milieu ; plus personne ne lit
/// sa pile, et le travail suivant se fait.
#[test]
fn un_travail_abandonne_libere_les_aides() {
    static P: Partage = Partage::neuf();
    static FIN: AtomicBool = AtomicBool::new(false);
    let aides: Vec<_> = (0..3).map(|_| std::thread::spawn(|| while !FIN.load(Acquire) { P.aide() })).collect();
    for _ in 0..200 {
        let mort = std::panic::catch_unwind(|| P.par_lots(1_000, &|_| {}, || panic!("le bureau tombe"), || {}));
        assert!(mort.is_err());
        assert!(P.abandonne(|| { std::thread::yield_now(); true }));
        let n = AtomicU32::new(0);
        P.par_lots(20, &|_| { n.fetch_add(1, Relaxed); }, || {}, std::thread::yield_now);
        assert_eq!(n.load(Relaxed), 20);
    }
    FIN.store(true, Release);
    aides.into_iter().for_each(|a| a.join().unwrap());
}
