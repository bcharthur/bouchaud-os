//! Banc hote du pilote iwx (AX200) : analyse du firmware contre le VRAI fichier
//! et machines a etats contre un NIC simule.
//!     BO_FW_IWX=/chemin/iwlwifi-cc-a0-77.ucode rustc --edition 2021 --test -o /tmp/iwx tools/iwx/test_iwx.rs && BO_FW_IWX=... /tmp/iwx
#[path = "../../src/drivers/network/iwx/fw.rs"]
mod fw;
use fw::*;

fn charge_fw() -> Option<Vec<u8>> {
    let chemin = std::env::var("BO_FW_IWX").ok()?;
    std::fs::read(chemin).ok()
}

/// Firmware minimal fabrique a la main (pas de fichier necessaire).
fn fabrique(tlvs: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut f = vec![0u8; 4];
    f.extend_from_slice(&MAGIC.to_le_bytes());
    f.extend_from_slice(&[0u8; 64]);
    f.extend_from_slice(&0x4A_00_4D_00u32.to_le_bytes()); // 74.0.77.0
    f.extend_from_slice(&[0u8; 12]);
    for (t, v) in tlvs {
        f.extend_from_slice(&t.to_le_bytes());
        f.extend_from_slice(&(v.len() as u32).to_le_bytes());
        f.extend_from_slice(v);
        while f.len() % 4 != 0 { f.push(0); }
    }
    f
}

#[test]
fn un_firmware_synthetique_est_analyse() {
    let mut sec = 0x0100_0000u32.to_le_bytes().to_vec();
    sec.extend_from_slice(b"ABCDEFGH");
    let f = fabrique(&[
        (tlv::FLAGS, 0x12u32.to_le_bytes().to_vec()),
        (tlv::SEC_RT, sec),
        (tlv::API_CHANGES_SET, [1u32.to_le_bytes(), 0x80u32.to_le_bytes()].concat()),
        (tlv::ENABLED_CAPABILITIES, [0u32.to_le_bytes(), 0x4u32.to_le_bytes()].concat()),
        (tlv::N_SCAN_CHANNELS, 50u32.to_le_bytes().to_vec()),
        (tlv::CMD_VERSIONS, vec![0x01, 0x02, 0x03, 0x04]),
        (0x7777, vec![1, 2, 3]), // inconnu : ignore
    ]);
    let fw = Firmware::analyse(f).expect("analyse");
    assert_eq!(fw.flags, 0x12);
    assert_eq!(fw.sections[TypeImage::Regulier as usize].len(), 1);
    let s = fw.sections[0][0];
    assert_eq!((s.adresse, fw.octets(&s)), (0x0100_0000, &b"ABCDEFGH"[..]));
    assert!(fw.api_active(32 + 7) && !fw.api_active(32 + 6));
    assert!(fw.capa_active(2));
    assert_eq!(fw.canaux_scan, 50);
    assert_eq!(fw.version_commande(2, 1, 9), 3);
    assert_eq!(fw.version_commande(2, 9, 9), 9);
}

#[test]
fn les_firmwares_invalides_sont_refuses_proprement() {
    assert_eq!(Firmware::analyse(vec![0; 10]).err(), Some(ErreurFw::Invalide));
    let mut f = fabrique(&[]);
    f[4] ^= 1;
    assert_eq!(Firmware::analyse(f).err(), Some(ErreurFw::Magie));
    let mut f = fabrique(&[(tlv::FLAGS, vec![1, 0, 0, 0])]);
    f.truncate(f.len() - 2);
    assert!(matches!(Firmware::analyse(f), Err(ErreurFw::Tronque { .. })));
    assert!(matches!(Firmware::analyse(fabrique(&[(tlv::N_SCAN_CHANNELS, 999u32.to_le_bytes().to_vec())])),
        Err(ErreurFw::Borne { .. })));
    assert!(matches!(Firmware::analyse(fabrique(&[(tlv::PHY_SKU, vec![1, 2])])), Err(ErreurFw::Taille { .. })));
    let mut trop = Vec::new();
    for _ in 0..=SECTIONS_MAX { trop.push((tlv::SEC_RT, vec![0, 0, 0, 0, 1, 2, 3, 4])); }
    assert_eq!(Firmware::analyse(fabrique(&trop)).err(), Some(ErreurFw::TropDeSections));
}

#[test]
fn le_vrai_firmware_cc_a0_est_analyse() {
    let Some(d) = charge_fw() else {
        eprintln!("NOT_RUN : BO_FW_IWX absent (tools/lab/prepare-firmware-wifi-bt.py)");
        return;
    };
    let fw = Firmware::analyse(d).expect("le vrai firmware doit s'analyser");
    println!("version {:?} flags {:#x} phy_sku {:#x} canaux {} cpu {}", fw.version, fw.flags, fw.phy_sku, fw.canaux_scan, fw.nb_cpu);
    for t in 0..NB_TYPES {
        println!("type {} : {} sections", t, fw.sections[t].len());
    }
    assert!(!fw.sections[TypeImage::Regulier as usize].is_empty(), "image reguliere");
    // L'AX200 (famille 22000) charge UNE image unifiee : pas de section INIT.
    assert!(fw.sections[TypeImage::Init as usize].is_empty());
    assert!(fw.sections[0].len() >= 40);
    // Pas d'IML ni de PNVM : ils n'existent que pour l'AX210 (contexte gen3).
    assert!(fw.iml.is_none());
    assert_eq!(fw.versions_commandes.len(), 192);
    assert!(fw.versions_commandes.len() > 10, "versions de commandes");
    // Chaque section tient dans le fichier.
    for t in 0..NB_TYPES {
        for s in &fw.sections[t] {
            assert!(s.debut + s.longueur <= fw.donnees.len());
        }
    }
    assert!(fw.capa_active(2), "UMAC_SCAN requis");
}
