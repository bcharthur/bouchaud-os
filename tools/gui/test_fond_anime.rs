// rustc --edition 2021 --test tools/gui/test_fond_anime.rs
extern crate alloc;
#[path = "../../src/gui/atelier/fond_anime.rs"]
mod fond_anime;
use fond_anime::*;
#[path = "../../src/gui/atelier/soie.rs"]
mod soie;
#[path = "../../src/gui/atelier/flou.rs"]
#[allow(dead_code)]
mod flou;

// Le decodeur PNG appelle `crate::net::encoding::inflate` : le harnais recree
// ce chemin plutot que de modifier la source. Le code teste est exactement
// celui qui tourne sur la machine.
#[path = "../../src/net/encoding/inflate.rs"]
pub mod inflate_reel;

/// `inflate.rs` cite `super::brotli` dans `decode_content`, une fonction dont
/// PNG n'a que faire. Un module reduit a cette signature suffit a le faire
/// compiler, et rend explicite ce que ce test n'exerce pas.
pub mod brotli {
    pub fn decode(_body: &[u8]) -> Option<alloc::vec::Vec<u8>> {
        None
    }
}

pub mod net {
    pub mod encoding {
        pub use crate::inflate_reel as inflate;
    }
}

#[path = "../../src/gui/png.rs"]
#[allow(dead_code)]
mod png;

const L: usize = 640;
const H: usize = 720;

fn image() -> Vec<u32> {
    let mut v: Vec<u32> = (0..L * H).map(|i| ((i / L) as u32 % 256) * 0x010101).collect();
    prepare(&mut v);
    v
}

fn trame(c: &Champ, img: &[u32]) -> Vec<u32> {
    let mut s = vec![0; L * H];
    for y in 0..H { c.ligne(img, 0, y, &mut s[y * L..(y + 1) * L]); }
    s
}

#[test]
fn le_sinus_est_un_sinus() {
    for i in 0..256 {
        let vrai = (i as f64 / 256.0 * std::f64::consts::TAU).sin() * 256.0;
        assert!((sinus(i * 256) as f64 - vrai).abs() < 2.0, "{i}");
    }
    assert_eq!(sinus(-16384), -256);
}

#[test]
fn au_repos_l_image_est_intacte() {
    let img = image();
    assert_eq!(trame(&Champ::neuf(L, H), &img), img);
}

#[test]
fn la_soie_bouge_mais_pas_sous_les_barres() {
    let img = image();
    let mut c = Champ::neuf(L, H);
    assert!(c.avance(1_000_000_000, (320, 360), 0));
    let a = trame(&c, &img);
    assert_ne!(a, img);
    assert_eq!(a[..MARGE_HAUT * L], img[..MARGE_HAUT * L]);
    assert_eq!(a[(H - MARGE_BAS) * L..], img[(H - MARGE_BAS) * L..]);
}

#[test]
fn une_decoupe_rend_les_memes_pixels_que_la_trame_entiere() {
    let img = image();
    let mut c = Champ::neuf(L, H);
    c.avance(1_000_000_000, (200, 300), 0);
    let a = trame(&c, &img);
    for (x0, n) in [(0, 5), (33, 90), (63, 2), (500, 140)] {
        let mut s = vec![0; n];
        c.ligne(&img, x0, 300, &mut s);
        assert_eq!(s, a[300 * L + x0..300 * L + x0 + n]);
    }
}

#[test]
fn le_pointeur_souleve_et_eclaire() {
    let mut img = vec![0xf2f2f2; L * H];
    prepare(&mut img);
    let mut c = Champ::neuf(L, H);
    for i in 1..200 { c.avance(i * 40_000_000, (320, 360), 0); }
    let a = trame(&c, &img);
    // Aucun canal ne deborde sur son voisin.
    for p in &a {
        assert!(p & 255 >= CANAL_MAX - 2 && p >> 8 & 255 == p & 255 && p >> 16 == p & 255, "{p:#x}");
    }
    assert!(a[360 * L + 320] > a[360 * L + 2]);
}

