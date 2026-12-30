//! Geometrie du bureau : deux barres, un menu, des lignes.
//!
//! # Le defaut que ces tests attrapent
//!
//! Le bureau a deux barres de 11 pixels, une en haut, une en bas. Elles se
//! ressemblent dans le code -- meme hauteur, meme largeur, meme forme
//! d'appel -- et ne se ressemblent pas du tout a l'ecran.
//!
//! L'horloge, la charge CPU, la memoire et le disque sont peints par
//! `Element::BarreHaute`, donc EN HAUT. Le tic d'horloge invalidait
//! `barre_taches_rect()`, donc EN BAS. Le compositeur presentait
//! consciencieusement, chaque seconde, une bande ou rien n'avait change.
//!
//! Aucun compteur ne pouvait le dire : `frames_clock_only`, `presents` et
//! `presented_pixels` montaient tous. Seule la geometrie le dit.
//!
//! Lance par `tools/gui/test-disposition.sh`.

extern crate alloc;

#[path = "../../src/gui/protocole.rs"]
mod protocole;

#[path = "../../src/gui/disposition.rs"]
mod disposition;

#[path = "../../src/gui/atelier/dock.rs"]
mod dock;
#[path = "../../src/gui/atelier/ilots.rs"]
mod ilots;

use disposition::*;
use protocole::Rect;

// Les dimensions reelles du framebuffer (`drivers::display::bochs`).
const L: u32 = 1280;
const H: u32 = 720;

/// Le menu tel que `window::menu_rect` le calcule, pour 7 entrees.
fn menu() -> Rect {
    let lignes = 7i32;
    let h = lignes * HAUTEUR_LIGNE_MENU + ENTETE_MENU + 8;
    Rect::neuf(2, H as i32 - HAUTEUR_ZONE_DOCK as i32 - h, 178, h as u32)
}

fn se_touchent(a: Rect, b: Rect) -> bool {
    !a.intersecte(&b).vide()
}

// ─── Les deux barres ───────────────────────────────────────────────────────

#[test]
fn rien_n_est_reserve_en_haut() {
    assert_eq!(HAUTEUR_BARRE, 0, "BOUCHAUD_ILOTS_V1 : tout vit dans la rangee du bas");
    assert_eq!(disposition::ilots(L, H), barre_taches(L, H), "les ilots partagent la bande du dock");
}

#[test]
fn la_barre_des_taches_est_en_bas() {
    let basse = barre_taches(L, H);
    assert_eq!(basse.bas(), H as i64, "la barre du bas finit au dernier pixel");
    // BOUCHAUD_ATELIER_DOCK_V1 : la bande du bas est celle du dock flottant
    // (dock, marge, ombre), plus haute que la barre du haut.
    assert_eq!(basse.hauteur, HAUTEUR_ZONE_DOCK);
}

/// Les ilots tels que `window::rangee` les pose.
fn rangees() -> impl Iterator<Item = (u32, u32, ilots::Rangee, dock::Contenu)> {
    [(640u32, 480u32), (1280, 720), (1920, 1080), (3840, 2160)].into_iter().flat_map(|(l, h)| {
        (0..6).map(move |autres| {
            let c = dock::Contenu { epingles: 8, autres };
            (l, h, ilots::agence(l, h, [144, 144, 196, 216], c), c)
        })
    })
}

/// LE test qui aurait echoue.
///
/// Le tic d'horloge invalidait une bande ou rien n'avait change. L'heure, la
/// charge et la memoire doivent etre, ombre comprise, dans ce qu'il invalide.
#[test]
fn le_tic_d_horloge_couvre_chaque_ilot_et_son_ombre() {
    for (l, h, rangee, _) in rangees() {
        let bande = disposition::ilots(l, h);
        for i in ilots::ILOTS {
            let b = rangee.boite(i);
            if b.w == 0 { continue; }
            let peint = empreinte_verre(Rect::neuf(b.x, b.y, b.w as u32, b.h as u32))
                .intersecte(&Rect::neuf(0, 0, l, h));
            // L'ombre du verre ne monte que de `DEBORD_VERRE` moins sa chute.
            let peint = Rect::neuf(peint.x, b.y - 14, peint.largeur, (h as i32 - b.y + 14) as u32);
            assert_eq!(peint.intersecte(&bande), peint, "{l}x{h} {i:?}");
        }
    }
}

