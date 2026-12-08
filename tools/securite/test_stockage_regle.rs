//! BOUCHAUD_CLE_USB_TEST_V1 : la regle des commandes de stockage d'une image
//! d'essai sur cle USB (`src/drivers/api/stockage_regle.rs`, incluse telle
//! quelle).
//!
//! Ce qui est cherche ici, ce sont les REFUS : une ecriture, une vidange, un
//! formatage, un effacement, un TRIM, une commande inconnue ne doivent
//! jamais partir vers un disque interne -- ni vers une cle USB dont l'identite
//! n'est pas etablie au-dela du doute.
//!
//! Lance par `tools/ci/run_host_tests.sh`.

#![allow(dead_code)]

#[path = "../../src/drivers/api/stockage_regle.rs"]
mod regle;

use regle::*;

const CLE: bool = true;

fn v(support: Support, identite: Identite, classe: Classe) -> Verdict {
    verdict(CLE, support, identite, false, classe)
}

// --- Les classes -------------------------------------------------------------

#[test]
fn ata_lectures_permises_ecritures_et_le_reste_non() {
    for c in [0xEC, 0xA1, 0x20, 0x24, 0xC8, 0x25, 0x40, 0xE5] {
        assert_eq!(classe_ata(c), Classe::SansEffet, "{c:#x}");
    }
    for c in [0x30, 0x34, 0xCA, 0x35, 0xC5, 0x39, 0x3D, 0xE7, 0xEA] {
        assert_eq!(classe_ata(c), Classe::Ecriture, "{c:#x}");
    }
    // TRIM, SECURITY ERASE PREPARE/UNIT, DOWNLOAD MICROCODE, SET FEATURES,
    // SET MAX, SANITIZE, et ce que personne n'a liste.
    for c in [0x06, 0xF3, 0xF4, 0x92, 0x93, 0xEF, 0xF9, 0xB4, 0x00, 0xFF, 0x91] {
        assert_eq!(classe_ata(c), Classe::Interdite, "{c:#x}");
    }
}

#[test]
fn toute_commande_ata_inconnue_est_interdite() {
    let connues = [
        0xEC, 0xA1, 0x20, 0x21, 0x24, 0xC8, 0xC9, 0x25, 0xC4, 0x29, 0x40, 0x41, 0x42, 0xE5,
        0x30, 0x31, 0x34, 0xCA, 0xCB, 0x35, 0xC5, 0x39, 0x3D, 0xE7, 0xEA,
    ];
    for c in 0u8..=255 {
        if !connues.contains(&c) {
            assert_eq!(classe_ata(c), Classe::Interdite, "{c:#x}");
        }
    }
}

fn sqe(opcode: u8, cdw10: u32) -> [u32; 16] {
    let mut s = [0u32; 16];
    s[0] = opcode as u32 | (0x1234 << 16);
    s[10] = cdw10;
    s
}

#[test]
fn nvme_admin_seules_les_files_et_l_identification() {
    for op in [0x00, 0x01, 0x02, 0x04, 0x05, 0x06, 0x08, 0x0A, 0x0C] {
        assert_eq!(classe_nvme(true, &sqe(op, 0)), Classe::SansEffet, "{op:#x}");
    }
    // Set Features : le nombre de files seulement, et jamais « sauve ».
    assert_eq!(classe_nvme(true, &sqe(0x09, 0x07)), Classe::SansEffet);
    assert_eq!(classe_nvme(true, &sqe(0x09, 0x07 | 1 << 31)), Classe::Interdite);
    assert_eq!(classe_nvme(true, &sqe(0x09, 0x06)), Classe::Interdite, "cache d'ecriture volatil");
    assert_eq!(classe_nvme(true, &sqe(0x09, 0x02)), Classe::Interdite, "gestion d'energie");
    // Namespace Management/Attachment, Firmware Commit/Download, Format NVM,
    // Security Send, Sanitize, Device Self-test, propres au fabricant.
    for op in [0x0D, 0x15, 0x10, 0x11, 0x80, 0x81, 0x84, 0x14, 0xC0, 0xFF] {
        assert_eq!(classe_nvme(true, &sqe(op, 0)), Classe::Interdite, "{op:#x}");
    }
}

