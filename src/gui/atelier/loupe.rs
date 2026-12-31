//! Loupe d'ecran (BOUCHAUD_LOUPE_V1) : l'image finie du bureau, agrandie au
//! dernier moment. Toute application en profite, sans rien savoir.
//!
//! La vue suit le pointeur, et le pointeur reste ou il est : le point qu'il vise
//! dans l'image est celui qu'il montre a l'ecran. Un clic tombe donc juste, et le
//! curseur materiel n'a rien a changer.
//!
//! Pur, en entiers : teste sur l'hote (`tools/gui/test_atelier.rs`).

extern crate alloc;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Agrandissements proposes, en pour cent.
pub const NIVEAUX: [u32; 6] = [100, 125, 150, 200, 300, 400];
static ZOOM: AtomicU32 = AtomicU32::new(100);
static VISE: AtomicU64 = AtomicU64::new(0);

pub fn active() -> bool { ZOOM.load(Ordering::Relaxed) > 100 }
pub fn regle(niveau: u8) { ZOOM.store(NIVEAUX[(niveau as usize).min(NIVEAUX.len() - 1)], Ordering::Relaxed) }
pub fn vise(x: usize, y: usize) {
    VISE.store((x as u64) << 32 | y as u32 as u64, Ordering::Relaxed);
    // Le noyau agrandit ce qu'il montre : il doit savoir ou, avant que la loupe s'ouvre.
    #[cfg(bureau_ring3)]
    crate::appel::loupe_vise(x, y);
}

/// Ou commence l'image montree, et de combien on y avance par pixel d'ecran
/// (16.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vue { x: u32, y: u32, pas: u32 }

impl Vue {
    pub fn de(zoom: u32, (x, y): (u32, u32)) -> Vue {
        let pas = (100 << 16) / zoom.max(100);
        Vue { x: x * ((1 << 16) - pas), y: y * ((1 << 16) - pas), pas }
    }
    pub fn courante(l: usize, h: usize) -> Vue {
        let v = VISE.load(Ordering::Relaxed);
        Vue::de(ZOOM.load(Ordering::Relaxed),
            (((v >> 32) as usize).min(l.saturating_sub(1)) as u32, (v as u32 as usize).min(h.saturating_sub(1)) as u32))
    }
}

/// Deux canaux a la fois ; `t` en 256es.
#[inline(always)]
fn mele(a: u32, b: u32, t: u32) -> u32 {
    let u = 256 - t;
    (((a & 0xff00ff) * u + (b & 0xff00ff) * t) >> 8 & 0xff00ff) | (((a & 0xff00) * u + (b & 0xff00) * t) >> 8 & 0xff00)
}

/// Rend l'image `src` (`l` x `h`) vue par `vue`, ligne par ligne. Une ligne source
/// n'est etiree qu'une fois : les suivantes ne font que melanger.
pub fn agrandit(src: &[u32], l: usize, h: usize, vue: Vue, mut ecrit: impl FnMut(usize, &[u32])) {
    if l == 0 || h == 0 || src.len() < l * h { return; }
    let etire = |y: usize, ligne: &mut [u32]| {
        let s = &src[y * l..(y + 1) * l];
        let mut fx = vue.x;
        for p in ligne.iter_mut() {
            let x = ((fx >> 16) as usize).min(l - 1);
            *p = mele(s[x], s[(x + 1).min(l - 1)], fx >> 8 & 0xff);
            fx += vue.pas;
        }
    };
    let mut lignes = [alloc::vec![0u32; l], alloc::vec![0u32; l]];
    let mut sortie = alloc::vec![0u32; l];
    let mut tenue = usize::MAX;
    for y in 0..h {
        let fy = vue.y + y as u32 * vue.pas;
        let (haut, t) = (((fy >> 16) as usize).min(h - 1), fy >> 8 & 0xff);
        if haut != tenue {
            if tenue != usize::MAX && haut == tenue + 1 { lignes.swap(0, 1) } else { etire(haut, &mut lignes[0]) }
            etire((haut + 1).min(h - 1), &mut lignes[1]);
            tenue = haut;
        }
        for ((p, &a), &b) in sortie.iter_mut().zip(&lignes[0]).zip(&lignes[1]) { *p = mele(a, b, t); }
        ecrit(y, &sortie);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn image(src: &[u32], l: usize, h: usize, vue: Vue) -> Vec<u32> {
        let mut v = Vec::new();
        agrandit(src, l, h, vue, |y, ligne| { assert_eq!(y * l, v.len()); v.extend_from_slice(ligne) });
        v
    }

    #[test]
    fn a_cent_pour_cent_rien_ne_change() {
        let src: Vec<u32> = (0..64 * 48u32).map(|i| i.wrapping_mul(2654435761) & 0xffffff).collect();
        assert_eq!(image(&src, 64, 48, Vue::de(100, (31, 17))), src);
    }

    #[test]
    fn le_pointeur_montre_ce_qu_il_vise() {
        let (l, h) = (1920usize, 1080usize);
        let src: Vec<u32> = (0..l * h).map(|i| (i % l) as u32 | ((i / l) as u32) << 12).collect();
        for zoom in &NIVEAUX[1..] {
            for (x, y) in [(0, 0), (l - 1, h - 1), (960, 540), (1, 1079), (1700, 33)] {
                let vue = Vue::de(*zoom, (x as u32, y as u32));
                let (dx, dy) = ((vue.x + x as u32 * vue.pas) >> 16, (vue.y + y as u32 * vue.pas) >> 16);
                assert_eq!((dx as usize, dy as usize), (x, y), "{zoom}");
                // Jamais hors de l'image.
                assert!((vue.x + (l as u32 - 1) * vue.pas) >> 16 < l as u32 && (vue.y + (h as u32 - 1) * vue.pas) >> 16 < h as u32);
            }
        }
        let v = image(&src, l, h, Vue::de(200, (960, 540)));
        assert_eq!(v[540 * l + 960], src[540 * l + 960]);
    }

    #[test]
    fn deux_fois_plus_grand() {
        // Un trait d'un pixel en devient deux, jamais moins.
        let mut src = alloc::vec![0u32; 40 * 40];
        for y in 0..40 { src[y * 40 + 20] = 0xffffff; }
        let v = image(&src, 40, 40, Vue::de(200, (20, 20)));
        assert_eq!(v[20 * 40 + 20], 0xffffff);
        assert_eq!((v[20 * 40 + 19] & 0xff, v[20 * 40 + 21] & 0xff, v[20 * 40 + 22]), (0x7f, 0x7f, 0));
        assert_eq!(v[5 * 40 + 20], v[35 * 40 + 20]);
    }

    #[test]
    fn une_image_trop_courte_n_ecrit_rien() { assert!(image(&[1, 2, 3], 2, 2, Vue::de(200, (0, 0))).is_empty()); }
}