#[test]
fn les_ilots_se_suivent_sans_se_toucher_ni_toucher_le_dock() {
    for (l, h, rangee, c) in rangees() {
        let d = dock::agence(l, h, rangee.gauche, c, None, 256).cadre;
        let vus: Vec<_> = ilots::ILOTS.iter().map(|i| rangee.boite(*i)).filter(|b| b.w > 0).collect();
        for paire in vus.windows(2) {
            assert_eq!(paire[0].x + paire[0].w + ilots::ECART, paire[1].x, "{l}x{h}");
        }
        let dernier = vus.last().unwrap();
        assert_eq!(dernier.x + dernier.w + ilots::ECART, d.x, "{l}x{h} {c:?}");
        assert!(vus[0].x >= 0 && d.x + d.w <= l as i32, "{l}x{h} {c:?} : hors de l'ecran");
        // L'ensemble est centre.
        assert!((vus[0].x - (l as i32 - d.x - d.w)).abs() <= 1, "{l}x{h} {c:?}");
    }
}

#[test]
fn faute_de_place_la_memoire_puis_le_processeur_s_effacent() {
    let c = dock::Contenu { epingles: 8, autres: 0 };
    let voulus = [144, 144, 196, 216];
    let mut avant = 4;
    for l in (640..1600).rev() {
        let r = ilots::agence(l, H, voulus, c);
        let vu = |i| r.boite(i).w > 0;
        assert!(vu(ilots::Ilot::Etat) && vu(ilots::Ilot::Pastille), "l={l}");
        assert!(vu(ilots::Ilot::Processeur) || !vu(ilots::Ilot::Memoire), "l={l} : la memoire s'efface d'abord");
        let n = ilots::ILOTS.iter().filter(|i| vu(**i)).count();
        assert!(n <= avant, "l={l}");
        avant = n;
    }
    assert_eq!(avant, 2);
    // Un ilot non voulu ne laisse pas de trou.
    let r = ilots::agence(1920, H, [0, 144, 196, 216], c);
    assert_eq!(r.boite(ilots::Ilot::Processeur).w, 0);
    assert_eq!(r.gauche, 144 + 196 + 216 + 3 * ilots::ECART);
}

#[test]
fn une_barre_reste_dans_l_ecran() {
    for largeur in [1u32, 320, 1280] {
        // La plus petite hauteur d'ecran qui a un sens est celle d'une barre :
        // ecrire `11` en dur figeait une valeur qui a change avec le style de
        // la coquille, alors que la propriete testee -- une barre reste dans
        // l'ecran -- n'en depend pas.
        // La bande du dock est la plus haute des deux : c'est elle qui fixe
        // le plus petit ecran ou les deux barres tiennent.
        for hauteur in [HAUTEUR_ZONE_DOCK, 200, 720] {
            let ecran = Rect::neuf(0, 0, largeur, hauteur);
            let haute = disposition::ilots(largeur, hauteur);
            let basse = barre_taches(largeur, hauteur);
            assert_eq!(haute.intersecte(&ecran), haute, "{largeur}x{hauteur}");
            assert_eq!(basse.intersecte(&ecran), basse, "{largeur}x{hauteur}");
        }
    }
}

// ─── Ombre portee ──────────────────────────────────────────────────────────