#[test]
fn nvme_entree_sortie_lecture_seule_permise() {
    assert_eq!(classe_nvme(false, &sqe(0x02, 0)), Classe::SansEffet);
    assert_eq!(classe_nvme(false, &sqe(0x00, 0)), Classe::Ecriture, "flush");
    assert_eq!(classe_nvme(false, &sqe(0x01, 0)), Classe::Ecriture, "write");
    // Write Uncorrectable, Compare, Write Zeroes, DSM, Reservation, Copy.
    for op in [0x04, 0x05, 0x08, 0x09, 0x0D, 0x0E, 0x11, 0x15, 0x19, 0x7D, 0x80] {
        assert_eq!(classe_nvme(false, &sqe(op, 0)), Classe::Interdite, "{op:#x}");
    }
}

#[test]
fn nvme_une_ecriture_n_est_jamais_lue_comme_une_commande_admin_permise() {
    // La file d'entree-sortie prise pour la file admin ferait de 0x01
    // (Write) un `Create I/O SQ`. Le pilote deduit `admin` de l'identifiant
    // de la file ; ici on fixe ce que chaque lecture donnerait.
    assert_eq!(classe_nvme(true, &sqe(0x01, 0)), Classe::SansEffet);
    assert_eq!(classe_nvme(false, &sqe(0x01, 0)), Classe::Ecriture);
    assert!(!v(Support::Nvme, Identite::Autorisee, classe_nvme(false, &sqe(0x01, 0))).permis());
}

#[test]
fn scsi_lectures_permises_ecritures_et_le_reste_non() {
    for cdb in [&[0x00u8][..], &[0x03], &[0x12], &[0x1A], &[0x5A], &[0x23], &[0x25], &[0x28], &[0xA8], &[0x88], &[0x9E, 0x10]] {
        assert_eq!(classe_scsi(cdb), Classe::SansEffet, "{cdb:02x?}");
    }
    for op in [0x2A, 0xAA, 0x8A, 0x35, 0x91] {
        assert_eq!(classe_scsi(&[op]), Classe::Ecriture, "{op:#x}");
    }
    // FORMAT UNIT, UNMAP, WRITE SAME (10/16), WRITE AND VERIFY, WRITE BUFFER,
    // MODE SELECT, START STOP UNIT, ATA PASS-THROUGH (12/16), SECURITY
    // PROTOCOL OUT, SANITIZE, PREVENT ALLOW MEDIUM REMOVAL.
    for op in [0x04, 0x42, 0x41, 0x93, 0x2E, 0xAE, 0x8E, 0x3B, 0x15, 0x55, 0x1B, 0xA1, 0x85, 0xB5, 0x48, 0x1E] {
        assert_eq!(classe_scsi(&[op, 0, 0, 0, 0, 0]), Classe::Interdite, "{op:#x}");
    }
    // SERVICE ACTION IN autre que READ CAPACITY (16), CDB vide.
    assert_eq!(classe_scsi(&[0x9E, 0x11]), Classe::Interdite);
    assert_eq!(classe_scsi(&[0x9E]), Classe::Interdite);
    assert_eq!(classe_scsi(&[]), Classe::Interdite);
}

// --- Le verdict ------------------------------------------------------------

#[test]
fn image_standard_tout_est_permis() {
    for support in [Support::Ata, Support::Nvme, Support::Usb] {
        for classe in [Classe::SansEffet, Classe::Ecriture, Classe::Interdite] {
            assert!(verdict(false, support, Identite::Inconnue, true, classe).permis());
        }
    }
}

#[test]
fn disques_internes_jamais_ecrits_quelle_que_soit_l_identite() {
    for support in [Support::Ata, Support::Nvme] {
        for identite in [Identite::Inconnue, Identite::Etrangere, Identite::Autorisee] {
            assert_eq!(v(support, identite, Classe::Ecriture), Verdict::Refuse(Raison::DisqueInterne));
            assert_eq!(v(support, identite, Classe::Interdite), Verdict::Refuse(Raison::DisqueInterne));
            assert!(v(support, identite, Classe::SansEffet).permis(), "les lectures restent permises");
        }
    }
}

