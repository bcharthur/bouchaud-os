//! BOUCHAUD_AVX_V1 : format de la zone ou un fil range ses registres de calcul.
//!
//! Sans `CR4.OSXSAVE`, le processeur annonce aux programmes qu'AVX n'existe
//! pas : le navigateur dessine et decode alors la video en SSE2, deux fois
//! plus etroit. L'activer oblige a sauver aussi la moitie haute des registres
//! YMM a chaque changement de fil, donc `XSAVE` a la place de `FXSAVE`.
//!
//! Module pur : teste sur l'hote (`tools/cpu/test_etat_vectoriel.rs`).

/// Composantes de XCR0 : x87, SSE (XMM), AVX (moitie haute des YMM).
/// AVX-512 n'est pas active : la zone ne le contient pas.
pub const COMPOSANTES: u64 = 0b111;

/// Zone historique `FXSAVE` (512), en-tete `XSAVE` (64), YMM hauts (256).
pub const OCTETS: usize = 512 + 64 + 256;

/// `XSAVE` fait une faute de protection sur une zone moins alignee.
pub const ALIGNEMENT: usize = 64;

/// CPUID.1:ECX annonce-t-il XSAVE (bit 26) ET AVX (bit 28) ?
pub fn avx_possible(ecx_feuille_1: u32) -> bool {
    ecx_feuille_1 & (1 << 26) != 0 && ecx_feuille_1 & (1 << 28) != 0
}

/// Premiere adresse alignee a partir de `base`.
pub fn aligne(base: u64) -> u64 {
    (base + ALIGNEMENT as u64 - 1) & !(ALIGNEMENT as u64 - 1)
}

/// Etat d'un fil neuf, dans une zone remise a zero. L'en-tete `XSAVE` reste
/// nul (toutes les composantes « a l'etat initial ») ; `MXCSR` est lu quand
/// meme par `XRSTOR`, et nul il demasquerait toutes les exceptions SSE.
pub fn prepare(zone: &mut [u8]) {
    zone[0..2].copy_from_slice(&0x037Fu16.to_le_bytes()); // mot de controle x87
    zone[24..28].copy_from_slice(&0x1F80u32.to_le_bytes()); // MXCSR
    zone[28..32].copy_from_slice(&0x0000_FFBFu32.to_le_bytes()); // masque MXCSR
}
