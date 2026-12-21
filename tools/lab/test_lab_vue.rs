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

fn tout(v: &Vue) -> Vec<usize> {
    let (mut s, mut t, mut d) = (Vec::new(), Vec::new(), 0);
    while let Some(i) = v.prochaine(d) {
        assert!(v.encode(i, &mut s));
        t.push(i);
        d = i + 1;
    }
    t
}

#[test]
fn le_premier_envoi_est_complet_puis_rien() {
    let v = Vue::neuve();
    assert!(!v.active());
    assert!(v.commence(L, H, |x, y| (x * y) as u32));
    assert_eq!(tout(&v), (0..12).collect::<Vec<_>>());
    assert_eq!(tout(&v), []);
}

#[test]
fn une_presentation_identique_n_envoie_rien() {
    let v = Vue::neuve();
    v.commence(L, H, |_, _| 7);
    tout(&v);
    let mut t = vec![0xff00_0007u32; L * H];
    v.presente(&t, 0, 0, L, H);
    assert_eq!(tout(&v), []);
    t[70 * L + 65] = 8;
    v.presente(&t, 0, 0, 64, H);
    assert_eq!(tout(&v), [], "hors du rectangle presente");
    v.presente(&t, 0, 0, usize::MAX, usize::MAX);
    assert_eq!(tout(&v), [5]);
}

#[test]
fn un_changement_pendant_l_envoi_repart() {
    let v = Vue::neuve();
    v.commence(L, H, |_, _| 0);
    tout(&v);
    let mut t = vec![0u32; L * H];
    t[0] = 1;
    v.presente(&t, 0, 0, 1, 1);
    let mut s = Vec::new();
    v.encode(0, &mut s);
    t[1] = 1;
    v.presente(&t, 1, 0, 1, 1);
    assert_eq!(v.prochaine(3), Some(0));
}

#[test]
fn les_bords_et_le_cadrage_sont_justes() {
    let v = Vue::neuve();
    v.commence(L, H, |_, _| 0);
    let mut s = Vec::new();
    v.encode(11, &mut s);
    assert_eq!(s[0], BLOC_TUILE);
    assert_eq!(u32::from_le_bytes(s[1..5].try_into().unwrap()) as usize, s.len() - 5);
    assert_eq!(&s[5..11], &[3, 2, b'q', b'o', b'i', b'f']);
    assert_eq!(u32::from_be_bytes(s[11..15].try_into().unwrap()), 8);
    assert_eq!(u32::from_be_bytes(s[15..19].try_into().unwrap()), 2);
    v.arrete();
    v.presente(&vec![9; L * H], 0, 0, L, H);
    tout(&v);
    assert!(v.commence(L, H, |_, _| 1), "une nouvelle session reprend l'ombre");
    assert!(!v.commence(L + 1, H, |_, _| 1));
}

#[test]
fn paires_impaires_et_rectangles_partiels() {
    for l in [1,2,3,63,64,65,129] {
        let v=Vue::neuve();
        let h=3;
        let mut t=vec![0;l*h];
        assert!(v.commence(l,h,|_,_|0));
        tout(&v);
        for x in 0..l {
            for n in [1,2,5,64,129] {
                let fin=(x+n).min(l);
                for p in &mut t[l+x..l+fin] { *p+=1; }
                v.presente(&t,x,1,n,1);
                assert_eq!(tout(&v),(x/64..=(fin-1)/64).collect::<Vec<_>>());
                v.presente(&t,0,0,l,h);
                assert!(tout(&v).is_empty());
            }
        }
    }
}

#[test]
fn tourniquet_sur_plusieurs_mots_et_dernier_mot_partiel() {
    let v = Vue::neuve();
    let (l, h) = (13*TUILE, 11*TUILE);
    assert!(v.commence(l, h, |_, _| 0));
    assert_eq!(tout(&v).len(), 143);
    let mut t = vec![0; l*h];
    let indices = [0, 62, 63, 64, 128, 142];
    for i in indices {
        t[(i/13*l + i%13)*TUILE] = 1;
    }
    v.presente(&t, 0, 0, l, h);
    for d in 0..=145 {
        let attendu = indices.iter().copied().find(|&i| i >= d).unwrap_or(0);
        assert_eq!(v.prochaine(d), Some(attendu));
    }
    assert!(!v.encode(usize::MAX, &mut Vec::new()));
    assert_eq!(tout(&v), indices);
    assert_eq!(v.prochaine(usize::MAX), None);
}
