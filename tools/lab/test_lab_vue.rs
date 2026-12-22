//! BOUCHAUD_LAB_VUE_DIRECTE_V1 : seules les tuiles changees partent.
//! rustc --test --edition 2021 tools/lab/test_lab_vue.rs -o /tmp/t && /tmp/t
extern crate alloc;
#[path = "../../src/net/diag_distant/qoi.rs"]
mod qoi;
#[path = "../../src/net/diag_distant/vue.rs"]
mod vue;
use vue::*;

const L: usize = 200;
const H: usize = 130;

/// Tout ce qui part vraiment : les tuiles repeintes a l'identique n'y sont pas.
fn tout(v: &Vue, o: &mut Ombre, t: &[u32]) -> Vec<usize> {
    let (mut s, mut partis, mut d) = (Vec::new(), Vec::new(), 0);
    while let Some(i) = v.prochaine(d) {
        let avant = s.len();
        match v.encode(i, t, o, &mut s) {
            Sort::Envoyee => { assert!(s.len() > avant); partis.push(i) }
            Sort::Identique => assert_eq!(s.len(), avant),
            autre => panic!("{autre:?}"),
        }
        d = i + 1;
    }
    partis
}

#[test]
fn le_premier_envoi_est_complet_puis_rien() {
    let (v, mut o) = (Vue::neuve(), Ombre::neuve());
    assert!(!v.active());
    assert!(v.commence(&mut o, L, H));
    // Noir compris : le client ne sait encore rien.
    let t = vec![0; L * H];
    assert_eq!(tout(&v, &mut o, &t), (0..12).collect::<Vec<_>>());
    assert_eq!(tout(&v, &mut o, &t), []);
}

#[test]
fn une_presentation_identique_n_envoie_rien() {
    let (v, mut o) = (Vue::neuve(), Ombre::neuve());
    v.commence(&mut o, L, H);
    let mut t = vec![7u32; L * H];
    tout(&v, &mut o, &t);
    // L'octet de poids fort n'est pas une couleur.
    t.fill(0xff00_0007);
    v.presente(0, 0, L, H);
    assert_eq!(tout(&v, &mut o, &t), []);
    t[70 * L + 65] = 8;
    v.presente(0, 0, 64, H);
    assert_eq!(tout(&v, &mut o, &t), [], "hors du rectangle presente");
    v.presente(0, 0, usize::MAX, usize::MAX);
    assert_eq!(tout(&v, &mut o, &t), [5]);
}

#[test]
fn un_changement_pendant_l_envoi_repart() {
    let (v, mut o) = (Vue::neuve(), Ombre::neuve());
    v.commence(&mut o, L, H);
    let mut t = vec![0u32; L * H];
    tout(&v, &mut o, &t);
    t[0] = 1;
    v.presente(0, 0, 1, 1);
    assert_eq!(v.encode(0, &t, &mut o, &mut Vec::new()), Sort::Envoyee);
    t[1] = 1;
    v.presente(1, 0, 1, 1);
    assert_eq!(v.prochaine(3), Some(0));
    assert_eq!(tout(&v, &mut o, &t), [0]);
}

#[test]
fn une_trame_en_cours_n_est_pas_lue() {
    let (v, mut o) = (Vue::neuve(), Ombre::neuve());
    v.commence(&mut o, L, H);
    let mut t = vec![0u32; L * H];
    tout(&v, &mut o, &t);
    v.debut_trame();
    t[0] = 0xbad;
    v.presente(0, 0, 1, 1);
    let mut s = Vec::new();
    for _ in 0..25 {
        assert_eq!(v.encode(0, &t, &mut o, &mut s), Sort::Occupee);
        assert_eq!(v.prochaine(0), Some(0), "la tuile reste due");
    }
    assert!(s.is_empty());
    t[0] = 5;
    v.fin_trame();
    assert_eq!(v.encode(0, &t, &mut o, &mut s), Sort::Envoyee);
    // Un bureau qui ne s'arrete jamais de dessiner n'affame pas le client.
    v.debut_trame();
    t[0] = 6;
    v.presente(0, 0, 1, 1);
    let n = (0..100).position(|_| v.encode(0, &t, &mut o, &mut s) == Sort::Envoyee);
    assert_eq!(n, Some(25));
}