/// L'ombre d'une FENETRE est un anneau : `paint_window_shape` peint
/// `SHADOW_EXTENT` contours AUTOUR du cadre. Elle deborde donc des QUATRE
/// cotes, et un degat qui ne l'ajouterait qu'en bas et a droite laisserait
/// deux bandes sombres derriere chaque fenetre deplacee.
#[test]
fn l_empreinte_d_une_fenetre_deborde_des_quatre_cotes() {
    let cadre = Rect::neuf(100, 100, 200, 150);
    let empreinte = empreinte_fenetre_peinte(cadre);
    assert_eq!(empreinte.x, cadre.x - DEBORD_OMBRE as i32, "a gauche");
    assert_eq!(empreinte.y, cadre.y - DEBORD_OMBRE as i32, "en haut");
    assert_eq!(empreinte.droite(), cadre.droite() + DEBORD_OMBRE as i64, "a droite");
    assert_eq!(empreinte.bas(), cadre.bas() + DEBORD_OMBRE as i64, "en bas");
}

/// L'empreinte d'une fenetre CONTIENT toujours son cadre, meme colle a un bord
/// de l'ecran ou l'ombre sort du framebuffer : c'est au compositeur d'ecreter,
/// pas a la geometrie de mentir.
#[test]
fn l_empreinte_d_une_fenetre_contient_toujours_son_cadre() {
    for cadre in [
        Rect::neuf(0, 0, 40, 30),
        Rect::neuf(2, 2, 1, 1),
        Rect::neuf(L as i32 - 10, H as i32 - 10, 40, 30),
        Rect::neuf(-5, -5, 60, 60),
    ] {
        let empreinte = empreinte_fenetre_peinte(cadre);
        assert_eq!(
            empreinte.intersecte(&cadre),
            cadre,
            "l'empreinte doit contenir le cadre pour {cadre:?}"
        );
    }
}

/// Un cadre vide n'a pas d'ombre non plus dans la version fenetre : sinon une
/// fenetre de taille nulle produirait un degat de 16 pixels de cote.
#[test]
fn un_cadre_vide_n_a_pas_d_ombre_de_fenetre() {
    assert!(empreinte_fenetre_peinte(Rect::default()).vide());
    assert!(empreinte_fenetre_peinte(Rect::neuf(10, 10, 0, 50)).vide());
}

/// Un menu ferme laissait son ombre a gauche et en haut : son degat ne la
/// comptait qu'en bas et a droite. Son empreinte est celle d'une fenetre.
#[test]
fn le_degat_du_menu_couvre_son_ombre_en_haut_et_a_gauche() {
    let empreinte = empreinte_fenetre_peinte(menu());
    assert_eq!(empreinte.x, menu().x - DEBORD_OMBRE as i32);
    assert_eq!(empreinte.y, menu().y - DEBORD_OMBRE as i32);
}

#[test]
fn le_degat_du_menu_couvre_son_ombre_en_bas_et_a_droite() {
    let empreinte = empreinte_fenetre_peinte(menu());
    assert_eq!(empreinte.droite(), menu().droite() + DEBORD_OMBRE as i64);
    assert_eq!(empreinte.bas(), menu().bas() + DEBORD_OMBRE as i64);
}

// ─── Survol du menu ────────────────────────────────────────────────────────

#[test]
fn le_menu_a_autant_de_lignes_qu_il_est_haut() {
    assert_eq!(lignes_menu(menu()), 7);
}

#[test]
fn chaque_ligne_est_survolee_sur_toute_sa_hauteur() {
    let m = menu();
    for index in 0..lignes_menu(m) {
        let ligne = rect_ligne_menu(m, index);
        for dy in 0..ligne.hauteur as i32 {
            let y = ligne.y + dy;
            assert_eq!(
                ligne_menu_survolee(m, m.x + BANDE_ACCENT + 1, y),
                Some(index),
                "ligne {index}, y={y}"
            );
        }
    }
}

