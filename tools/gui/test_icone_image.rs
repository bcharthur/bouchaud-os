//! Mise a l'echelle, cadrage, formes, HiDPI et cache des icones
//! (`src/gui/icone_image.rs`). Lance par `tools/gui/test-icone-image.sh`.

extern crate alloc;

#[path = "../../src/gui/icone_image.rs"]
mod icone_image;
use icone_image::*;

fn uni(l: usize, h: usize, p: u32) -> Vec<u32> {
    vec![p; l * h]
}

#[test]
fn echelle_neutre_et_couleur_unie_conservee() {
    let s = uni(8, 8, 0xff30_60c0);
    assert_eq!(redimensionne(&s, 8, 8, 8, 8), s);
    for (dl, dh) in [(4, 4), (3, 5), (16, 16), (13, 7)] {
        let r = redimensionne(&s, 8, 8, dl, dh);
        assert!(r.iter().all(|&p| p == 0xff30_60c0), "{dl}x{dh}");
    }
}

#[test]
fn le_bord_transparent_ne_salit_pas_la_couleur() {
    // Moitie gauche rouge opaque, moitie droite TRANSPARENTE (mais noire).
    let mut s = uni(4, 4, 0x0000_0000);
    for y in 0..4 {
        for x in 0..2 {
            s[y * 4 + x] = 0xffff_0000;
        }
    }
    let r = redimensionne(&s, 4, 4, 2, 2);
    // Le pixel gauche reste rouge pur, le droit reste transparent.
    assert_eq!(r[0], 0xffff_0000);
    assert_eq!(r[1] >> 24, 0);
    // Reduit a 1 pixel : alpha moyen, couleur toujours rouge pur (non grisee).
    let u = redimensionne(&s, 4, 4, 1, 1);
    assert_eq!(u[0] & 0x00ff_ffff, 0x00ff_0000);
    assert!((u[0] >> 24).abs_diff(128) <= 1);
}

#[test]
fn agrandir_lisse_sans_sortir_des_valeurs_source() {
    let s = vec![0xff00_0000, 0xffff_ffff, 0xffff_ffff, 0xff00_0000];
    let r = redimensionne(&s, 2, 2, 8, 8);
    assert_eq!(r.len(), 64);
    // Coins : valeur d'origine ; milieu : strictement intermediaire.
    assert_eq!(r[0], 0xff00_0000);
    let milieu = r[3 * 8 + 3] & 0xff;
    assert!(milieu > 0x20 && milieu < 0xe0, "{milieu:#x}");
}

#[test]
fn le_cadre_ne_deforme_jamais() {
    // Large 200x100 dans 64x64 : 64x32, centre verticalement.
    assert_eq!(cadre(200, 100, 64, 64), (0, 16, 64, 32));
    assert_eq!(cadre(100, 200, 64, 64), (16, 0, 32, 64));
    assert_eq!(cadre(10, 10, 64, 64), (0, 0, 64, 64));
    assert_eq!(cadre(0, 5, 64, 64), (0, 0, 0, 0));
    // Image tres allongee : au moins 1 pixel.
    let (_, _, l, h) = cadre(1000, 1, 64, 64);
    assert_eq!((l, h), (64, 1));
}

#[test]
fn rendu_rectangulaire_laisse_des_marges_transparentes() {
    let s = uni(20, 10, 0xff10_2030);
    let r = rend(&s, 20, 10, 20, None);
    assert_eq!(r[0] >> 24, 0); // marge haute
    assert_eq!(r[10 * 20 + 10], 0xff10_2030);
    assert_eq!(r[19 * 20 + 10] >> 24, 0); // marge basse
}

fn disque(cote: usize) -> Vec<u32> {
    let mut p = uni(cote, cote, 0);
    let c = cote as i64;
    for y in 0..cote {
        for x in 0..cote {
            let (dx, dy) = ((2 * x + 1) as i64 - c, (2 * y + 1) as i64 - c);
            if dx * dx + dy * dy <= c * c {
                p[y * cote + x] = 0xffcc_3300;
            }
        }
    }
    p
}

