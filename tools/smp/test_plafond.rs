//! BOUCHAUD_PLAFOND_UTIL_V1 : le palier de frequence d'une tache, module de PRODUCTION.
#[path = "../../src/kernel/scheduler/plafond.rs"]
mod plafond;
use plafond::*;

const RYZEN: [u32; 8] = [3200, 2400, 1200, 0, 0, 0, 0, 0];

#[test]
fn sans_plafond_rien_ne_ralentit() {
    assert_eq!(palier(PLEIN, &RYZEN), 0);
    assert_eq!(palier(u32::MAX, &RYZEN), 0);
}

#[test]
fn le_palier_tient_toujours_la_part_demandee() {
    for p in 0..PLEIN {
        let i = palier(p, &RYZEN);
        assert!(i < 3 && u64::from(RYZEN[i]) * 1024 >= u64::from(p) * 3200, "{p} -> {i}");
    }
    assert_eq!(palier(768, &RYZEN), 1);
    assert_eq!(palier(384, &RYZEN), 2);
}

#[test]
fn une_machine_sans_palier_reste_a_zero() {
    assert_eq!(palier(100, &[]), 0);
    assert_eq!(palier(100, &[0; 8]), 0);
}

#[test]
fn la_frequence_se_lit_dans_la_definition() {
    assert_eq!(mhz_zen(1 << 63 | 8 << 8 | 128), 3200);
    assert_eq!(mhz_zen(8 << 8 | 128), 0);
    assert_eq!(mhz_zen(1 << 63 | 128), 0);
}

fn attr(taille: u32, drapeaux: u64, max: u32) -> Vec<u8> {
    let mut o = vec![0u8; 56];
    o[0..4].copy_from_slice(&taille.to_le_bytes());
    o[8..16].copy_from_slice(&drapeaux.to_le_bytes());
    o[52..56].copy_from_slice(&max.to_le_bytes());
    o
}

#[test]
fn seule_la_borne_d_utilisation_est_comprise() {
    assert_eq!(plafond_demande(&attr(56, 0x58, 512)), Some(512));
    assert_eq!(plafond_demande(&attr(56, 0x58, u32::MAX)), Some(PLEIN));
    assert_eq!(plafond_demande(&attr(56, 0x58, 1025)), None);
    assert_eq!(plafond_demande(&attr(48, 0x58, 512)), None);
    assert_eq!(plafond_demande(&attr(56, 0x40, 512)), None);
    assert_eq!(plafond_demande(&[0; 20]), None);
}
