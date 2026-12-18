//! rustc --test tools/cpu/test_etat_vectoriel.rs -o /tmp/t && /tmp/t
#[path = "../../src/arch/x86_64/etat_vectoriel.rs"]
mod etat_vectoriel;
use etat_vectoriel::*;
use std::fmt::Write as _;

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

#[test]
fn les_drapeaux_avx_ne_sont_annonces_que_si_le_noyau_les_active() {
    let (ecx, ebx) = (1 << 26 | 1 << 28 | 1 << 12 | 1 << 9, 1 << 5 | 1 << 3);
    let mut a = String::new();
    drapeaux(ecx, ebx, true, &mut a).unwrap();
    assert!(a.contains(" avx ") || a.ends_with(" avx") || a.contains(" avx"), "{a}");
    assert!(a.contains("avx2") && a.contains("fma") && a.contains("xsave"));
    let mut b = String::new();
    drapeaux(ecx, ebx, false, &mut b).unwrap();
    assert!(!b.contains("avx") && !b.contains("fma") && !b.contains("xsave"), "{b}");
    assert!(b.contains("ssse3") && b.contains("bmi1") && b.starts_with("fpu tsc"));
}

#[test]
fn retour_signal_refuse_composantes_et_bits_reserves() {
    let mut zone = [0; OCTETS];
    prepare(&mut zone);
    zone[512] = COMPOSANTES as u8;
    assert!(trame_valide(&zone, 0));
    for octet in [27, 513, 520, 527, 575] {
        zone[octet] = 0x80;
        assert!(!trame_valide(&zone, 0xffff));
        zone[octet] = 0;
    }
    zone[24] |= 0x40;
    assert!(!trame_valide(&zone, 0));
    assert!(trame_valide(&zone, 0xffff));
}
