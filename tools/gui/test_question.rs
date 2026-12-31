//! `rustc --edition 2021 --test tools/gui/test_question.rs`
#![allow(dead_code)]
#[path = "../../src/gui/atelier/question.rs"]
mod question;
use question::*;

const ECRANS: [(i32, i32); 3] = [(1920, 30), (1280, 30), (800, 30)];

fn milieu(c: Cadre) -> (i32, i32) { (c.x + c.w / 2, c.y + c.h / 2) }

#[test]
fn les_boutons_sont_dans_le_cadre_et_ne_se_touchent_pas() {
    for (l, h) in ECRANS {
        let c = cadre(l, h);
        assert!(c.x >= OMBRE && c.x + c.w + OMBRE <= l && c.y > h);
        let (p, r) = (bouton_permettre(c), bouton_refuser(c));
        for b in [p, r] { assert!(c.contient(b.x, b.y) && c.contient(b.x + b.w - 1, b.y + b.h - 1)); }
        assert!(r.x + r.w < p.x);
    }
}

#[test]
fn seul_un_clic_reflechi_repond() {
    for (l, h) in ECRANS {
        let c = cadre(l, h);
        let ((px, py), (rx, ry)) = (milieu(bouton_permettre(c)), milieu(bouton_refuser(c)));
        assert_eq!(clic(l, h, px, py, GARDE_MS), Clic::Permettre);
        assert_eq!(clic(l, h, rx, ry, GARDE_MS), Clic::Refuser);
        // Un clic parti avant que la question n'apparaisse n'accorde rien.
        assert_eq!(clic(l, h, px, py, GARDE_MS - 1), Clic::Rien);
        assert_eq!(clic(l, h, c.x + 5, c.y + 5, 9000), Clic::Rien);
        assert_eq!(clic(l, h, c.x - 1, c.y, 9000), Clic::Dehors);
    }
}

#[test]
fn le_code_se_recopie_et_ne_se_devine_pas() {
    let mut g = 0x2545_f491_4f6c_dd1du64;
    let mut hasard = || -> [u8; 32] { core::array::from_fn(|_| { g ^= g << 13; g ^= g >> 7; g ^= g << 17; (g >> 32) as u8 }) };
    let (mut devines, mut places) = (0, [0u32; 10]);
    for _ in 0..200_000 {
        let c = Code::tire(&hasard(), 0);
        let mut p = c.pave;
        p.sort_unstable();
        assert_eq!(p, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        places[c.pave.iter().position(|n| *n == 7).unwrap()] += 1;
        let mut juste = c.clone();
        let suites: Vec<_> = c.chiffres.iter().map(|n| juste.donne(*n)).collect();
        assert_eq!(suites, [Suite::Encore, Suite::Encore, Suite::Encore, Suite::Juste]);
        // Un service aveugle clique toujours aux memes endroits.
        let mut aveugle = c.clone();
        let s: Vec<_> = [0, 3, 5, 9].map(|i| aveugle.donne(c.pave[i])).to_vec();
        devines += (s[3] == Suite::Juste) as u32;
        assert!(s[..3].iter().all(|s| *s == Suite::Encore));
    }
    // Un sur dix mille, au hasard pres.
    assert!(devines < 60, "{devines}");
    assert!(places.iter().all(|n| (18_500..21_500).contains(n)), "{places:?}");
}

#[test]
fn trois_fautes_et_la_question_est_refusee() {
    for fautes in 0..FAUTES_MAX {
        let mut c = Code::tire(&[7; 32], fautes);
        let faux = (c.chiffres[0] + 1) % 10;
        let bons = c.chiffres;
        assert_eq!(c.donne(faux), Suite::Encore);
        for b in &bons[1..3] { assert_eq!(c.donne(*b), Suite::Encore); }
        assert_eq!(c.donne(bons[3]), if fautes + 1 == FAUTES_MAX { Suite::Refuse } else { Suite::Faux });
        assert_eq!(c.donne(bons[0]), Suite::Encore);
    }
}

#[test]
fn le_pave_tient_dans_le_cadre() {
    for (l, h) in ECRANS {
        let c = cadre(l, h);
        for i in 0..10 {
            let b = touche_du_pave(c, i);
            assert!(c.contient(b.x, b.y) && c.contient(b.x + b.w - 1, b.y + b.h - 1));
            if i > 0 { let a = touche_du_pave(c, i - 1); assert!(a.x + a.w < b.x); }
        }
        let a = annuler_code(c);
        assert!(c.contient(a.x, a.y) && a.y + a.h < touche_du_pave(c, 0).y && c.contient(a.x + a.w - 1, a.y));
    }
    assert_eq!([0x02, 0x0a, 0x0b, 0x47, 0x4c, 0x51, 0x52].map(|k| chiffre_du_clavier(k, false)), [1, 9, 0, 7, 5, 3, 0].map(Some));
    assert!(chiffre_du_clavier(0x47, true).is_none() && chiffre_du_clavier(0x1c, false).is_none());
}

#[test]
fn trois_refus_rapproches_font_taire_les_demandes() {
    let mut r = Repit::neuf();
    assert!(r.libre(0));
    assert!(!r.refuse(1_000) && !r.refuse(2_000) && r.libre(2_001));
    assert!(r.refuse(3_000) && !r.libre(3_001) && !r.libre(2_999 + REPIT_MS) && r.libre(3_000 + REPIT_MS));
    // Un quatrieme, juste apres : le repit repart.
    assert!(r.refuse(4_000 + REPIT_MS) == false, "les refus d'il y a plus d'une minute ne comptent plus");
    // Espaces, ils ne genent personne ; un accord remet a zero.
    let mut r = Repit::neuf();
    for i in 1..20 { assert!(!r.refuse(i * REPIT_MS) && r.libre(i * REPIT_MS)); }
    let mut r = Repit::neuf();
    r.refuse(10); r.refuse(20); r.accorde();
    assert!(!r.refuse(30) && r.libre(31));
}
