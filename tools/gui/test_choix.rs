//! `rustc --edition 2021 --test tools/gui/test_choix.rs`
#![allow(dead_code)]
#[path = "../../src/gui/atelier/choix.rs"]
mod choix;
#[path = "../../src/gui/atelier/question.rs"]
mod question;
#[path = "../../src/gui/atelier/saisie.rs"]
mod saisie;

use choix::*;
use question::{Cadre, GARDE_MS, OMBRE};
use saisie::Geste;

const ECRANS: [(i32, i32); 4] = [(1920, 1080), (3840, 2160), (1280, 800), (800, 600)];
const HAUT: i32 = 30;

fn e(nom: &str, dossier: bool) -> Element { Element { nom: nom.into(), dossier, taille: 1 } }
fn neuf(enregistre: bool, propose: &str) -> Choix {
    Choix::neuf(enregistre, propose, LIEUX.map(|l| if l == LIEUX[CLES] { "/media".into() } else { format!("/persist/home/moi/{l}") }))
}
fn milieu(c: Cadre) -> (i32, i32) { (c.x + c.w / 2, c.y + c.h / 2) }
fn garni(enregistre: bool, propose: &str) -> Choix {
    let mut c = neuf(enregistre, propose);
    c.montre(Some(vec![e("zebre.txt", false), e("Été", true), e("abc.txt", false), e("bac", true)]));
    vise(&mut c);
    c
}
/// Ce que `gui::choix` lit sur le disque apres chaque geste.
fn vise(c: &mut Choix) { c.pris = c.elements.iter().find(|e| e.nom == c.saisie.texte()).map(|e| e.dossier); }
fn noms(c: &Choix) -> Vec<&str> { c.elements.iter().map(|e| e.nom.as_str()).collect() }
fn dans(b: Cadre, c: Cadre) -> bool { c.contient(b.x, b.y) && c.contient(b.x + b.w - 1, b.y + b.h - 1) }

#[test]
fn tout_tient_dans_le_cadre_et_rien_ne_se_recouvre() {
    for ecran in ECRANS {
        for enregistre in [false, true] {
            let mut x = neuf(enregistre, "a");
            x.sous.push("sous".into());
            x.montre(Some((0..50).map(|i| e(&format!("{i:02}"), false)).collect()));
            let (c, z) = (cadre(ecran, HAUT), zone(ecran, HAUT));
            assert!(z.x >= 0 && z.y >= HAUT && z.x + z.w <= ecran.0 && z.y + z.h <= ecran.1, "{ecran:?} {z:?}");
            assert_eq!(z.w - c.w, 2 * OMBRE);
            let mut boites = vec![valider(c), annuler(c), x.tete(c)];
            boites.extend((0..LIEUX.len()).map(|i| x.boite_lieu(c, i)));
            boites.extend((0..x.visibles(c)).map(|i| x.rang(c, i)));
            if enregistre { boites.push(champ(c)); }
            for (i, a) in boites.iter().enumerate() {
                assert!(dans(*a, c), "{ecran:?} {a:?} hors de {c:?}");
                for b in &boites[i + 1..] {
                    assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, "{ecran:?} {a:?} {b:?}");
                }
            }
            assert!(x.visibles(c) >= 4);
        }
    }
}

#[test]
fn les_dossiers_d_abord_puis_l_alphabet() {
    assert_eq!(noms(&garni(false, "")), ["bac", "Été", "abc.txt", "zebre.txt"]);
}