#[test]
fn la_cadence_respecte_le_budget() {
    let mut c = Champ::neuf(L, H);
    c.avance(1_000_000_000, (320, 360), 20_000_000);
    assert_eq!(c.prochaine_ns(), 1_100_000_000);
    assert!(!c.avance(1_099_999_999, (320, 360), 0));
    assert!(c.avance(1_100_000_000, (10, 10), 1_000_000));
    assert_eq!(c.prochaine_ns(), 1_100_000_000 + PERIODE_VIVE_NS);
}

#[test]
fn seul_le_fond_visible_est_repeint() {
    let aire = |r: ([Zone; ZONES_MAX], usize)| r.0[..r.1].iter().map(|z| (z.2 - z.0) * (z.3 - z.1)).sum::<i32>();
    assert_eq!(aire(visibles((0, 0, 100, 100), [].into_iter()).unwrap()), 10_000);
    assert_eq!(aire(visibles((0, 0, 100, 100), [(20, 20, 60, 70)].into_iter()).unwrap()), 8_000);
    assert_eq!(visibles((0, 0, 100, 100), [(-5, -5, 200, 200)].into_iter()).unwrap().1, 0);
    let damier = (0..40).map(|i| (i % 8 * 12, i / 8 * 20, i % 8 * 12 + 5, i / 8 * 20 + 9));
    assert!(visibles((0, 0, 100, 100), damier).is_none());
}

#[test]
fn chemin_borne_et_chemin_controle_donnent_les_memes_pixels() {
    // Le pointeur pres du bord : des segments passent par le chemin controle.
    let img = image();
    let mut c = Champ::neuf(L, H);
    for i in 1..80 { c.avance(i * 40_000_000, (5, 690), 0); }
    let a = trame(&c, &img);
    for y in [0, 100, 600, 610, 615, H - 1] {
        let mut s = vec![0; L];
        for x0 in (0..L).step_by(7) {
            let n = 7.min(L - x0);
            c.ligne(&img, x0, y, &mut s[x0..x0 + n]);
        }
        assert_eq!(s, a[y * L..(y + 1) * L]);
    }
}

#[test]
#[ignore]
fn banc() {
    let img: Vec<u32> = (0..1920 * 1080).map(|i| (i as u32 * 2654435761) & 0xf0f0f0).collect();
    let mut c = Champ::neuf(1920, 1080);
    c.avance(1_000_000_000, (900, 500), 0);
    let mut s = vec![0; 1920];
    let t = std::time::Instant::now();
    for _ in 0..20 { for y in 48..1080 - 104 { c.ligne(&img, 0, y, &mut s); } }
    let ns = t.elapsed().as_nanos() as f64 / 20.0 / (1920.0 * 928.0);
    println!("BANC ns_par_point={ns:.2}");
}

#[test]
fn pas_de_couture_aux_rangees_de_la_grille() {
    // L'etirement vertical (pente du deplacement) ne doit pas sauter d'une
    // ligne a la suivante : un saut se voit comme une couture sur un degrade.
    let mut c = Champ::neuf(L, H);
    for i in 1..120 { c.avance(i * 40_000_000, (320, 300), 0); }
    let mut pire = (0, 0, 0);
    for x in (0..L).step_by(16) {
        for y in 1..H - 1 {
            let d2 = (c.deplacement(x, y + 1) - 2 * c.deplacement(x, y) + c.deplacement(x, y - 1)).abs();
            if d2 > pire.0 { pire = (d2, x, y); }
        }
    }
    // En 1/1024 de point. Mesure : 24 en Catmull-Rom, 85 en lineaire.
    assert!(pire.0 <= 40, "saut d'etirement {pire:?}");
}

#[test]
fn les_poids_catmull_rom_somment_a_un() {
    for f in 0..32 {
        let s: i32 = catmull_rom(f).iter().sum();
        assert_eq!(s, 1024);
    }
    assert_eq!(catmull_rom(0), [0, 1024, 0, 0]);
}

