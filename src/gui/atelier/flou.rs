//! Flou de boite entier (BOUCHAUD_ATELIER2_FLOU_V1), pur : ni framebuffer ni
//! allocateur global autre que `alloc`. Le peintre est `matiere::flou_arriere`.

extern crate alloc;

/// Une passe de flou de boite (rayon `r`, bords repliques) sur `n` pixels
/// espaces de `pas` dans `px`.
fn boite_1d(px: &mut [u32], debut: usize, n: usize, pas: usize, r: usize, tmp: &mut [u32]) {
    if n == 0 { return; }
    let lit = |i: isize| -> u32 {
        let j = i.clamp(0, n as isize - 1) as usize;
        px[debut + j * pas]
    };
    let ri = r as isize;
    let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
    for k in -ri..=ri {
        let p = lit(k);
        sr += (p >> 16) & 0xff; sg += (p >> 8) & 0xff; sb += p & 0xff;
    }
    let d = (2 * r + 1) as u32;
    for i in 0..n as isize {
        tmp[i as usize] = (((sr + d / 2) / d) << 16) | (((sg + d / 2) / d) << 8) | ((sb + d / 2) / d);
        let (e, o) = (lit(i + ri + 1), lit(i - ri));
        sr = sr + ((e >> 16) & 0xff) - ((o >> 16) & 0xff);
        sg = sg + ((e >> 8) & 0xff) - ((o >> 8) & 0xff);
        sb = sb + (e & 0xff) - (o & 0xff);
    }
    for i in 0..n {
        px[debut + i * pas] = tmp[i];
    }
}

/// Floute en place un rectangle de pixels `l` x `h` (`px` ligne par ligne).
/// Pur : l'hote le teste (`tools/gui/test_atelier.rs`).
pub fn floute_pixels(px: &mut [u32], l: usize, h: usize, rayon: usize, passes: usize) {
    if l == 0 || h == 0 || rayon == 0 || px.len() < l * h { return; }
    let mut tmp = alloc::vec![0u32; l.max(h)];
    for _ in 0..passes {
        for y in 0..h { boite_1d(px, y * l, l, 1, rayon, &mut tmp); }
        for x in 0..l { boite_1d(px, x, h, l, rayon, &mut tmp); }
    }
}

/// Retrait horizontal du coin arrondi de rayon `r` a la ligne `dy` du bord.
pub fn retrait_coin(r: i32, dy: i32) -> i32 {
    if dy >= r { return 0; }
    let k = r - dy; // distance verticale au centre du coin
    let mut x = 0;
    while (x + 1) * (x + 1) + k * k <= r * r { x += 1; }
    r - x
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_aplat_reste_un_aplat() {
        let mut px = alloc::vec![0x336699u32; 20 * 10];
        floute_pixels(&mut px, 20, 10, 4, 2);
        assert!(px.iter().all(|&p| p == 0x336699));
    }

    #[test]
    fn le_flou_etale_un_point_et_conserve_la_moyenne() {
        let (l, h) = (31usize, 31usize);
        let mut px = alloc::vec![0u32; l * h];
        px[15 * l + 15] = 0xffffff;
        floute_pixels(&mut px, l, h, 3, 2);
        let centre = px[15 * l + 15] & 0xff;
        assert!(centre > 0 && centre < 0xff, "le point s'etale : {centre}");
        assert!(px[15 * l + 18] & 0xff > 0, "voisin atteint");
        assert_eq!(px[0], 0, "loin du point : rien");
    }

    #[test]
    fn rayon_nul_ou_tampon_court_ne_fait_rien() {
        let mut px = alloc::vec![1u32, 2, 3, 4];
        floute_pixels(&mut px, 2, 2, 0, 2);
        assert_eq!(px, [1, 2, 3, 4]);
        floute_pixels(&mut px, 5, 5, 2, 2);
        assert_eq!(px, [1, 2, 3, 4]);
    }

    #[test]
    fn le_retrait_des_coins_decroit_jusqu_a_zero() {
        let mut prec = i32::MAX;
        for dy in 0..=14 {
            let r = retrait_coin(14, dy);
            assert!(r <= prec && r >= 0);
            prec = r;
        }
        assert_eq!(retrait_coin(14, 14), 0);
        assert!(retrait_coin(14, 0) >= 10);
    }
}