#[test]
fn rien_n_est_rendu_sans_un_geste_reflechi() {
    let c = cadre(ECRANS[0], HAUT);
    let mut x = garni(false, "");
    let (vx, vy) = milieu(valider(c));
    // Rien de choisi : ni le bouton ni Entree ne rendent quoi que ce soit.
    assert_eq!(x.clic(c, vx, vy, 9000, 9000), Effet::Rien);
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Rien);
    let (lx, ly) = milieu(x.rang(c, 2));
    // Un geste parti avant l'apparition ne compte pas.
    assert_eq!(x.clic(c, lx, ly, GARDE_MS - 1, 100), Effet::Rien);
    assert_eq!((x.choisi, x.retenu()), (None, None));
    assert_eq!(x.touche(c, Touche::Echap, false, GARDE_MS - 1), Effet::Rien);
    assert_eq!(x.clic(c, lx, ly, 9000, 9000), Effet::Peindre);
    assert_eq!(x.retenu(), Some("abc.txt"));
    assert_eq!(x.clic(c, vx, vy, 9000, 9100), Effet::Valider);
    assert_eq!(x.clic(c, c.x - 1, c.y, 9000, 9000), Effet::Rien);
    let (ax, ay) = milieu(annuler(c));
    assert_eq!(x.clic(c, ax, ay, 9000, 9000), Effet::Annuler);
}

#[test]
fn choisir_une_application_reste_un_geste() {
    let c = cadre(ECRANS[0], HAUT);
    let mut x = Choix::parmi(["Carnet", "Courrier"].map(String::from).into_iter());
    let (vx, vy) = milieu(valider(c));
    assert_eq!(x.retenu(), None);
    assert_eq!(x.clic(c, vx, vy, 9000, 0), Effet::Rien);
    // La colonne des lieux n'existe pas.
    let (lx, ly) = milieu(x.boite_lieu(c, 3));
    x.clic(c, lx, ly, 9000, 0);
    assert_eq!((x.lieu, x.enregistre), (0, false));
    let (ax, ay) = milieu(x.rang(c, 1));
    x.clic(c, ax, ay, 9000, 5000);
    assert_eq!(x.retenu(), Some("Courrier"));
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Valider);
    // Seule, elle est deja designee ; mais la premiere Entree a pu etre tapee
    // pour la fenetre d'avant.
    let mut x = Choix::parmi(["Carnet"].map(String::from).into_iter());
    assert_eq!(x.retenu(), Some("Carnet"));
    assert_eq!(x.touche(c, Touche::Entree, false, GARDE_MS - 1), Effet::Rien);
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Rien);
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Valider);
    assert_eq!(Choix::parmi(std::iter::empty()).retenu(), None);
}

#[test]
fn deux_clics_rapides_sur_le_meme_fichier_l_ouvrent() {
    let c = cadre(ECRANS[0], HAUT);
    let mut x = garni(false, "");
    let ((ax, ay), (bx, by)) = (milieu(x.rang(c, 2)), milieu(x.rang(c, 3)));
    assert_eq!(x.clic(c, ax, ay, 9000, 1000), Effet::Peindre);
    assert_eq!(x.clic(c, bx, by, 9000, 1100), Effet::Peindre);
    assert_eq!(x.clic(c, bx, by, 9000, 1700), Effet::Peindre);
    assert_eq!(x.clic(c, bx, by, 9000, 2100), Effet::Valider);
    assert_eq!(x.retenu(), Some("zebre.txt"));
}

#[test]
fn on_descend_et_on_remonte_sans_quitter_ses_dossiers() {
    let c = cadre(ECRANS[0], HAUT);
    let mut x = garni(false, "");
    let (tx, ty) = milieu(x.tete(c));
    // En haut d'un lieu, il n'y a pas de dessus.
    assert_eq!(x.clic(c, tx, ty, 9000, 0), Effet::Rien);
    let (dx, dy) = milieu(x.rang(c, 0));
    assert_eq!(x.clic(c, dx, dy, 9000, 0), Effet::Lire);
    assert_eq!((x.dossier().as_str(), x.titre_dossier()), ("/persist/home/moi/Documents/bac", "bac"));
    x.montre(Some(vec![]));
    assert_eq!(x.clic(c, tx, ty, 9000, 0), Effet::Lire);
    assert_eq!(x.dossier(), "/persist/home/moi/Documents");
    assert_eq!(x.touche(c, Touche::Texte(Geste::Retour), false, 9000), Effet::Rien);
    let (lx, ly) = milieu(x.boite_lieu(c, 3));
    x.sous.push("bac".into());
    assert_eq!(x.clic(c, lx, ly, 9000, 0), Effet::Lire);
    assert_eq!(x.dossier(), "/media");
}

