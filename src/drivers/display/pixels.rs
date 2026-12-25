//! Operations de pixels du tampon arriere, pures (BOUCHAUD_GFX_PIXELS_V1).
//!
//! Aucune dependance au pilote : `tools/gfx/test_pixels.rs` inclut ce fichier
//! tel quel et le compare, pour TOUTES les couvertures et un echantillon dense
//! de couleurs, a la formule d'origine (trois canaux, trois divisions).
//!
//! # Le melange, deux canaux a la fois
//!
//! La formule d'origine, par canal : `(s * a + d * (255 - a)) / 255`. Elle est
//! exacte et le reste ici :
//!
//! * rouge et bleu sont traites ENSEMBLE dans un mot de 32 bits, chacun dans
//!   sa voie de 16 bits. Une voie vaut au plus `255 * 255 = 65 025` : elle ne
//!   deborde jamais sur sa voisine ;
//! * la division par 255 est remplacee par `(x + 1 + (x >> 8)) >> 8`, EXACTE
//!   pour tout `x` de 0 a 65 025 -- donc pour toute valeur qu'une voie peut
//!   prendre (le test hote le verifie sur tout l'intervalle ; elle cesse de
//!   l'etre a 65 535, que la somme d'une voie n'atteint jamais).
//!
//! Deux multiplications par pixel au lieu de six, aucune division, et le
//! resultat est identique au bit pres.
//!
//! # Le remplissage, deux pixels a la fois
//!
//! `fill` sur une tranche de `u32` produit, sans SSE (cible `-sse`), une
//! boucle d'une ecriture de 4 octets par pixel. Sous QEMU TCG, chaque tour de
//! boucle est traduit : c'est le nombre d'iterations qui coute. Ecrire le motif
//! `rgb:rgb` par mots de 64 bits divise ce nombre par deux. Sur x86_64, le
//! pilote passe par `rep stosq` (voir `bochs::remplit`), que le materiel
//! execute par lignes de cache entieres.

