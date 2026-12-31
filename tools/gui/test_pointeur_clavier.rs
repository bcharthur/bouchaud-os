//! BOUCHAUD_POINTEUR_CLAVIER_V1, sur l'hote.
//!     rustc --edition 2021 --test tools/gui/test_pointeur_clavier.rs -o /tmp/tpc && /tmp/tpc
#[path = "../../src/gui/pointeur_clavier.rs"]
mod pointeur_clavier;
use pointeur_clavier::{PointeurClavier, Rapport, Touche::*};

#[test]
fn un_appui_bref_deplace_de_peu_et_une_touche_tenue_accelere() {
    let mut p = PointeurClavier::neuf();
    assert_eq!(p.touche(Droite, true, true, false, 1_000), Some(Rapport { dx: 4, ..Default::default() }));
    assert_eq!(p.touche(Droite, true, true, false, 1_400).unwrap().dx, 4, "un second appui reste precis");
    let (mut total, mut t) = (0i32, 1_400);
    while total < 1920 { t += 33; total += p.touche(Droite, true, true, false, t).unwrap().dx as i32; }
    assert!(t - 1_400 < 2_000, "l'ecran se traverse en {} ms", t - 1_400);
    assert_eq!(p.touche(Haut, true, true, false, t + 500), Some(Rapport { dy: -4, ..Default::default() }));
}

#[test]
fn entree_clique_et_tient_le_bouton_pendant_un_glisser() {
    let mut p = PointeurClavier::neuf();
    assert_eq!(p.touche(Clic, true, true, false, 0).unwrap().boutons, 1);
    assert_eq!(p.touche(Clic, true, true, true, 40).unwrap().boutons, 1, "la repetition garde le meme bouton");
    assert_eq!(p.touche(Bas, true, true, false, 80), Some(Rapport { boutons: 1, dy: 4, ..Default::default() }));
    // Ctrl et Alt sont partis d'abord : le bouton se rend quand meme.
    assert_eq!(p.touche(Clic, false, false, false, 120), Some(Rapport::default()));
    assert_eq!(p.touche(Clic, false, false, false, 130), None, "une fois");
    assert_eq!(p.touche(Clic, true, true, true, 200).unwrap().boutons, 2, "Maj : le bouton droit");
}

#[test]
fn sans_ctrl_alt_le_clavier_reste_aux_applications() {
    let mut p = PointeurClavier::neuf();
    for t in [Haut, Bas, Gauche, Droite, Clic, DefileHaut, DefileBas, Autre] {
        assert_eq!(p.touche(t, true, false, false, 0), None);
        assert_eq!(p.touche(t, false, true, false, 0), None);
    }
    assert_eq!(p.touche(Autre, true, true, false, 0), None);
    assert_eq!(p.touche(DefileBas, true, true, false, 0).unwrap().molette, -1);
}