#[test]
fn detection_des_formes() {
    assert_eq!(detecte(&uni(64, 64, 0xff00_ff00), 64, 64), Forme::Carree);
    assert_eq!(detecte(&uni(96, 64, 0xff00_ff00), 96, 64), Forme::Rectangulaire);
    assert_eq!(detecte(&disque(64), 64, 64), Forme::Circulaire);
    // Carre aux coins arrondis (rayon 22 %) : reste un carre.
    let mut c = uni(64, 64, 0xff00_ff00);
    for (x, y) in [(0, 0), (63, 0), (0, 63), (63, 63), (1, 0), (0, 1)] {
        c[y * 64 + x] = 0;
    }
    assert_eq!(detecte(&c, 64, 64), Forme::Carree);
    assert_eq!(detecte(&uni(8, 8, 0), 8, 8), Forme::Carree);
}

#[test]
fn masque_circulaire_arrondit_une_image_opaque() {
    let s = uni(32, 32, 0xffff_ffff);
    let r = rend(&s, 32, 32, 32, Some(Forme::Circulaire));
    assert_eq!(r[0] >> 24, 0); // coin vide
    assert_eq!(r[16 * 32 + 16] >> 24, 255); // centre plein
    assert_eq!(r[16 * 32] >> 24 < 255, true); // milieu du bord : adouci ou coupe
    // Un carre impose Carree n'est pas masque.
    let c = rend(&s, 32, 32, 32, Some(Forme::Carree));
    assert_eq!(c[0], 0xffff_ffff);
}

#[test]
fn hidpi_et_taille_source() {
    assert_eq!(physique(64, 100), 64);
    assert_eq!(physique(64, 150), 96);
    assert_eq!(physique(18, 125), 23);
    assert_eq!(physique(0, 200), 1);
    let t = [18, 48, 56, 64, 72, 104];
    assert_eq!(source_proche(&t, 64), Some(64));
    assert_eq!(source_proche(&t, 96), Some(104));
    assert_eq!(source_proche(&t, 5), Some(18));
    assert_eq!(source_proche(&t, 400), Some(104)); // plus grande
    assert_eq!(source_proche(&[], 64), None);
}

#[test]
fn cache_borne_par_anciennete() {
    let mut c = Cache::neuf(300);
    let cle = |n: u64| Cle::neuve(n, 10, None);
    let mut fabrications = 0;
    for n in 0..3u64 {
        c.obtient(cle(n), || { fabrications += 1; Some(vec![n as u32; 100]) }).unwrap();
    }
    assert_eq!((c.len(), c.pixels_utilises()), (3, 300));
    // Hit : pas de fabrication, et rafraichit l'anciennete de 0.
    c.obtient(cle(0), || { fabrications += 1; None }).unwrap();
    assert_eq!(fabrications, 3);
    // Une 4e entree chasse la plus ancienne (1), pas 0.
    c.obtient(cle(3), || Some(vec![3; 100])).unwrap();
    assert_eq!(c.len(), 3);
    assert!(c.obtient(cle(0), || None).is_some());
    assert!(c.obtient(cle(1), || None).is_none());
    // Trop grosse pour le budget : refusee, cache intact.
    assert!(c.obtient(cle(9), || Some(vec![0; 301])).is_none());
    assert_eq!(c.pixels_utilises(), 300);
    // Echec de fabrique : rien d'insere.
    assert!(c.obtient(cle(8), || None).is_none());
}

#[test]
fn la_cle_distingue_taille_et_forme() {
    let a = Cle::neuve(1, 64, None);
    assert_ne!(a, Cle::neuve(1, 128, None));
    assert_ne!(a, Cle::neuve(1, 64, Some(Forme::Circulaire)));
    assert_ne!(empreinte(b"a.png"), empreinte(b"b.png"));
}