#[test]
fn enregistrer_demande_un_nom_correct_dans_un_dossier_qui_existe() {
    let c = cadre(ECRANS[0], HAUT);
    let mut x = garni(true, "Carnet.txt");
    assert_eq!((x.retenu(), x.remplacera()), (Some("Carnet.txt"), false));
    for faux in ["", "  ", ".cache", "a/b", "bac", "a\u{7}b", &"x".repeat(201)] {
        x.saisie = saisie::Saisie::neuve(faux);
        vise(&mut x);
        assert_eq!(x.retenu(), None, "{faux:?}");
    }
    // Choisir un fichier existant reprend son nom, et le dit.
    let (lx, ly) = milieu(x.rang(c, 3));
    assert_eq!(x.clic(c, lx, ly, 9000, 0), Effet::Peindre);
    vise(&mut x);
    assert_eq!((x.retenu(), x.remplacera()), (Some("zebre.txt"), true));
    for g in ['2'].map(Geste::Caractere) { x.touche(c, Touche::Texte(g), false, 9000); }
    vise(&mut x);
    assert_eq!((x.retenu(), x.remplacera(), x.choisi), (Some("zebre.txt2"), false, None));
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Valider);
    x.montre(None);
    assert_eq!(x.retenu(), None);
    // La liste des cles n'est pas une cle.
    (x.lieu, x.present) = (3, true);
    assert_eq!(x.retenu(), None);
    x.sous.push("MA CLE".into());
    assert!(x.retenu().is_some());
}

#[test]
fn une_frappe_destinee_a_la_fenetre_d_avant_ne_remplace_rien() {
    let c = cadre(ECRANS[0], HAUT);
    let mut x = garni(true, "abc.txt");
    assert!(x.remplacera());
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Rien);
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Valider);
    // Un fichier que la liste, bornee, ne montre pas se remplace aussi.
    x = garni(true, "au-dela.txt");
    x.pris = Some(false);
    assert!(x.remplacera() && x.touche(c, Touche::Entree, false, 9000) == Effet::Rien);
    // Un nom libre ne met rien en danger.
    assert_eq!(garni(true, "neuf.txt").touche(c, Touche::Entree, false, 9000), Effet::Valider);
}

#[test]
fn le_clavier_parcourt_la_liste_et_la_fait_suivre() {
    let c = cadre(ECRANS[0], HAUT);
    let mut x = neuf(false, "");
    x.montre(Some((0..60).map(|i| e(&format!("n{i:02}"), false)).collect()));
    for _ in 0..80 { x.touche(c, Touche::Bas, false, 9000); }
    assert_eq!(x.choisi, Some(59));
    assert!(x.defil + x.visibles(c) == 60);
    for _ in 0..80 { x.touche(c, Touche::Haut, false, 9000); }
    assert_eq!((x.choisi, x.defil), (Some(0), 0));
    assert_eq!(x.molette(c, 1), Effet::Rien);
    assert_eq!(x.molette(c, -100), Effet::Peindre);
    assert_eq!(x.defil + x.visibles(c), 60);
    x = garni(false, "");
    x.touche(c, Touche::Texte(Geste::Caractere('é')), false, 9000);
    assert_eq!(x.choisi, Some(1));
    // Entree ouvre le dossier choisi.
    assert_eq!(x.touche(c, Touche::Entree, false, 9000), Effet::Lire);
}

#[test]
fn les_tailles_se_lisent() {
    for (o, t) in [(0, "0 o"), (999, "999 o"), (1_500, "1 Ko"), (2_340_000, "2,3 Mo"), (7_890_000_000, "7,8 Go")] {
        assert_eq!(taille_lisible(o), t);
    }
}