#[test]
fn canaux_separes_identiques_sur_toute_la_trame() {
    let mut img: Vec<_> = (0..L*H).map(|i| (i as u32).wrapping_mul(2654435761)).collect();
    prepare(&mut img);
    let couleurs: Vec<_> = img.iter().copied().map(Canaux::de).collect();
    let mut c = Champ::neuf(L,H);
    let mut ligne = vec![0; L];
    for i in 0..12 {
        c.avance(i*50_000_000, if i<6 {(0,0)} else {(320,660)}, 0);
        let attendu = trame(&c, &img);
        for y in 0..H {
            c.ligne(&couleurs, 0, y, &mut ligne);
            assert_eq!(ligne, attendu[y*L..(y+1)*L]);
        }
    }
}

#[test]
fn grille_de_lecran_et_repli_si_depassement() {
    let mut c = Champ::neuf(640, 480);
    let p = 10_000_000;
    assert!(c.avance_sur_grille(p, (320,240), 0, Some(p)));
    assert!(c.avance_sur_grille(2*p, (320,240), 9_000_000, Some(p)));
    assert!(c.avance_sur_grille(3*p, (320,240), p, Some(p)));
    assert!(!c.avance_sur_grille(4*p, (320,240), p, Some(p)));
    assert!(c.avance_sur_grille(8*p, (320,240), 5_000_000, Some(p)));
}

/// Image bruitee : une rangee ou une colonne lue de travers se voit.
fn bruit() -> Vec<u32> {
    let mut a = 0x1234_5678u32;
    let mut v: Vec<u32> = (0..L * H).map(|_| {
        a ^= a << 13; a ^= a >> 17; a ^= a << 5;
        a & 0xff_ffff
    }).collect();
    prepare(&mut v);
    v
}

#[test]
fn avx2_rend_les_memes_pixels_au_bit_pres() {
    if !std::is_x86_feature_detected!("avx2") {
        panic!("AVX2 absent : preuve impossible sur cette machine");
    }
    let img = bruit();
    let mut c = Champ::neuf(L, H);
    let mut differents = 0;
    for i in 1..60u64 {
        let souris = ((i * 97 % L as u64) as usize, (i * 61 % H as u64) as usize);
        c.avance(i * 60_000_000, souris, 0);
        c.avx2 = false;
        let a = trame(&c, &img);
        c.avx2 = true;
        assert!(trame(&c, &img) == a, "trame {i}");
        differents += (a != img) as u32;
        // Decoupes : debuts et longueurs quelconques.
        for (x0, n) in [(0, 5), (33, 90), (63, 2), (501, 139), (7, 8)] {
            let y = 48 + (i as usize * 11) % (H - 160);
            let mut s = vec![0; n];
            c.ligne(&img, x0, y, &mut s);
            assert!(s == a[y * L + x0..y * L + x0 + n], "decoupe {x0}+{n} ligne {y}");
        }
    }
    assert!(differents > 50);
}

/// `cargo` ne la joue pas : `--ignored --nocapture`, optimise.
#[test]
#[ignore]
fn cout_1080p() {
    let (l, h) = (1920, 1080);
    let mut img = vec![0x405060u32; l * h];
    prepare(&mut img);
    let canaux: Vec<Canaux> = img.iter().map(|p| Canaux::de(*p)).collect();
    let mut c = Champ::neuf(l, h);
    for i in 1..40 { c.avance(i * 40_000_000, (900, 500), 0); }
    let mut s = vec![0u32; l * h];
    for (nom, avx2) in [("scalaire", false), ("avx2", true)] {
        c.avx2 = avx2;
        let mut t: Vec<u128> = (0..60).map(|_| {
            let d = std::time::Instant::now();
            for y in 48..h - 104 {
                let r = &mut s[y * l..(y + 1) * l];
                if avx2 { c.ligne(&img, 0, y, r) } else { c.ligne(&canaux, 0, y, r) }
            }
            std::hint::black_box(&s);
            d.elapsed().as_micros()
        }).collect();
        t.sort();
        println!("{nom} p50_us={} p95_us={}", t[30], t[57]);
    }
}

