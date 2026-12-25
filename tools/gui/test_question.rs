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
