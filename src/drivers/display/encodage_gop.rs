//! Encodage d'un rectangle du tampon arriere vers le framebuffer GOP
//! (BOUCHAUD_GOP_PRESENT_LIGNES_V1). Module pur, teste sur l'hote.
//!
//! # Le defaut
//!
//! Sur le Trigkey (Radeon Vega du Ryzen 7 5800H, sans pilote natif), l'ecran
//! est le framebuffer GOP du micrologiciel : chaque presentation du bureau
//! recopie le rectangle endommage du tampon arriere vers le LFB. La boucle
//! faisait, PAR PIXEL : un appel d'encodage avec `match` sur le format, une
//! multiplication verifiee, un test de bornes, puis une ecriture volatile.
//! Une trame plein ecran 1920x1080 en payait deux millions de fois.
//!
//! # Le remede
//!
//! Le format est choisi une fois par rectangle, les bornes verifiees une fois
//! (le dernier octet ecrit du rectangle), et la ligne s'encode en paires de
//! pixels (une ecriture de 8 octets pour deux pixels). Les ecritures restent
//! volatiles : le LFB est de la memoire de peripherique en ecriture combinee.
//! L'image produite est identique, octet pour octet (tests hote).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FormatGop {
    /// `[B,G,R,X]` en memoire : la valeur `0x00RRGGBB` telle quelle.
    Bgr,
    /// `[R,G,B,X]` en memoire : R et B echanges.
    Rgb,
}

#[inline(always)]
fn encode(format: FormatGop, rgb: u32) -> u32 {
    match format {
        FormatGop::Bgr => rgb & 0x00ff_ffff,
        FormatGop::Rgb => ((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff),
    }
}

/// Encode UN pixel (reference, et pixels isoles des bords).
pub fn encode_pixel(format: FormatGop, rgb: u32) -> u32 {
    encode(format, rgb)
}

/// Le rectangle `[x, x1) x [y, y1)` tient-il dans un LFB de `octets` octets
/// au pas de `pas` pixels ? Une seule verification remplace celle de chaque
/// pixel : l'adresse la plus haute ecrite est celle du dernier pixel.
pub fn rectangle_dans_lfb(x1: usize, y1: usize, pas: usize, octets: usize) -> bool {
    if x1 == 0 || y1 == 0 {
        return true;
    }
    let dernier = (y1 - 1)
        .checked_mul(pas)
        .and_then(|v| v.checked_add(x1 - 1))
        .and_then(|v| v.checked_add(1))
        .and_then(|v| v.checked_mul(4));
    matches!(dernier, Some(fin) if fin <= octets)
}

/// Encode `src` vers `dst` (pixels de 32 bits), ecritures volatiles.
///
/// # Safety
/// `dst` doit designer `src.len()` pixels inscriptibles, aligne sur 4 octets.
#[inline]
pub unsafe fn encode_ligne(format: FormatGop, src: &[u32], dst: *mut u32) {
    let mut i = 0usize;
    let n = src.len();
    // Aligner la destination sur 8 octets pour les ecritures par paires.
    if n != 0 && (dst as usize) & 7 != 0 {
        core::ptr::write_volatile(dst, encode(format, src[0]));
        i = 1;
    }
    // GOP BGR du Trigkey : quatre chargements entiers non alignés, puis
    // quatre écritures WC alignées. Conserver l’octet réservé à zéro.
    #[cfg(target_endian = "little")]
    if format == FormatGop::Bgr {
        while i + 8 <= n {
            let a = src.as_ptr().add(i).cast::<u64>();
            let b = dst.add(i).cast::<u64>();
            const RGB: u64 = 0x00ff_ffff_00ff_ffff;
            let p = a.read_unaligned() & RGB;
            let q = a.add(1).read_unaligned() & RGB;
            let r = a.add(2).read_unaligned() & RGB;
            let s = a.add(3).read_unaligned() & RGB;
            b.write_volatile(p);
            b.add(1).write_volatile(q);
            b.add(2).write_volatile(r);
            b.add(3).write_volatile(s);
            i += 8;
        }
    }
    while i + 2 <= n {
        let paire = (encode(format, src[i]) as u64) | ((encode(format, src[i + 1]) as u64) << 32);
        core::ptr::write_volatile(dst.add(i) as *mut u64, paire);
        i += 2;
    }
    if i < n {
        core::ptr::write_volatile(dst.add(i), encode(format, src[i]));
    }
}