/// BOUCHAUD_FOND_VERRE_V1 : sur la premiere Soie, l'image d'epreuve, le fond floute une
/// fois puis deforme rend ce que rendait le flou du fond deforme. L'ecart
/// admis reste sous le seuil ou l'oeil voit une marche (2 niveaux sur 255).
#[test]
fn le_verre_prepare_vaut_le_flou_de_chaque_trame() {
    let soie = png::decode(include_bytes!("../../assets/atelier/sources/fond/soie.png")).expect("image d'epreuve");
    let (l, h) = (soie.largeur, soie.hauteur);
    let mut net: Vec<u32> = soie.pixels.iter().map(|p| p & 0xff_ffff).collect();
    prepare(&mut net);
    let mut verre = net.clone();
    flou::floute_reduit(&mut verre, l, h, 4, 4);
    let mut c = Champ::neuf(l, h);
    // La zone des widgets, avec la marge que le flou d'une trame va lire.
    let (x0, y0, w, hh, marge) = (1540usize, 54usize, 356usize, 356usize, 24usize);
    let (mut pire, mut somme, mut n) = (0u32, 0u64, 0u64);
    for i in 1..=40u64 {
        // Le pointeur traverse les widgets : le halo, qui eclaircit, y passe.
        c.avance(i * 60_000_000, (1300 + 14 * i as usize, 200), 0);
        let (gl, gh) = (w + 2 * marge, hh + marge);
        let mut avant = vec![0u32; gl * gh];
        for y in 0..gh { c.ligne(&net, x0 - marge, y0 + y, &mut avant[y * gl..(y + 1) * gl]); }
        flou::floute_reduit(&mut avant, gl, gh, 4, 4);
        let mut apres = vec![0u32; w];
        for y in marge..hh {
            c.ligne(&verre, x0, y0 + y, &mut apres);
            for (a, b) in avant[y * gl + marge..].iter().zip(&apres) {
                for d in [0, 8, 16] {
                    let e = (a >> d & 255).abs_diff(b >> d & 255);
                    pire = pire.max(e);
                    somme += e as u64;
                    n += 1;
                }
            }
        }
    }
    println!("ecart moyen={:.3} pire={pire}", somme as f64 / n as f64);
    assert!(pire <= 2 && somme * 2 < n, "ecart moyen={:.3} pire={pire}", somme as f64 / n as f64);
}

// ─── « Soie » : la pile de plis ───────────────────────────────────────────

/// Deux secondes de vie : la souris traverse l'ecran et clique.
fn anime(pile: &mut soie::Pile, c: &mut Champ, l: usize, h: usize, de: u64, n: u64) {
    for i in de..de + n {
        let souris = ((i as usize * 47) % l, (i as usize * 31) % h);
        if i % 40 == 7 { c.clique(); }
        c.avance_sur_grille(i * 10_000_000, souris, 0, Some(10_000_000));
        pile.avance(c);
    }
}

fn neuve(l: usize, h: usize, graine: u64) -> (soie::Pile, Champ) {
    let mut c = Champ::neuf(l, h);
    c.seule = false;
    (soie::Pile::neuve(l, h, graine, true).expect("pile"), c)
}

fn image_de(p: &mut soie::Pile, l: usize, h: usize, verre: bool, avx2: bool) -> Vec<u32> {
    let mut s = vec![0; l * h];
    for (y, r) in s.chunks_exact_mut(l).enumerate() { p.ligne(0, y, r, verre, avx2); }
    s
}

