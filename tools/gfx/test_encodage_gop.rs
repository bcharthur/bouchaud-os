//! BOUCHAUD_GOP_PRESENT_LIGNES_V1 : l'encodage par lignes produit exactement
//! l'image de l'ancien encodage pixel par pixel, et coute moins cher.
//!
//! rustc --edition 2021 --test -O tools/gfx/test_encodage_gop.rs -o /tmp/t && /tmp/t --nocapture

#[path = "../../src/drivers/display/encodage_gop.rs"]
mod encodage_gop;
use encodage_gop::*;

/// L'ancien corps de `present_firmware_rect`, mot pour mot (hors compteurs).
fn ancien(fmt: FormatGop, buf: &[u32], w: usize, x: usize, y: usize, x1: usize, y1: usize,
          lfb: &mut [u8], stride: usize) -> bool {
    let base = lfb.as_mut_ptr();
    for row in y..y1 {
        let src_row = row.saturating_mul(w);
        let dst_row = row.saturating_mul(stride);
        for col in x..x1 {
            let rgb = buf[src_row + col] & 0x00ff_ffff;
            let r = ((rgb >> 16) & 0xff) as u8;
            let g = ((rgb >> 8) & 0xff) as u8;
            let b = (rgb & 0xff) as u8;
            let enc = match fmt {
                FormatGop::Bgr => rgb & 0x00ff_ffff,
                FormatGop::Rgb => ((b as u32) << 16) | ((g as u32) << 8) | r as u32,
            };
            let Some(off) = (dst_row + col).checked_mul(4) else { return false };
            if off.saturating_add(4) > lfb.len() { return false; }
            unsafe { core::ptr::write_volatile(base.add(off) as *mut u32, enc) };
        }
    }
    true
}

fn nouveau(fmt: FormatGop, buf: &[u32], w: usize, x: usize, y: usize, x1: usize, y1: usize,
           lfb: &mut [u8], stride: usize) -> bool {
    if !rectangle_dans_lfb(x1, y1, stride, lfb.len()) { return false; }
    let base = lfb.as_mut_ptr() as *mut u32;
    for row in y..y1 {
        let s = row * w;
        unsafe { encode_ligne(fmt, &buf[s + x..s + x1], base.add(row * stride + x)) };
    }
    true
}

fn image(w: usize, h: usize) -> Vec<u32> {
    let mut v = 0x1234_5678u32;
    (0..w * h).map(|_| { v = v.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); v }).collect()
}

fn lfb(octets: usize) -> Vec<u64> { vec![0xAAAA_AAAA_AAAA_AAAAu64; octets / 8] }
fn octets(v: &mut Vec<u64>) -> &mut [u8] {
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, v.len() * 8) }
}

#[test]
fn identique_octet_pour_octet() {
    let (w, h, stride) = (97usize, 23usize, 104usize);
    let buf = image(w, h);
    for fmt in [FormatGop::Bgr, FormatGop::Rgb] {
        for &(x, y, x1, y1) in &[(0, 0, w, h), (1, 2, 50, 9), (3, 0, 4, h), (5, 5, 6, 6), (0, 22, w, 23), (2, 3, 2, 3)] {
            let (mut a, mut b) = (lfb(stride * h * 4), lfb(stride * h * 4));
            assert!(ancien(fmt, &buf, w, x, y, x1, y1, octets(&mut a), stride));
            assert!(nouveau(fmt, &buf, w, x, y, x1, y1, octets(&mut b), stride));
            assert_eq!(a, b, "{fmt:?} rect {x},{y}..{x1},{y1}");
        }
    }
}

#[test]
fn bornes_refusees_sans_ecrire() {
    let (w, h, stride) = (16usize, 8usize, 16usize);
    let buf = image(w, h);
    let mut b = lfb(stride * h * 4 - 8);
    let avant = b.clone();
    assert!(!nouveau(FormatGop::Bgr, &buf, w, 0, 0, w, h, octets(&mut b), stride));
    assert_eq!(b, avant, "un refus ne doit rien ecrire");
    assert!(rectangle_dans_lfb(w, h, stride, stride * h * 4));
    assert!(!rectangle_dans_lfb(w, h, stride, stride * h * 4 - 1));
    assert!(!rectangle_dans_lfb(usize::MAX, 2, usize::MAX, usize::MAX));
}

#[test]
fn mesure_plein_ecran_1920x1080() {
    let (w, h) = (1920usize, 1080usize);
    let buf = image(w, h);
    let mut cible = lfb(w * h * 4);
    let tours = 20;
    for fmt in [FormatGop::Bgr, FormatGop::Rgb] {
        let t = std::time::Instant::now();
        for _ in 0..tours { ancien(fmt, &buf, w, 0, 0, w, h, octets(&mut cible), w); }
        let a = t.elapsed().as_secs_f64() * 1e3 / tours as f64;
        let t = std::time::Instant::now();
        for _ in 0..tours { nouveau(fmt, &buf, w, 0, 0, w, h, octets(&mut cible), w); }
        let n = t.elapsed().as_secs_f64() * 1e3 / tours as f64;
        println!("GOP_PRESENT_HOTE {fmt:?} 1920x1080 avant_ms={a:.3} apres_ms={n:.3} gain={:.2}x", a / n);
    }
}

#[test]
fn rejoue_les_degats_depuis_la_derniere_utilisation_du_tampon() {
    // Une page reutilisee doit rattraper aussi les modifications des images
    // intermediaires. Comparer au rendu integral, marge de ligne comprise.
    let (w, h, stride) = (1919, 1080, 1928);
    for pages in [2, 3] {
        let mut src = image(w, h);
        let mut reference = lfb(stride * h * 4);
        let fmt = FormatGop::Bgr;
        assert!(nouveau(fmt, &src, w, 0, 0, w, h, octets(&mut reference), stride));
        let mut sorties = vec![reference.clone(); pages];
        let mut historique = Vec::new();
        let mut partiel = std::time::Duration::ZERO;
        let mut plein = std::time::Duration::ZERO;
        for i in 0..60 {
            let (x, y) = (i * 331 % (w - 62), i * 127 % (h - 40));
            for ligne in y..y + 41 {
                src[ligne*w+x..ligne*w+x+63].fill(i as u32);
            }
            historique.push((x, y));
            let sortie = &mut sorties[i % pages];
            let t = std::time::Instant::now();
            for &(a, b) in &historique[(i + 1).saturating_sub(pages)..] {
                assert!(nouveau(fmt, &src, w, a, b, a+63, b+41, octets(sortie), stride));
            }
            partiel += t.elapsed();
            let t = std::time::Instant::now();
            assert!(nouveau(fmt, &src, w, 0, 0, w, h, octets(&mut reference), stride));
            plein += t.elapsed();
            assert!(*sortie == reference, "pages={pages} trame={i}");
        }
        println!("Hote {pages} pages, moyenne partiel={:?} plein={:?}", partiel/60, plein/60);
    }
}
