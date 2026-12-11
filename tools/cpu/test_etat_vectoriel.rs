//! rustc --test tools/cpu/test_etat_vectoriel.rs -o /tmp/t && /tmp/t
#[path = "../../src/arch/x86_64/etat_vectoriel.rs"]
mod etat_vectoriel;
use etat_vectoriel::*;

#[test]
fn avx_demande_les_deux_bits() {
    assert!(avx_possible(1 << 26 | 1 << 28));
    assert!(!avx_possible(1 << 26));
    assert!(!avx_possible(1 << 28));
    assert!(!avx_possible(0));
}

#[test]
fn la_zone_contient_les_trois_composantes() {
    assert_eq!(COMPOSANTES, 7);
    assert_eq!(OCTETS, 832);
}

#[test]
fn alignement_sur_64_et_dans_la_marge() {
    for base in 0x1000u64..0x1080 {
        let a = aligne(base);
        assert_eq!(a % 64, 0);
        assert!(a >= base && a - base < ALIGNEMENT as u64);
    }
}

#[test]
fn un_fil_neuf_a_un_entete_xsave_nul_et_mxcsr_masque() {
    let mut zone = [0u8; OCTETS];
    prepare(&mut zone);
    assert_eq!(u16::from_le_bytes([zone[0], zone[1]]), 0x37F);
    assert_eq!(u32::from_le_bytes(zone[24..28].try_into().unwrap()), 0x1F80);
    assert!(zone[512..576].iter().all(|&o| o == 0));
}