#[test]
fn chaque_graine_donne_une_autre_soie_et_la_meme_graine_la_meme() {
    let mut vues = std::collections::HashSet::new();
    for g in 0..40 {
        let a = soie::Pile::neuve(L, H, g, false).unwrap().a_plat().unwrap();
        if g < 3 { assert!(a == soie::Pile::neuve(L, H, g, false).unwrap().a_plat().unwrap()); }
        // De la matiere : ni aplat, ni ecran noir, ni canal hors du plafond.
        let teintes: std::collections::HashSet<_> = a.iter().step_by(97).map(|p| p & 0xf8f8f8).collect();
        let clair = a.iter().step_by(97).filter(|p| (*p >> 16 & 255) + (*p >> 8 & 255) + (*p & 255) > 150).count();
        assert!(teintes.len() > 60, "graine {g} : {} teintes", teintes.len());
        assert!(clair * 97 * 3 > a.len(), "graine {g} trop sombre");
        assert!(vues.insert(a));
    }
}

#[test]
fn la_soie_rend_les_memes_pixels_avec_et_sans_avx2() {
    assert!(std::is_x86_feature_detected!("avx2"), "AVX2 absent : preuve impossible sur cette machine");
    let (l, h) = (1366, 768);
    for g in 0..8 {
        let (mut p, mut c) = neuve(l, h, g);
        for tour in 0..6 {
            anime(&mut p, &mut c, l, h, 1 + tour * 37, 37);
            for verre in [false, true] {
                assert!(image_de(&mut p, l, h, verre, false) == image_de(&mut p, l, h, verre, true), "graine {g} tour {tour}");
            }
        }
    }
}

#[test]
fn une_decoupe_de_la_soie_rend_les_pixels_de_la_trame() {
    let (l, h) = (1280, 720);
    let (mut p, mut c) = neuve(l, h, 11);
    anime(&mut p, &mut c, l, h, 1, 90);
    let a = image_de(&mut p, l, h, false, true);
    for i in 0..400usize {
        let (x0, y) = (i * 37 % 1200, i * 131 % h);
        let n = 1 + i * 7 % (l - x0);
        let mut s = vec![0; n];
        p.ligne(x0, y, &mut s, false, true);
        assert!(s == a[y * l + x0..y * l + x0 + n], "x0={x0} n={n} y={y}");
    }
}

#[test]
fn la_soie_vit_mais_pas_sous_les_barres() {
    for g in 0..12 {
        let (mut p, mut c) = neuve(L, H, g);
        let repos = p.a_plat().unwrap();
        anime(&mut p, &mut c, L, H, 1, 150);
        let a = image_de(&mut p, L, H, false, true);
        assert!(a[..MARGE_HAUT * L] == repos[..MARGE_HAUT * L]);
        assert!(a[(H - MARGE_BAS) * L..] == repos[(H - MARGE_BAS) * L..]);
        let change = a.iter().zip(&repos).filter(|(a, b)| a != b).count();
        assert!(change * 2 > L * H, "graine {g} : {change} points");
    }
}

/// Sans la souris le fond bouge ; avec elle, il fait nettement autre chose, et
/// tout de suite.
#[test]
fn la_souris_change_vraiment_l_image() {
    let ecart = |a: &[u32], b: &[u32]| a.iter().zip(b).map(|(a, b)|
        [0, 8, 16].iter().map(|d| (a >> d & 255).abs_diff(b >> d & 255) as u64).max().unwrap()).filter(|e| *e >= 8).count();
    for g in 0..6 {
        let film = |bouge: bool, clic: bool| {
            let (mut p, mut c) = neuve(L, H, g);
            for i in 1..=140u64 {
                let x = if bouge && i > 120 { 150 + (i as usize - 120) * 17 } else { 150 };
                if clic && i == 121 { c.clique(); }
                c.avance_sur_grille(i * 10_000_000, (x, 360), 0, Some(10_000_000));
                p.avance(&c);
            }
            image_de(&mut p, L, H, false, true)
        };
        let calme = film(false, false);
        // Deux cents millisecondes de geste, ou un clic : une tache visible.
        for (nom, autre) in [("geste", film(true, false)), ("clic", film(false, true))] {
            let n = ecart(&calme, &autre);
            println!("graine {g} {nom} : {n} points");
            assert!(n > L * H / 40, "graine {g} {nom} : {n} points");
        }
    }
}