/// Melange `rgb` (0x00RRGGBB) sur `dst` a l'opacite `a` (1..=254).
///
/// Identique au bit pres a la formule a trois canaux.
#[inline(always)]
pub fn melange(dst: u32, rgb: u32, a: u32) -> u32 {
    let inv = 255 - a;
    let rb = (dst & 0x00ff_00ff) * inv + (rgb & 0x00ff_00ff) * a;
    let g = ((dst >> 8) & 0xff) * inv + ((rgb >> 8) & 0xff) * a;
    let rb = ((rb + 0x0001_0001 + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
    let g = (g + 1 + (g >> 8)) >> 8;
    rb | (g << 8)
}

/// Melange une couleur uniforme sur toute la ligne, a opacite fixe (1..=254).
#[inline]
pub fn melange_ligne(ligne: &mut [u32], rgb: u32, a: u32) {
    // SAFETY : AVX2 atteste ; huit points par tour, dans la tranche.
    let faits = if AVX2.load(core::sync::atomic::Ordering::Relaxed) { unsafe { melange_ligne_avx2(ligne, rgb, a) } } else { 0 };
    let ligne = &mut ligne[faits..];
    // La part de la source ne depend pas du pixel : calculee une fois.
    let inv = 255 - a;
    let s_rb = (rgb & 0x00ff_00ff) * a;
    let s_g = ((rgb >> 8) & 0xff) * a;
    for px in ligne.iter_mut() {
        let d = *px;
        let rb = (d & 0x00ff_00ff) * inv + s_rb;
        let g = ((d >> 8) & 0xff) * inv + s_g;
        let rb = ((rb + 0x0001_0001 + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
        let g = (g + 1 + (g >> 8)) >> 8;
        *px = rb | (g << 8);
    }
}

/// Le processeur a AVX2, et le noyau sauve ses registres (`atelier::fond::avx2`).
pub static AVX2: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Compose une ligne d'image `0xAARRGGBB` : `melange` point par point, opaque
/// et transparent compris. Rend le nombre de points touches.
pub fn melange_image(ligne: &mut [u32], image: &[u32]) -> u64 {
    // SAFETY : AVX2 atteste ; huit points par tour, dans les deux tranches.
    let faits = if AVX2.load(core::sync::atomic::Ordering::Relaxed) { unsafe { melange_image_avx2(ligne, image) } } else { 0 };
    let mut touches = image[..faits.min(image.len())].iter().filter(|s| **s >> 24 != 0).count() as u64;
    for (d, &s) in ligne[faits..].iter_mut().zip(&image[faits..]) {
        match s >> 24 {
            0 => continue,
            255 => *d = s & 0x00ff_ffff,
            a => *d = melange(*d, s, a),
        }
        touches += 1;
    }
    touches
}

// Huit points par tour. `asm!` : la cible du noyau est `-sse`.
/// # Safety
/// AVX2 present et sauve.
unsafe fn melange_image_avx2(ligne: &mut [u32], image: &[u32]) -> usize {
    let n = ligne.len().min(image.len()) / 8;
    if n == 0 { return 0; }
    core::arch::asm!(
        "vpxor xmm7, xmm7, xmm7", "vpcmpeqw ymm6, ymm6, ymm6", "vpsrlw ymm5, ymm6, 15", "vpsrlw ymm6, ymm6, 8",
        "2:",
        "vmovdqu ymm0, [{s}]", "vpsrld ymm8, ymm0, 24", "vptest ymm8, ymm8", "jz 3f",
        "vmovdqu ymm1, [{d}]",
        // La moitie basse de chaque voie : s * a + d * (255 - a), puis / 255.
        "vpunpcklbw ymm2, ymm0, ymm7", "vpshuflw ymm3, ymm2, 0xff", "vpshufhw ymm3, ymm3, 0xff",
        "vpmullw ymm2, ymm2, ymm3", "vpsubw ymm3, ymm6, ymm3", "vpunpcklbw ymm4, ymm1, ymm7", "vpmullw ymm4, ymm4, ymm3",
        "vpaddw ymm2, ymm2, ymm4", "vpsrlw ymm4, ymm2, 8", "vpaddw ymm2, ymm2, ymm5", "vpaddw ymm2, ymm2, ymm4", "vpsrlw ymm2, ymm2, 8",
        "vpunpckhbw ymm0, ymm0, ymm7", "vpshuflw ymm3, ymm0, 0xff", "vpshufhw ymm3, ymm3, 0xff",
        "vpmullw ymm0, ymm0, ymm3", "vpsubw ymm3, ymm6, ymm3", "vpunpckhbw ymm4, ymm1, ymm7", "vpmullw ymm4, ymm4, ymm3",
        "vpaddw ymm0, ymm0, ymm4", "vpsrlw ymm4, ymm0, 8", "vpaddw ymm0, ymm0, ymm5", "vpaddw ymm0, ymm0, ymm4", "vpsrlw ymm0, ymm0, 8",
        "vpackuswb ymm0, ymm2, ymm0", "vpslld ymm0, ymm0, 8", "vpsrld ymm0, ymm0, 8",
        // Un point transparent garde ses trente-deux bits.
        "vpcmpeqd ymm8, ymm8, ymm7", "vpblendvb ymm0, ymm0, ymm1, ymm8", "vmovdqu [{d}], ymm0",
        "3:", "add {s}, 32", "add {d}, 32", "sub {n}, 1", "jnz 2b", "vzeroupper",
        s = inout(reg) image.as_ptr() => _, d = inout(reg) ligne.as_mut_ptr() => _, n = inout(reg) n => _,
        out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _, out("xmm8") _,
        options(nostack));
    n * 8
}

/// `melange_ligne`, huit points par tour.
///
/// # Safety
/// AVX2 present et sauve.
unsafe fn melange_ligne_avx2(ligne: &mut [u32], rgb: u32, a: u32) -> usize {
    let n = ligne.len() / 8;
    if n == 0 { return 0; }
    let k = [(rgb & 0xff) * a | (((rgb >> 8) & 0xff) * a) << 16, ((rgb >> 16) & 0xff) * a, (255 - a) * 0x10001];
    core::arch::asm!(
        "vpxor xmm7, xmm7, xmm7", "vpcmpeqw ymm5, ymm5, ymm5", "vpsrlw ymm5, ymm5, 15",
        "vpbroadcastq ymm6, [{k}]", "vpaddw ymm6, ymm6, ymm5", "vpbroadcastd ymm3, [{k} + 8]",
        "2:",
        "vmovdqu ymm0, [{d}]",
        "vpunpcklbw ymm1, ymm0, ymm7", "vpmullw ymm1, ymm1, ymm3", "vpaddw ymm1, ymm1, ymm6", "vpsubw ymm2, ymm1, ymm5", "vpsrlw ymm2, ymm2, 8", "vpaddw ymm1, ymm1, ymm2", "vpsrlw ymm1, ymm1, 8",
        "vpunpckhbw ymm0, ymm0, ymm7", "vpmullw ymm0, ymm0, ymm3", "vpaddw ymm0, ymm0, ymm6", "vpsubw ymm2, ymm0, ymm5", "vpsrlw ymm2, ymm2, 8", "vpaddw ymm0, ymm0, ymm2", "vpsrlw ymm0, ymm0, 8",
        "vpackuswb ymm0, ymm1, ymm0", "vpslld ymm0, ymm0, 8", "vpsrld ymm0, ymm0, 8", "vmovdqu [{d}], ymm0",
        "add {d}, 32", "sub {n}, 1", "jnz 2b", "vzeroupper",
        k = in(reg) k.as_ptr(), d = inout(reg) ligne.as_mut_ptr() => _, n = inout(reg) n => _,
        out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm5") _, out("xmm6") _, out("xmm7") _, options(nostack));
    n * 8
}

/// Remplissage portable par mots de 64 bits. Reference du test hote, et
/// chemin de toute architecture sans `rep stosq`.
#[inline]
pub fn remplit_portable(ligne: &mut [u32], rgb: u32) {
    let (tete, milieu, queue) = unsafe { ligne.align_to_mut::<u64>() };
    tete.fill(rgb);
    milieu.fill(((rgb as u64) << 32) | rgb as u64);
    queue.fill(rgb);
}