/// Un fil peint des trames unies, l'autre lit : aucune tuile ne melange deux
/// trames, et la derniere image finit par arriver.
#[test]
fn aucune_tuile_dechiree_entre_deux_fils() {
    use std::sync::atomic::{AtomicU32, Ordering::*};
    let v = Vue::neuve();
    let mut o = Ombre::neuve();
    v.commence(&mut o, L, H);
    let t: Vec<AtomicU32> = (0..L * H).map(|_| AtomicU32::new(0)).collect();
    // SAFETY : meme disposition ; le lecteur lit en volatile, comme le noyau.
    let vu: &[u32] = unsafe { std::slice::from_raw_parts(t.as_ptr() as *const u32, t.len()) };
    let fini = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|e| {
        e.spawn(|| {
            for n in 1..=3000u32 {
                v.debut_trame();
                t.iter().for_each(|p| p.store(n, Relaxed));
                v.presente(0, 0, L, H);
                v.fin_trame();
                std::thread::sleep(std::time::Duration::from_micros(60));
            }
            fini.store(true, Release);
        });
        let (mut envoyees, mut d) = (0, 0);
        loop {
            let f = fini.load(Acquire);
            let Some(i) = v.prochaine(d) else { if f { break } else { continue } };
            let mut s = Vec::new();
            match v.encode(i, vu, &mut o, &mut s) {
                // Unie : un pixel puis des repetitions, donc tres courte.
                Sort::Envoyee => { assert!(s.len() < 120, "tuile {i} dechiree : {}", s.len()); envoyees += 1; d = i + 1 }
                Sort::Identique => d = i + 1,
                Sort::Occupee => std::thread::sleep(std::time::Duration::from_micros(20)),
                Sort::Refusee => panic!(),
            }
        }
        assert!(envoyees > 100, "{envoyees}");
    });
    v.presente(0, 0, L, H);
    let dernier = vec![3000; L * H];
    assert_eq!(tout(&v, &mut o, &dernier), [], "la derniere trame est arrivee");
}

#[test]
fn les_bords_et_le_cadrage_sont_justes() {
    let (v, mut o) = (Vue::neuve(), Ombre::neuve());
    v.commence(&mut o, L, H);
    let t = vec![0; L * H];
    let mut s = Vec::new();
    assert_eq!(v.encode(11, &t, &mut o, &mut s), Sort::Envoyee);
    assert_eq!(s[0], BLOC_TUILE);
    assert_eq!(u32::from_le_bytes(s[1..5].try_into().unwrap()) as usize, s.len() - 5);
    assert_eq!(&s[5..11], &[3, 2, b'q', b'o', b'i', b'f']);
    assert_eq!(u32::from_be_bytes(s[11..15].try_into().unwrap()), 8);
    assert_eq!(u32::from_be_bytes(s[15..19].try_into().unwrap()), 2);
    v.arrete();
    tout(&v, &mut o, &t);
    v.presente(0, 0, L, H);
    assert_eq!(v.prochaine(0), None, "sans client, rien n'est marque");
    assert!(v.commence(&mut o, L, H));
    assert_eq!(tout(&v, &mut o, &t).len(), 12, "une nouvelle session repart de zero");
    assert_eq!(v.encode(0, &t[1..], &mut o, &mut s), Sort::Refusee);
}

#[test]
fn rectangles_partiels_et_largeurs_impaires() {
    for l in [1, 2, 3, 63, 64, 65, 129] {
        let (v, mut o) = (Vue::neuve(), Ombre::neuve());
        let h = 3;
        let mut t = vec![0; l * h];
        assert!(v.commence(&mut o, l, h));
        tout(&v, &mut o, &t);
        for x in 0..l {
            for n in [1, 2, 5, 64, 129] {
                let fin = (x + n).min(l);
                for p in &mut t[l + x..l + fin] { *p += 1; }
                v.presente(x, 1, n, 1);
                assert_eq!(tout(&v, &mut o, &t), (x / 64..=(fin - 1) / 64).collect::<Vec<_>>());
                v.presente(0, 0, l, h);
                assert!(tout(&v, &mut o, &t).is_empty());
            }
        }
    }
}

#[test]
fn tourniquet_sur_plusieurs_mots_et_dernier_mot_partiel() {
    let (v, mut o) = (Vue::neuve(), Ombre::neuve());
    let (l, h) = (13 * TUILE, 11 * TUILE);
    assert!(v.commence(&mut o, l, h));
    let mut t = vec![0; l * h];
    assert_eq!(tout(&v, &mut o, &t).len(), 143);
    let indices = [0, 62, 63, 64, 128, 142];
    for i in indices {
        t[(i / 13 * l + i % 13) * TUILE] = 1;
        v.presente(i % 13 * TUILE, i / 13 * TUILE, 1, 1);
    }
    for d in 0..=145 {
        let attendu = indices.iter().copied().find(|&i| i >= d).unwrap_or(0);
        assert_eq!(v.prochaine(d), Some(attendu));
    }
    assert_eq!(v.encode(usize::MAX, &t, &mut o, &mut Vec::new()), Sort::Refusee);
    assert_eq!(tout(&v, &mut o, &t), indices);
    assert_eq!(v.prochaine(usize::MAX), None);
    // Ecran entier : exactement les 143 tuiles, sans bit au-dela.
    v.presente(0, 0, l, h);
    t.iter_mut().for_each(|p| *p += 1);
    assert_eq!(tout(&v, &mut o, &t), (0..143).collect::<Vec<_>>());
}