#[test]
fn usb_ecriture_seulement_sur_le_support_autorise_et_non_ambigu() {
    assert!(v(Support::Usb, Identite::Autorisee, Classe::Ecriture).permis());
    assert_eq!(v(Support::Usb, Identite::Etrangere, Classe::Ecriture), Verdict::Refuse(Raison::SupportNonAutorise));
    assert_eq!(v(Support::Usb, Identite::Inconnue, Classe::Ecriture), Verdict::Refuse(Raison::IdentiteIncertaine));
    assert_eq!(
        verdict(CLE, Support::Usb, Identite::Autorisee, true, Classe::Ecriture),
        Verdict::Refuse(Raison::IdentiteAmbigue)
    );
}

#[test]
fn usb_commandes_interdites_meme_sur_le_support_autorise() {
    for identite in [Identite::Inconnue, Identite::Etrangere, Identite::Autorisee] {
        assert_eq!(v(Support::Usb, identite, Classe::Interdite), Verdict::Refuse(Raison::CommandeInterdite));
        assert_eq!(v(Support::Usb, identite, classe_scsi(&[0x85; 16])), Verdict::Refuse(Raison::CommandeInterdite), "ATA PASS-THROUGH");
    }
}

// --- Le GUID grave a la construction ----------------------------------------

