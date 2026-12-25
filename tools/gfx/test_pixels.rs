//! Operations de pixels du tampon arriere (BOUCHAUD_GFX_PIXELS_V1).
//!
//! Le fragment de production `src/drivers/display/pixels.rs` est inclus tel
//! quel. Ce qui est etabli ici : le melange par paires de canaux rend, au bit
//! pres, ce que rendait la formule a trois canaux et trois divisions, et le
//! remplissage par mots de 64 bits ecrit exactement les pixels demandes, quel
//! que soit l'alignement.

#![allow(dead_code)]

#[path = "../../src/drivers/display/pixels.rs"]
mod pixels;

use pixels::*;

/// La formule d'origine de `bochs::melange_pixel`, recopiee telle qu'elle
/// etait avant BOUCHAUD_GFX_PIXELS_V1.
fn reference(dst: u32, rgb: u32, alpha: u8) -> u32 {
    let a = alpha as u32;
    let inv = 255 - a;
    let dr = (dst >> 16) & 0xff; let dg = (dst >> 8) & 0xff; let db = dst & 0xff;
    let sr = (rgb >> 16) & 0xff; let sg = (rgb >> 8) & 0xff; let sb = rgb & 0xff;
    let r = (sr * a + dr * inv) / 255;
    let g = (sg * a + dg * inv) / 255;
    let b = (sb * a + db * inv) / 255;
    (r << 16) | (g << 8) | b
}

#[test]
fn la_division_par_255_est_exacte_sur_toute_valeur_de_voie() {
    // 255 * 255 : la plus grande valeur qu'une voie peut prendre.
    for x in 0u32..=65_025 {
        assert_eq!((x + 1 + (x >> 8)) >> 8, x / 255, "x = {}", x);
    }
}

#[test]
fn chaque_canal_toutes_couvertures_toutes_valeurs() {
    // Un canal a la fois, les deux autres a des valeurs extremes : couvre
    // les 254 couvertures x 256 x 256 combinaisons de chaque voie.
    for a in 1u8..=254 {
        for s in 0u32..=255 {
            for d in 0u32..=255 {
                for decalage in [0u32, 8, 16] {
                    let autre = 0x00a5_5aa5 & !(0xff << decalage);
                    let dst = (d << decalage) | autre;
                    let src = (s << decalage) | (0x005a_a55a & !(0xff << decalage));
                    assert_eq!(melange(dst, src, a as u32), reference(dst, src, a),
                        "a={} s={} d={} canal={}", a, s, d, decalage);
                }
            }
        }
    }
}

#[test]
fn l_octet_haut_est_ignore_et_jamais_ecrit() {
    for a in [1u8, 77, 128, 200, 254] {
        let r = melange(0xff12_3456, 0xee65_4321, a as u32);
        assert_eq!(r >> 24, 0);
        assert_eq!(r, reference(0x0012_3456, 0x0065_4321, a));
    }
}

#[test]
fn melange_ligne_egale_melange_pixel_par_pixel() {
    let mut graine = 0x1234_5678u32;
    let mut alea = || { graine ^= graine << 13; graine ^= graine >> 17; graine ^= graine << 5; graine };
    for a in 1u32..=254 {
        let rgb = alea() & 0x00ff_ffff;
        let mut ligne: Vec<u32> = (0..37).map(|_| alea() & 0x00ff_ffff).collect();
        let attendu: Vec<u32> = ligne.iter().map(|&d| reference(d, rgb, a as u8)).collect();
        melange_ligne(&mut ligne, rgb, a);
        assert_eq!(ligne, attendu, "a={}", a);
    }
}

#[test]
fn remplissage_exact_a_tout_alignement_et_toute_longueur() {
    let mut tampon = vec![0xdead_beefu32; 128];
    for debut in 0..5 {
        for longueur in 0..70 {
            tampon.fill(0xdead_beef);
            remplit_portable(&mut tampon[debut..debut + longueur], 0x0012_3456);
            for (i, &px) in tampon.iter().enumerate() {
                let dedans = i >= debut && i < debut + longueur;
                assert_eq!(px, if dedans { 0x0012_3456 } else { 0xdead_beef },
                    "debut={} longueur={} i={}", debut, longueur, i);
            }
        }
    }
}

/// AVX2 et boucle simple, au bit pres : image a toutes les couvertures, et couleur unie.
#[test]
fn melanges_vectoriels_identiques_aux_simples() {
    use std::sync::atomic::Ordering::Relaxed;
    if !std::is_x86_feature_detected!("avx2") { return; }
    let hasard = |i: u32| i.wrapping_mul(0x9e37_79b9).rotate_left(13) ^ i.wrapping_mul(0x85eb_ca6b);
    for l in [0usize, 1, 7, 8, 9, 64, 6553] {
        for tour in 0..12u32 {
            let fond: Vec<u32> = (0..l as u32).map(|i| hasard(i + tour * 7919)).collect();
            let image: Vec<u32> = (0..l as u32).map(|i| {
                let s = hasard(i * 3 + 1 + tour * 104729);
                match i / 16 % 4 { 0 => s & 0xff_ffff, 1 => s | 0xff00_0000, 2 if i % 3 == 0 => s & 0xff_ffff, _ => s }
            }).collect();
            let (mut a, mut b) = (fond.clone(), fond.clone());
            let na = melange_image(&mut a, &image);
            AVX2.store(true, Relaxed);
            let nb = melange_image(&mut b, &image);
            AVX2.store(false, Relaxed);
            assert!(a == b && na == nb, "image l={l}");
        }
        for alpha in 1..255u32 {
            let fond: Vec<u32> = (0..l.min(600) as u32).map(hasard).collect();
            let (mut a, mut b) = (fond.clone(), fond);
            melange_ligne(&mut a, hasard(alpha), alpha);
            AVX2.store(true, Relaxed);
            melange_ligne(&mut b, hasard(alpha), alpha);
            AVX2.store(false, Relaxed);
            assert!(a == b, "ligne l={l} alpha={alpha}");
        }
    }
}

/// Le gain, sur une ligne de widgets (`cargo` n'en fait pas un seuil).
#[test]
#[ignore]
fn mesure() {
    use std::sync::atomic::Ordering::Relaxed;
    let image: Vec<u32> = (0..170_000u32).map(|i| i.wrapping_mul(0x9e37_79b9)).collect();
    let mut fond = image.clone();
    for avx in [false, true] {
        AVX2.store(avx, Relaxed);
        let t = std::time::Instant::now();
        for _ in 0..200 { melange_image(&mut fond, &image); }
        let i = t.elapsed().as_micros() / 200;
        let t = std::time::Instant::now();
        for _ in 0..200 { melange_ligne(&mut fond, 0x123456, 77); }
        println!("avx2={avx} image_us={i} ligne_us={}", t.elapsed().as_micros() / 200);
    }
    AVX2.store(false, Relaxed);
}
