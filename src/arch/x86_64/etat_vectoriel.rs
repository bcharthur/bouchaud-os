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

/// Drapeaux de `/proc/cpuinfo`, a la maniere de Linux. Ce qui exige AVX
/// (avx, avx2, fma, f16c, xsave) n'est annonce que si le noyau l'a vraiment
/// active : les programmes qui lisent ce fichier ne doivent pas promettre
/// plus que ce que le ring 3 peut executer.
pub fn drapeaux(ecx1: u32, ebx7: u32, avx_actif: bool, sortie: &mut impl core::fmt::Write) -> core::fmt::Result {
    sortie.write_str("fpu tsc msr pae cx8 sep cmov pat mmx fxsr sse sse2")?;
    let table: [(u32, u32, &str, bool); 14] = [
        (ecx1, 0, "pni", false),
        (ecx1, 1, "pclmulqdq", false),
        (ecx1, 9, "ssse3", false),
        (ecx1, 12, "fma", true),
        (ecx1, 19, "sse4_1", false),
        (ecx1, 20, "sse4_2", false),
        (ecx1, 23, "popcnt", false),
        (ecx1, 25, "aes", false),
        (ecx1, 26, "xsave", true),
        (ecx1, 28, "avx", true),
        (ecx1, 29, "f16c", true),
        (ebx7, 3, "bmi1", false),
        (ebx7, 5, "avx2", true),
        (ebx7, 8, "bmi2", false),
    ];
    for (mots, bit, nom, exige_avx) in table {
        if mots & (1 << bit) != 0 && (!exige_avx || avx_actif) {
            write!(sortie, " {}", nom)?;
        }
    }
    Ok(())
}

/// Seul le format XSAVE standard produit par le noyau est accepte. Les bits
/// reserves de MXCSR ou de l'en-tete provoqueraient une faute dans XRSTOR.
pub fn trame_valide(zone: &[u8; OCTETS], masque_cpu: u32) -> bool {
    let masque = if masque_cpu == 0 { 0xffbf } else { masque_cpu };
    let mxcsr = u32::from_le_bytes(zone[24..28].try_into().unwrap());
    let composantes = u64::from_le_bytes(zone[512..520].try_into().unwrap());
    mxcsr & !masque == 0
        && composantes & !COMPOSANTES == 0
        && zone[520..576].iter().all(|&octet| octet == 0)
}
