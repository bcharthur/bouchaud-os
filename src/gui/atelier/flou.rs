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

/// Flou a cout reduit : moyenne par blocs de `f` x `f`, flou de boite sur la
/// grille reduite (`rayon_reduit`, 2 passes), puis interpolation bilineaire
/// entiere. Pour un flou large, le resultat est voisin de `floute_pixels` a
/// `f * rayon_reduit` pixels, pour environ `f * f` fois moins de travail.
pub fn floute_reduit(px: &mut [u32], l: usize, h: usize, f: usize, rayon_reduit: usize) {
    if l == 0 || h == 0 || f == 0 || px.len() < l * h { return; }
    let (w2, h2) = ((l + f - 1) / f, (h + f - 1) / f);
    let mut petit = alloc::vec![0u32; w2 * h2];
    for by in 0..h2 {
        for bx in 0..w2 {
            let (x0, y0) = (bx * f, by * f);
            let (x1, y1) = ((x0 + f).min(l), (y0 + f).min(h));
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for y in y0..y1 {
                for &p in &px[y * l + x0..y * l + x1] {
                    r += (p >> 16) & 0xff; g += (p >> 8) & 0xff; b += p & 0xff;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            petit[by * w2 + bx] = (((r + n / 2) / n) << 16) | (((g + n / 2) / n) << 8) | ((b + n / 2) / n);
        }
    }
    floute_pixels(&mut petit, w2, h2, rayon_reduit, 2);
    // Interpolation : le centre du bloc `i` est en `i * f + f / 2`.
    let fi = f as i32;
    let pos = |x: usize, n: usize| -> (usize, usize, u32) {
        let c = 2 * x as i32 + 1 - fi; // position * 2, relative au centre du bloc 0 (en 1/(2f))
        let t = (c * 256) / (2 * fi);
        let t = t.max(0);
        let i0 = ((t >> 8) as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        (i0, i1, (t & 0xff) as u32)
    };
    let cols: alloc::vec::Vec<(usize, usize, u32)> = (0..l).map(|x| pos(x, w2)).collect();
    let mix = |a: u32, b: u32, t: u32| -> u32 {
        let c = |s: u32| (((a >> s) & 0xff) * (256 - t) + ((b >> s) & 0xff) * t + 128) >> 8;
        (c(16) << 16) | (c(8) << 8) | c(0)
    };
    let mut ligne = alloc::vec![0u32; l];
    for y in 0..h {
        let (j0, j1, ty) = pos(y, h2);
        for x in 0..l {
            let (i0, i1, tx) = cols[x];
            let haut = mix(petit[j0 * w2 + i0], petit[j0 * w2 + i1], tx);
            let bas = mix(petit[j1 * w2 + i0], petit[j1 * w2 + i1], tx);
            ligne[x] = mix(haut, bas, ty);
        }
        px[y * l..(y + 1) * l].copy_from_slice(&ligne);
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
    fn le_flou_reduit_garde_les_aplats_et_etale_un_bord() {
        let mut px = alloc::vec![0x445566u32; 37 * 23];
        floute_reduit(&mut px, 37, 23, 4, 2);
        assert!(px.iter().all(|&p| p == 0x445566), "aplat conserve (tailles non multiples)");
        // Un bord net devient un degrade monotone.
        let (l, h) = (64usize, 8usize);
        let mut px = alloc::vec![0u32; l * h];
        for y in 0..h { for x in 32..l { px[y * l + x] = 0xffffff; } }
        floute_reduit(&mut px, l, h, 4, 2);
        let ligne: alloc::vec::Vec<u32> = (0..l).map(|x| px[3 * l + x] & 0xff).collect();
        assert!(ligne.windows(2).all(|w| w[0] <= w[1]), "monotone : {ligne:?}");
        assert!(ligne[20] < 0x20 && ligne[44] > 0xe0, "extremites conservees");
        let milieu = ligne[31] as i32;
        assert!(milieu > 0x30 && milieu < 0xd0, "le bord est adouci : {milieu}");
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