#[test]
fn guid_autorise_exige_32_chiffres_hexadecimaux_non_nuls() {
    let g = guid_autorise(Some("00112233445566778899AaBbCcDdEeFf")).unwrap();
    assert_eq!(g, [0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
    for faux in [
        None,
        Some(""),
        Some("00112233445566778899aabbccddeef"),
        Some("00112233445566778899aabbccddeeff0"),
        Some("00112233-4455-6677-8899-aabbccddeeff"),
        Some("0011223344556677889Gaabbccddeeff"),
        Some("00000000000000000000000000000000"),
        Some(" 0112233445566778899aabbccddeeff"),
    ] {
        assert_eq!(guid_autorise(faux), None, "{faux:?}");
    }
}

// --- L'en-tete GPT -----------------------------------------------------------

const GUID: [u8; 16] = [0xA5, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 0x5A];

/// Un en-tete GPT primaire minimal, somme comprise.
fn entete(guid: [u8; 16], mon_lba: u64) -> Vec<u8> {
    let mut b = vec![0u8; 512];
    b[0..8].copy_from_slice(b"EFI PART");
    b[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    b[12..16].copy_from_slice(&92u32.to_le_bytes());
    b[24..32].copy_from_slice(&mon_lba.to_le_bytes());
    b[56..72].copy_from_slice(&guid);
    let somme = crc32(&b[..92]);
    b[16..20].copy_from_slice(&somme.to_le_bytes());
    b
}

#[test]
fn crc32_valeur_de_reference() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn identite_autorisee_si_et_seulement_si_le_guid_correspond() {
    let b = entete(GUID, 1);
    assert_eq!(guid_disque(&b), Some(GUID));
    assert_eq!(identite(Some(&b), Some(GUID)), Identite::Autorisee);
    let mut autre = GUID;
    autre[15] ^= 1;
    assert_eq!(identite(Some(&b), Some(autre)), Identite::Etrangere);
    assert_eq!(identite(Some(&b), None), Identite::Etrangere, "noyau sans GUID : rien n'est autorise");
    assert_eq!(identite(None, Some(GUID)), Identite::Inconnue, "illisible");
}

#[test]
fn en_tete_corrompu_ou_deguise_n_autorise_rien() {
    let bon = entete(GUID, 1);
    // Un octet du GUID change SANS recalculer la somme : quelqu'un a copie le
    // GUID ailleurs, ou le bloc est abime.
    let mut b = bon.clone();
    b[60] ^= 0xFF;
    assert_eq!(identite(Some(&b), Some(GUID)), Identite::Inconnue);
    // Signature fausse.
    let mut b = bon.clone();
    b[0] = b'X';
    assert_eq!(identite(Some(&b), Some(GUID)), Identite::Inconnue);
    // L'en-tete de SECOURS (MyLBA != 1) presente en LBA 1.
    assert_eq!(identite(Some(&entete(GUID, 999)), Some(GUID)), Identite::Inconnue);
    // Taille annoncee absurde.
    let mut b = bon.clone();
    b[12..16].copy_from_slice(&4096u32.to_le_bytes());
    assert_eq!(identite(Some(&b), Some(GUID)), Identite::Inconnue);
    let mut b = bon.clone();
    b[12..16].copy_from_slice(&91u32.to_le_bytes());
    assert_eq!(identite(Some(&b), Some(GUID)), Identite::Inconnue);
    // Bloc tronque.
    assert_eq!(identite(Some(&bon[..91]), Some(GUID)), Identite::Inconnue);
    assert_eq!(identite(Some(&[]), Some(GUID)), Identite::Inconnue);
}

#[test]
fn table_gpt_ecrite_par_un_outil_independant() {
    // `tools/ci/fabrique-disque-gpt.py` (lance par run_host_tests.sh) ne
    // partage pas une ligne avec le noyau. Son GUID de disque, CAFEBABE-DEAD-
    // BEEF-0102-030405060708, est ecrit en ordre MIXTE : c'est ce qu'il faut
    // retrouver octet pour octet.
    let Ok(chemin) = std::env::var("BO_DISQUE_GPT") else {
        eprintln!("BO_DISQUE_GPT absent : test de la table independante non execute");
        return;
    };
    let disque = std::fs::read(chemin).expect("image GPT");
    let attendu = [0xBE, 0xBA, 0xFE, 0xCA, 0xAD, 0xDE, 0xEF, 0xBE, 1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(guid_disque(&disque[512..1024]), Some(attendu));
    assert_eq!(identite(Some(&disque[512..1024]), Some(attendu)), Identite::Autorisee);
}

// --- Revue #299 : un support est (controleur, emplacement) -------------------

#[test]
fn meme_emplacement_sur_deux_controleurs_est_ambigu() {
    // Avant le correctif, seuls les `slot_id` etaient comptes : deux cles
    // portant le GUID sur deux controleurs xHCI, chacune en emplacement 1,
    // passaient pour un seul support et les ecritures restaient permises.
    let mut r = SupportsAutorises::neuf();
    assert!(!r.note(0xfebf_0000, 1));
    assert!(r.note(0xfebe_0000, 1), "meme slot, autre controleur : deux supports");
}

#[test]
fn le_meme_support_sonde_deux_fois_n_est_pas_ambigu() {
    // Boite noire puis pilote de volume : meme controleur, meme emplacement.
    let mut r = SupportsAutorises::neuf();
    assert!(!r.note(0xfebf_0000, 3));
    assert!(!r.note(0xfebf_0000, 3));
    assert!(!r.ambigu());
    assert!(r.note(0xfebf_0000, 4), "autre emplacement, meme controleur : deux supports");
}

#[test]
fn registre_plein_est_ambigu() {
    let mut r = SupportsAutorises::neuf();
    for k in 0..SUPPORTS_AUTORISES_MAX as u8 {
        r.note(0x1000, k);
    }
    assert!(r.ambigu());
    let mut r = SupportsAutorises::neuf();
    r.note(0x1000, 0);
    // Un seul support, puis d'autres que le registre ne peut plus retenir :
    // jamais d'oubli silencieux.
    for k in 1..=SUPPORTS_AUTORISES_MAX as u8 {
        assert!(r.note(0x2000 + k as u64, k));
    }
    assert!(r.ambigu());
}

// --- BOUCHAUD_DISQUE_DEMARRAGE_V1 : l'image installee (profil ssd) -----------

const G_DEMARRAGE: [u8; 16] = [0xB0, 0xDC, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0x77];
const G_AUTRE: [u8; 16] = [0xEE; 16];

/// Un disque de demarrage NVMe : META 4096..6143, SYS-A 6144..9999,
/// STATE 20000..29999 (ESP 2048..4095 et RECOVERY 10000..19999 absentes : en
/// lecture seule).
fn demarrage(support: Support) -> DisqueDemarrage {
    let mut d = DisqueDemarrage::neuf(support, G_DEMARRAGE);
    assert!(d.ajoute(4096, 6143));
    assert!(d.ajoute(6144, 9999));
    assert!(d.ajoute(20000, 29999));
    d
}

fn ecriture_nvme(lba: u64, n: u64) -> [u32; 16] {
    let mut m = [0u32; 16];
    m[0] = 0x01;
    m[10] = lba as u32;
    m[11] = (lba >> 32) as u32;
    m[12] = (n - 1) as u32;
    m
}

fn vd(support: Support, identite: Identite, classe: Classe, portee: Portee, d: Option<&DisqueDemarrage>) -> Verdict {
    verdict_demarrage(support, identite, false, classe, portee, d, None)
}

#[test]
fn demarrage_portee_nvme_et_scsi_decodees() {
    assert_eq!(portee_nvme(false, &ecriture_nvme(0x1_0000_0002, 8)), Portee::Blocs { lba: 0x1_0000_0002, n: 8 });
    assert_eq!(portee_nvme(false, &sqe(0x00, 0)), Portee::Vidange);
    assert_eq!(portee_nvme(false, &sqe(0x08, 0)), Portee::Inconnue, "Write Zeroes");
    assert_eq!(portee_nvme(true, &sqe(0x01, 0)), Portee::Inconnue, "file admin");
    let mut w10 = [0u8; 10];
    w10[0] = 0x2A;
    w10[2..6].copy_from_slice(&0x0102_0304u32.to_be_bytes());
    w10[7..9].copy_from_slice(&16u16.to_be_bytes());
    assert_eq!(portee_scsi(&w10), Portee::Blocs { lba: 0x0102_0304, n: 16 });
    let mut w16 = [0u8; 16];
    w16[0] = 0x8A;
    w16[2..10].copy_from_slice(&0x1_0000_0000u64.to_be_bytes());
    w16[10..14].copy_from_slice(&1u32.to_be_bytes());
    assert_eq!(portee_scsi(&w16), Portee::Blocs { lba: 0x1_0000_0000, n: 1 });
    w10[7..9].copy_from_slice(&0u16.to_be_bytes());
    assert_eq!(portee_scsi(&w10), Portee::Inconnue, "longueur nulle");
    assert_eq!(portee_scsi(&[0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Portee::Vidange);
    assert_eq!(portee_scsi(&[0x2A, 0, 0]), Portee::Inconnue, "CDB tronque");
}

#[test]
fn demarrage_inconnu_rien_n_est_ecrit() {
    for support in [Support::Ata, Support::Nvme, Support::Usb] {
        assert_eq!(
            vd(support, Identite::Inconnue, Classe::Ecriture, Portee::Blocs { lba: 5000, n: 1 }, None),
            Verdict::Refuse(Raison::DisqueDemarrageInconnu)
        );
        assert!(vd(support, Identite::Inconnue, Classe::SansEffet, Portee::Inconnue, None).permis());
    }
}

#[test]
fn demarrage_nvme_ecrit_seulement_dans_ses_partitions_bouchaud() {
    let d = demarrage(Support::Nvme);
    let v = |lba, n| vd(Support::Nvme, Identite::Inconnue, Classe::Ecriture, Portee::Blocs { lba, n }, Some(&d));
    assert!(v(4096, 1).permis(), "META");
    assert!(v(6144, 3856).permis(), "SYS-A entiere");
    assert!(v(29999, 1).permis(), "dernier bloc de STATE");
    assert_eq!(v(2048, 1), Verdict::Refuse(Raison::HorsPartitionBouchaud), "ESP");
    assert_eq!(v(12000, 8), Verdict::Refuse(Raison::HorsPartitionBouchaud), "RECOVERY");
    assert_eq!(v(1, 1), Verdict::Refuse(Raison::HorsPartitionBouchaud), "en-tete GPT");
    assert_eq!(v(30000, 1), Verdict::Refuse(Raison::HorsPartitionBouchaud), "apres STATE");
    assert_eq!(v(9999, 2), Verdict::Refuse(Raison::HorsPartitionBouchaud), "a cheval sur SYS-A et le vide");
    assert_eq!(v(6143, 2), Verdict::Refuse(Raison::HorsPartitionBouchaud), "a cheval sur META et SYS-A");
    assert_eq!(v(u64::MAX, 2), Verdict::Refuse(Raison::HorsPartitionBouchaud), "debordement");
    assert!(vd(Support::Nvme, Identite::Inconnue, Classe::Ecriture, Portee::Vidange, Some(&d)).permis());
    assert_eq!(
        vd(Support::Nvme, Identite::Inconnue, Classe::Interdite, Portee::Blocs { lba: 4096, n: 1 }, Some(&d)),
        Verdict::Refuse(Raison::CommandeInterdite),
        "TRIM, Format... jamais"
    );
}

#[test]
fn demarrage_nvme_les_autres_disques_restent_en_lecture_seule() {
    let d = demarrage(Support::Nvme);
    let p = Portee::Blocs { lba: 4096, n: 1 };
    assert_eq!(vd(Support::Ata, Identite::Inconnue, Classe::Ecriture, p, Some(&d)), Verdict::Refuse(Raison::HorsDisqueDemarrage));
    for identite in [Identite::Inconnue, Identite::Etrangere, Identite::Autorisee, Identite::Disque(G_DEMARRAGE), Identite::Disque(G_AUTRE)] {
        assert_eq!(vd(Support::Usb, identite, Classe::Ecriture, p, Some(&d)), Verdict::Refuse(Raison::HorsDisqueDemarrage));
    }
}

#[test]
fn demarrage_usb_seul_le_support_au_bon_guid_non_ambigu() {
    let d = demarrage(Support::Usb);
    let p = Portee::Blocs { lba: 20000, n: 64 };
    assert!(vd(Support::Usb, Identite::Disque(G_DEMARRAGE), Classe::Ecriture, p, Some(&d)).permis());
    assert_eq!(vd(Support::Usb, Identite::Disque(G_AUTRE), Classe::Ecriture, p, Some(&d)), Verdict::Refuse(Raison::HorsDisqueDemarrage));
    assert_eq!(vd(Support::Usb, Identite::Inconnue, Classe::Ecriture, p, Some(&d)), Verdict::Refuse(Raison::IdentiteIncertaine));
    assert_eq!(
        verdict_demarrage(Support::Usb, Identite::Disque(G_DEMARRAGE), true, Classe::Ecriture, p, Some(&d), None),
        Verdict::Refuse(Raison::IdentiteAmbigue)
    );
    assert_eq!(
        verdict_demarrage(Support::Usb, Identite::Disque(G_DEMARRAGE), true, Classe::Ecriture, Portee::Vidange, Some(&d), None),
        Verdict::Refuse(Raison::IdentiteAmbigue),
        "meme une vidange, si deux supports portent le GUID"
    );
    assert_eq!(
        vd(Support::Nvme, Identite::Inconnue, Classe::Ecriture, Portee::Blocs { lba: 20000, n: 1 }, Some(&d)),
        Verdict::Refuse(Raison::HorsDisqueDemarrage),
        "demarre sur cle : le NVMe est en lecture seule"
    );
}

#[test]
fn demarrage_vidange_usb_permise_avant_identification_sans_donnees() {
    // La sonde de montage precede l'identification ; elle ne porte aucune donnee.
    assert!(vd(Support::Usb, Identite::Disque(G_AUTRE), Classe::Ecriture, Portee::Vidange, None).permis());
    assert_eq!(
        vd(Support::Usb, Identite::Inconnue, Classe::Ecriture, Portee::Vidange, None),
        Verdict::Refuse(Raison::DisqueDemarrageInconnu)
    );
    assert_eq!(
        vd(Support::Nvme, Identite::Inconnue, Classe::Ecriture, Portee::Vidange, None),
        Verdict::Refuse(Raison::DisqueDemarrageInconnu)
    );
    assert_eq!(
        vd(Support::Usb, Identite::Disque(G_AUTRE), Classe::Ecriture, Portee::Blocs { lba: 0, n: 1 }, None),
        Verdict::Refuse(Raison::DisqueDemarrageInconnu)
    );
}

#[test]
fn demarrage_cible_armee_nvme_entier_jamais_le_disque_de_demarrage() {
    let cle = demarrage(Support::Usb);
    let c = CibleInstallation { blocs: 1000 };
    let v = |p, d: Option<&DisqueDemarrage>| verdict_demarrage(Support::Nvme, Identite::Inconnue, false, Classe::Ecriture, p, d, Some(&c));
    assert!(v(Portee::Blocs { lba: 0, n: 1 }, Some(&cle)).permis(), "MBR protecteur");
    assert!(v(Portee::Blocs { lba: 999, n: 1 }, Some(&cle)).permis(), "en-tete de secours");
    assert!(v(Portee::Vidange, Some(&cle)).permis());
    assert_eq!(v(Portee::Blocs { lba: 999, n: 2 }, Some(&cle)), Verdict::Refuse(Raison::HorsPartitionBouchaud), "au-dela du disque");
    assert_eq!(
        verdict_demarrage(Support::Nvme, Identite::Inconnue, false, Classe::Interdite, Portee::Blocs { lba: 0, n: 1 }, Some(&cle), Some(&c)),
        Verdict::Refuse(Raison::CommandeInterdite),
        "meme armee, ni TRIM ni Format"
    );
    // Demarre sur le NVMe : l'armement ne l'ouvre pas en entier.
    let nvme = demarrage(Support::Nvme);
    assert_eq!(v(Portee::Blocs { lba: 0, n: 1 }, Some(&nvme)), Verdict::Refuse(Raison::HorsPartitionBouchaud));
    // L'armement ne vaut que pour le NVMe.
    assert_eq!(
        verdict_demarrage(Support::Ata, Identite::Inconnue, false, Classe::Ecriture, Portee::Blocs { lba: 0, n: 1 }, Some(&cle), Some(&c)),
        Verdict::Refuse(Raison::HorsDisqueDemarrage)
    );
}

#[test]
fn demarrage_plages_bornees() {
    let mut d = DisqueDemarrage::neuf(Support::Nvme, G_DEMARRAGE);
    assert!(!d.ajoute(10, 9), "plage inversee");
    for i in 0..PLAGES_MAX as u64 {
        assert!(d.ajoute(i * 10, i * 10 + 9));
    }
    assert!(!d.ajoute(1000, 1001), "au-dela de PLAGES_MAX");
    assert!(!d.couvre(0, 0), "zero bloc");
}

#[test]
fn demarrage_identite_gpt_et_ambiguite() {
    assert_eq!(identite_gpt(Some(&entete(G_DEMARRAGE, 1))), Identite::Disque(G_DEMARRAGE));
    assert_eq!(identite_gpt(Some(&entete(G_DEMARRAGE, 2))), Identite::Inconnue, "pas l'en-tete primaire");
    assert_eq!(identite_gpt(None), Identite::Inconnue);
    // Le lab ne produit jamais Disque, et ne l'autorise jamais.
    assert_eq!(v(Support::Usb, Identite::Disque(G_DEMARRAGE), Classe::Ecriture), Verdict::Refuse(Raison::SupportNonAutorise));
    let mut s = SupportsVus::neuf();
    s.note(0xA, 1, G_DEMARRAGE);
    s.note(0xA, 1, G_DEMARRAGE);
    s.note(0xA, 2, G_AUTRE);
    assert!(!s.ambigu(&G_DEMARRAGE), "le meme support sonde deux fois");
    s.note(0xB, 1, G_DEMARRAGE);
    assert!(s.ambigu(&G_DEMARRAGE), "meme emplacement, autre controleur");
    assert!(!s.ambigu(&G_AUTRE));
    let mut plein = SupportsVus::neuf();
    for i in 0..=SUPPORTS_AUTORISES_MAX as u8 {
        plein.note(1, i, G_AUTRE);
    }
    assert!(plein.ambigu(&G_DEMARRAGE), "registre plein");
}
