//! `rustc --edition 2021 --test tools/update/test_ordre_uefi.rs`
extern crate alloc;
#[path = "../reference/uefi-preboot-probe/src/ordre.rs"]
mod ordre;
use ordre::*;

#[test]
fn seul_un_disque_interne_se_reserve_le_demarrage() {
    let pci = [(2, 1), (1, 1), (1, 1)];
    let avec = |fin: &[(u8, u8)]| disque_interne(pci.iter().copied().chain(fin.iter().copied()));
    assert!(avec(&[(3, 0x17), (4, 1), (4, 4)]));
    assert!(avec(&[(3, 0x12), (4, 1)]));
    assert!(!avec(&[(3, 0x05), (4, 1)]));
    // Un boitier NVMe sur USB reste une cle.
    assert!(!avec(&[(3, 0x05), (3, 0x17), (4, 1)]));
    assert!(!avec(&[(4, 1)]));
}

#[test]
fn l_entree_passe_en_tete_sans_perdre_les_autres() {
    assert_eq!(en_tete(&[1, 0, 2, 0, 3, 0], [3, 0]), Some(vec![3, 0, 1, 0, 2, 0]));
    assert_eq!(en_tete(&[1, 0, 2, 0], [9, 0]), Some(vec![9, 0, 1, 0, 2, 0]));
    assert_eq!(en_tete(&[3, 0, 1, 0], [3, 0]), None);
    assert_eq!(en_tete(&[3, 0, 1], [1, 0]), None);
    assert_eq!(en_tete(&[], [3, 0]), Some(vec![3, 0]));
}