/// Meme sous une souris affolee, aucun pli ne se retourne sur lui-meme.
#[test]
fn aucune_etoffe_ne_se_replie() {
    let (l, h) = (1920, 1080);
    let mut pire = 1024;
    for g in 0..12 {
        let (mut p, mut c) = neuve(l, h, g);
        for i in 1..600u64 {
            anime(&mut p, &mut c, l, h, i, 1);
            if i % 5 == 0 { pire = pire.min(p.resserrement()); }
        }
    }
    println!("resserrement {pire}/1024");
    assert!(pire > 0);
}

/// La houle se calme : rien ne s'emballe, meme sous une souris affolee.
#[test]
fn la_houle_reste_bornee_et_se_calme() {
    let mut c = Champ::neuf(L, H);
    c.seule = false;
    let creux = |c: &Champ| (0..L).step_by(16).flat_map(|x| (100..600).step_by(16).map(move |y| (x, y)))
        .map(|(x, y)| c.deplacement(x, y).abs() / 1024).max().unwrap();
    for i in 1..2000u64 {
        if i % 3 == 0 { c.clique(); }
        c.avance_sur_grille(i * 10_000_000, (if i % 2 == 0 { 0 } else { L - 1 }, (i * 77 % H as u64) as usize), 0, Some(1));
        assert!(creux(&c) <= 90);
    }
    for i in 2000..2900u64 { c.avance_sur_grille(i * 10_000_000, (0, 0), 0, Some(1)); }
    assert!(creux(&c) < 22, "{}", creux(&c));
}

/// `--ignored --nocapture`, optimise : preparation et trame en 1080p.
#[test]
#[ignore]
fn cout_soie_1080p() {
    let (l, h) = (1920, 1080);
    for g in [1, 4, 9] {
        let t = std::time::Instant::now();
        let (mut p, mut c) = neuve(l, h, g);
        let prepare = t.elapsed().as_millis();
        let mut s = vec![0u32; l];
        let mut t: Vec<u128> = (0..200).map(|i| {
            let d = std::time::Instant::now();
            anime(&mut p, &mut c, l, h, 1 + i, 1);
            for y in 48..h - 104 { p.ligne(0, y, &mut s, false, true); std::hint::black_box(&s); }
            d.elapsed().as_micros()
        }).collect();
        t.sort();
        println!("graine {g} preparation_ms={prepare} trame_p50_us={} p95_us={}", t[100], t[190]);
    }
}

/// Le verre d'une soie qui vit : plis floutes puis poses, contre le flou de la
/// trame posee. Les deux se valent sauf au ras d'une arete ; personne ne voit
/// jamais les deux, mais l'ecart doit rester une nuance.
#[test]
fn le_verre_de_la_soie_ressemble_au_flou_de_la_trame() {
    let (l, h) = (1920, 1080);
    for g in 0..6 {
        let (mut p, mut c) = neuve(l, h, g);
        anime(&mut p, &mut c, l, h, 1, 130);
        let mut net = image_de(&mut p, l, h, false, true);
        flou::floute_reduit(&mut net, l, h, 4, 4);
        let verre = image_de(&mut p, l, h, true, true);
        let (mut somme, mut n, mut pire) = (0u64, 0u64, 0u32);
        for y in 54..410 { for x in 1540..1896 { for d in [0, 8, 16] {
            let e = (net[y * l + x] >> d & 255).abs_diff(verre[y * l + x] >> d & 255);
            somme += e as u64; n += 1; pire = pire.max(e);
        } } }
        println!("graine {g} verre : moyen={:.2} pire={pire}", somme as f64 / n as f64);
        assert!(somme < n && pire < 16, "graine {g} : moyen={:.2} pire={pire}", somme as f64 / n as f64);
    }
}
