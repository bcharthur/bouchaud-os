//! Mise a l'echelle d'images, pure (BOUCHAUD_ATELIER_ECHELLE_V1).
//!
//! Sans framebuffer ni noyau : les tests d'hote l'incluent tels quels
//! (`tools/gui/test_assets_atelier.rs`). Entier uniquement.

extern crate alloc;
use alloc::vec::Vec;

/// Recadrage « cover » centre, bilineaire, de `(sl, sh)` vers `(l, h)`.
/// Arithmetique en virgule fixe 16.16 : pas de flottant par pixel.
pub fn couvre(src: &[u32], sl: usize, sh: usize, l: usize, h: usize) -> Vec<u32> {
    let mut sortie = alloc::vec![0u32; l * h];
    if sl == 0 || sh == 0 || l == 0 || h == 0 || src.len() < sl * sh {
        return sortie;
    }
    // Pas source par pixel ecran (16.16) : le plus petit des deux rapports,
    // pour que l'image COUVRE l'ecran ; l'excedent est coupe au centre.
    let pas_x = ((sl as u64) << 16) / l as u64;
    let pas_y = ((sh as u64) << 16) / h as u64;
    let pas = pas_x.min(pas_y);
    let ox = (((sl as u64) << 16) - pas * l as u64) / 2;
    let oy = (((sh as u64) << 16) - pas * h as u64) / 2;
    for y in 0..h {
        let fy = oy + pas * y as u64;
        let y0 = ((fy >> 16) as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let ty = ((fy >> 8) & 0xff) as u32;
        for x in 0..l {
            let fx = ox + pas * x as u64;
            let x0 = ((fx >> 16) as usize).min(sl - 1);
            let x1 = (x0 + 1).min(sl - 1);
            let tx = ((fx >> 8) & 0xff) as u32;
            let haut = mix(src[y0 * sl + x0], src[y0 * sl + x1], tx);
            let bas = mix(src[y1 * sl + x0], src[y1 * sl + x1], tx);
            sortie[y * l + x] = mix(haut, bas, ty) & 0x00ff_ffff;
        }
    }
    sortie
}

/// Melange entier : `t` en 256es (0 = `a`, 256 = `b`).
#[inline(always)]
pub fn mix(a: u32, b: u32, t: u32) -> u32 {
    let t = if t > 256 { 256 } else { t };
    let u = 256 - t;
    let r = (((a >> 16) & 0xff) * u + ((b >> 16) & 0xff) * t) >> 8;
    let g = (((a >> 8) & 0xff) * u + ((b >> 8) & 0xff) * t) >> 8;
    let bl = ((a & 0xff) * u + (b & 0xff) * t) >> 8;
    (r << 16) | (g << 8) | bl
}

/// Le pixel `v` dans son quart de `n` points, en huitiemes de point : les deux
/// voisins et la part du second (sur 256).
pub fn place(v: usize, n: usize) -> (usize, usize, u32) {
    let v = (2 * v + 1).saturating_sub(4);
    ((v / 8).min(n - 1), (v / 8 + 1).min(n - 1), (v % 8) as u32 * 32)
}

// Le noyau est compile sans registres vectoriels : `_mm256_*` y devient du code
// scalaire, plus lent que la boucle simple (et faux, vu le 25/12). D'ou `asm!`.

/// `scene` prend `t` 256es, `avant` le reste ; rend le nombre de pixels faits.
///
/// # Safety
/// AVX2 present et sauve.
pub unsafe fn mele_avx2(scene: &mut [u32], avant: &[u32], t: u32) -> usize { mele_arrondi_avx2(scene, avant, t, 0) }

/// Le meme, avec `arrondi` ajoute avant la division par 256.
///
/// # Safety
/// AVX2 present et sauve.
pub unsafe fn mele_arrondi_avx2(scene: &mut [u32], avant: &[u32], t: u32, arrondi: u32) -> usize {
    let n = scene.len().min(avant.len()) / 8;
    if n == 0 { return 0; }
    let k = [t * 0x10001, (256 - t) * 0x10001, arrondi * 0x10001];
    core::arch::asm!(
        "vpbroadcastd ymm4, [{k}]", "vpbroadcastd ymm5, [{k} + 4]", "vpbroadcastd ymm7, [{k} + 8]", "vpxor xmm6, xmm6, xmm6",
        "2:",
        "vmovdqu ymm0, [{s}]", "vmovdqu ymm1, [{a}]",
        "vpunpcklbw ymm2, ymm0, ymm6", "vpmullw ymm2, ymm2, ymm4", "vpunpcklbw ymm3, ymm1, ymm6", "vpmullw ymm3, ymm3, ymm5",
        "vpaddw ymm2, ymm2, ymm3", "vpaddw ymm2, ymm2, ymm7", "vpsrlw ymm2, ymm2, 8",
        "vpunpckhbw ymm0, ymm0, ymm6", "vpmullw ymm0, ymm0, ymm4", "vpunpckhbw ymm1, ymm1, ymm6", "vpmullw ymm1, ymm1, ymm5",
        "vpaddw ymm0, ymm0, ymm1", "vpaddw ymm0, ymm0, ymm7", "vpsrlw ymm0, ymm0, 8", "vpackuswb ymm0, ymm2, ymm0", "vmovdqu [{s}], ymm0",
        "add {s}, 32", "add {a}, 32", "sub {n}, 1", "jnz 2b", "vzeroupper",
        k = in(reg) k.as_ptr(), s = inout(reg) scene.as_mut_ptr() => _, a = inout(reg) avant.as_ptr() => _, n = inout(reg) n => _,
        out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _, options(nostack));
    n * 8
}

/// Le rang `a` du quart, quatre fois plus large. Rend la plage `sortie[de..a]`
/// ecrite ; les bords restent a l'appelant. Memes arrondis que `mix`.
///
/// # Safety
/// AVX2 present et sauve ; `a[0]` est le point `debut` du quart.
pub unsafe fn agrandit_avx2(a: &[u32], x0: usize, debut: usize, sortie: &mut [u32]) -> (usize, usize) { agrandit_arrondi_avx2(a, x0, debut, sortie, 0) }

/// Le meme, avec `arrondi` ajoute avant la division par 256.
///
/// # Safety
/// Comme `agrandit_avx2`.
pub unsafe fn agrandit_arrondi_avx2(a: &[u32], x0: usize, debut: usize, sortie: &mut [u32], arrondi: u16) -> (usize, usize) {
    // Les pixels 4k+2 .. 4k+5 vont du point k au point k+1.
    let premier = (6 - x0 % 4) % 4;
    if x0 + premier < 2 { return (0, 0); }
    let Some(k) = ((x0 + premier - 2) / 4).checked_sub(debut) else { return (0, 0) };
    let n = (sortie.len().saturating_sub(premier) / 4).min(a.len().saturating_sub(k + 1));
    if n == 0 { return (0, 0); }
    // Un pixel par demi-voie : 1, 3, 5, 7 huitiemes du second point ; puis le reste.
    static POIDS: [u16; 32] = [32, 32, 32, 32, 96, 96, 96, 96, 160, 160, 160, 160, 224, 224, 224, 224,
        224, 224, 224, 224, 160, 160, 160, 160, 96, 96, 96, 96, 32, 32, 32, 32];
    core::arch::asm!(
        "vmovdqu ymm4, [{w}]", "vmovdqu ymm5, [{w} + 32]", "vpxor xmm6, xmm6, xmm6",
        "vpcmpeqd xmm3, xmm3, xmm3", "vpsrld xmm3, xmm3, 8", "vpbroadcastw ymm7, [{r}]",
        "2:",
        "vpbroadcastd ymm0, [{a}]", "vpunpcklbw ymm0, ymm0, ymm6", "vpmullw ymm0, ymm0, ymm5",
        "vpbroadcastd ymm1, [{a} + 4]", "vpunpcklbw ymm1, ymm1, ymm6", "vpmullw ymm1, ymm1, ymm4",
        "vpaddw ymm0, ymm0, ymm1", "vpaddw ymm0, ymm0, ymm7", "vpsrlw ymm0, ymm0, 8", "vextracti128 xmm1, ymm0, 1",
        "vpackuswb xmm0, xmm0, xmm1", "vpand xmm0, xmm0, xmm3", "vmovdqu [{s}], xmm0",
        "add {a}, 4", "add {s}, 16", "sub {n}, 1", "jnz 2b", "vzeroupper",
        w = in(reg) POIDS.as_ptr(), r = in(reg) &arrondi, a = inout(reg) a.as_ptr().add(k) => _, s = inout(reg) sortie.as_mut_ptr().add(premier) => _,
        n = inout(reg) n => _,
        out("xmm0") _, out("xmm1") _, out("xmm3") _, out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _, options(nostack));
    (premier, premier + n * 4)
}

/// Moyenne des blocs entiers de 4 x 4 de quatre lignes de `l` points. Rend le nombre de blocs.
///
/// # Safety
/// AVX2 present et sauve ; `px` porte quatre lignes.
pub unsafe fn reduit4_avx2(px: &[u32], l: usize, sortie: &mut [u32]) -> usize {
    let n = (l / 8).min(sortie.len() / 2);
    if n == 0 || px.len() < 4 * l { return 0; }
    core::arch::asm!(
        "vpxor xmm7, xmm7, xmm7", "vpcmpeqw ymm6, ymm6, ymm6", "vpsrlw ymm6, ymm6, 15", "vpsllw ymm6, ymm6, 3",
        "2:",
        "vmovdqu ymm0, [{p}]", "vpunpcklbw ymm1, ymm0, ymm7", "vpunpckhbw ymm0, ymm0, ymm7", "vpaddw ymm1, ymm1, ymm0",
        "vmovdqu ymm0, [{p} + {l}]", "vpunpcklbw ymm2, ymm0, ymm7", "vpunpckhbw ymm0, ymm0, ymm7", "vpaddw ymm1, ymm1, ymm2", "vpaddw ymm1, ymm1, ymm0",
        "vmovdqu ymm0, [{p} + 2*{l}]", "vpunpcklbw ymm2, ymm0, ymm7", "vpunpckhbw ymm0, ymm0, ymm7", "vpaddw ymm1, ymm1, ymm2", "vpaddw ymm1, ymm1, ymm0",
        "vmovdqu ymm0, [{p} + {l3}]", "vpunpcklbw ymm2, ymm0, ymm7", "vpunpckhbw ymm0, ymm0, ymm7", "vpaddw ymm1, ymm1, ymm2", "vpaddw ymm1, ymm1, ymm0",
        "vpshufd ymm0, ymm1, 0x4e", "vpaddw ymm1, ymm1, ymm0", "vpaddw ymm1, ymm1, ymm6", "vpsrlw ymm1, ymm1, 4", "vpackuswb ymm1, ymm1, ymm1",
        "vpslld ymm1, ymm1, 8", "vpsrld ymm1, ymm1, 8", "vextracti128 xmm0, ymm1, 1", "vmovd [{s}], xmm1", "vmovd [{s} + 4], xmm0",
        "add {p}, 32", "add {s}, 8", "sub {n}, 1", "jnz 2b", "vzeroupper",
        p = inout(reg) px.as_ptr() => _, l = in(reg) l * 4, l3 = in(reg) l * 12, s = inout(reg) sortie.as_mut_ptr() => _, n = inout(reg) n => _,
        out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm6") _, out("xmm7") _, options(nostack));
    n * 2
}

/// Le processeur a AVX2, et le noyau sauve ses registres (`fond::avx2`).
pub static AVX2: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Ce que le lanceur assombrit : `mix(0, p, t)` sur une ligne.
pub fn assombrit(ligne: &mut [u32], t: u32, avx2: bool) {
    static NOIR: [u32; 256] = [0; 256];
    for bloc in ligne.chunks_mut(NOIR.len()) {
        // SAFETY : AVX2 atteste par l'appelant ; huit pixels par tour, dans les bornes.
        let n = if avx2 { unsafe { mele_avx2(bloc, &NOIR, t) } } else { 0 };
        for p in &mut bloc[n..] { *p = mix(0, *p, t); }
    }
}