/// La reciproque, et c'est elle qui compte pour l'invalidation : si le survol
/// rendait une ligne dont le rectangle ne contient pas le pointeur, le degat
/// annonce ne couvrirait pas les pixels repeints.
#[test]
fn le_rectangle_d_une_ligne_contient_tout_ce_qui_la_survole() {
    let m = menu();
    for y in (m.y - 30)..(m.bas() as i32 + 30) {
        for x in (m.x - 10)..(m.droite() as i32 + 10) {
            if let Some(index) = ligne_menu_survolee(m, x, y) {
                let ligne = rect_ligne_menu(m, index);
                assert!(
                    x >= ligne.x
                        && (x as i64) < ligne.droite()
                        && y >= ligne.y
                        && (y as i64) < ligne.bas(),
                    "({x},{y}) survole la ligne {index} mais sort de son rectangle"
                );
            }
        }
    }
}

#[test]
fn les_lignes_ne_se_recouvrent_pas() {
    let m = menu();
    let n = lignes_menu(m);
    for a in 0..n {
        for b in (a + 1)..n {
            assert!(
                !se_touchent(rect_ligne_menu(m, a), rect_ligne_menu(m, b)),
                "lignes {a} et {b}"
            );
        }
    }
}

#[test]
fn une_ligne_reste_dans_le_menu() {
    let m = menu();
    for index in 0..lignes_menu(m) {
        let ligne = rect_ligne_menu(m, index);
        assert_eq!(ligne.intersecte(&m), ligne, "ligne {index} deborde du menu");
    }
}

#[test]
fn la_bande_d_accent_ne_survole_rien() {
    let m = menu();
    let y = m.y + ENTETE_MENU + 5;
    for x in m.x..(m.x + BANDE_ACCENT) {
        assert_eq!(
            ligne_menu_survolee(m, x, y),
            None,
            "x={x} est dans la bande d'accent, pas sur une ligne"
        );
    }
    assert_eq!(ligne_menu_survolee(m, m.x + BANDE_ACCENT, y), Some(0));
}

#[test]
fn hors_du_menu_rien_n_est_survole() {
    let m = menu();
    let dedans_y = m.y + ENTETE_MENU + 5;
    assert_eq!(ligne_menu_survolee(m, m.x - 1, dedans_y), None);
    assert_eq!(ligne_menu_survolee(m, m.droite() as i32, dedans_y), None);
    assert_eq!(ligne_menu_survolee(m, m.x + 50, m.y - 1), None);
    assert_eq!(ligne_menu_survolee(m, m.x + 50, m.bas() as i32), None);
    // L'entete du menu ne porte aucune ligne.
    assert_eq!(ligne_menu_survolee(m, m.x + 50, m.y + ENTETE_MENU - 1), None);
}

/// Les 8 pixels du bas du menu sont une marge, pas une huitieme ligne.
#[test]
fn la_marge_basse_ne_survole_rien() {
    let m = menu();
    let derniere = rect_ligne_menu(m, lignes_menu(m) - 1);
    for y in (derniere.bas() as i32)..(m.bas() as i32) {
        assert_eq!(ligne_menu_survolee(m, m.x + 50, y), None, "y={y}");
    }
}

#[test]
fn un_index_hors_menu_rend_un_rectangle_vide() {
    let m = menu();
    assert!(rect_ligne_menu(m, lignes_menu(m)).vide());
    assert!(rect_ligne_menu(m, 999).vide());
}

// ─── Curseur ───────────────────────────────────────────────────────────────

#[test]
fn l_empreinte_du_curseur_couvre_la_fleche() {
    // `widgets::draw_cursor` peint une fleche de 12 colonnes sur 19 lignes,
    // plus son contour d'un pixel : 14x22 la majore.
    let c = curseur(400, 300);
    assert!(c.largeur >= 12 + 2 && c.hauteur >= 19 + 2);
    assert_eq!((c.x, c.y), (400, 300), "le point chaud est en haut a gauche");
}
