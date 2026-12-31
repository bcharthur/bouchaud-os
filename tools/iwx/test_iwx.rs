//! Banc hote du pilote iwx (AX200) : analyse du firmware contre le VRAI fichier
//! et machines a etats contre un NIC simule.
//!     BO_FW_IWX=/chemin/iwlwifi-cc-a0-77.ucode rustc --edition 2021 --test -o /tmp/iwx tools/iwx/test_iwx.rs && BO_FW_IWX=... /tmp/iwx
#[path = "../../src/drivers/network/iwx/fw.rs"]
mod fw;
#[path = "../../src/drivers/network/iwx/regs.rs"]
mod regs;
#[path = "../../src/drivers/network/iwx/hw.rs"]
mod hw;
#[path = "../../src/drivers/network/iwx/carte.rs"]
mod carte;
#[path = "../../src/drivers/network/iwx/ctxt.rs"]
mod ctxt;
#[path = "../../src/drivers/network/iwx/cmd.rs"]
mod cmd;
#[path = "../../userland/services/wifid/src/proto.rs"]
mod proto;
#[path = "../../userland/services/wifid/src/nvm.rs"]
mod nvm;
#[path = "../../userland/services/wifid/src/scan.rs"]
mod scan;
#[path = "../../userland/services/wifid/src/assoc.rs"]
mod assoc;
#[path = "../../src/drivers/network/iwx/tx.rs"]
mod tx;
#[path = "../../userland/services/wifid/src/connexion.rs"]
mod connexion;
#[path = "eapol_stub.rs"]
mod eapol;
#[path = "../../userland/services/wifid/src/moteur.rs"]
mod moteur;
#[path = "../../userland/services/wifid/src/protocole.rs"]
mod protocole;
#[path = "../../src/drivers/network/iwx/anneaux.rs"]
mod anneaux;
use anneaux::{Anneaux, Evenement};
use fw::*;
use hw::*;
use regs::*;
use std::collections::HashMap;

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
    // Les trois proprietes qui fixent le format des commandes de connexion.
    assert!(!fw.capa_active(12), "pas de DQA_SUPPORT : DQA_ENABLE plante le firmware (physique, 2026-12-10)");
    assert!(fw.capa_active(48), "ULTRA_HB_CHANNELS : PHY_CONTEXT de 32 octets");
    assert!(!fw.capa_active(40), "pas de CDB : lmac_id = 0");
    assert_eq!(fw.version_commande(5, 8, 0), 2, "RLC_CONFIG v2 : chaines hors de PHY_CONTEXT");
    assert_eq!(fw.version_commande(1, 8, 0), 4, "PHY_CONTEXT v4");
}

// ─── NIC simule ───────────────────────────────────────────────────────────

#[derive(Default)]
struct Simule {
    reg: HashMap<u32, u32>,
    prph: HashMap<u32, u32>,
    raddr: u32,
    waddr: u32,
    horloge_us: u64,
    // Comportements
    jamais_pret: bool,
    pas_d_horloge: bool,
    pas_d_acces: bool,
    protege_wfpm: bool,
    pas_d_alive: bool,
    erreur_fw: bool,
    ecritures: Vec<(u32, u32)>,
    mem_lecture: std::collections::VecDeque<u32>,
    mac_demandee: bool,
}

impl Bus for Simule {
    fn lit32(&mut self, o: u32) -> u32 {
        let v = *self.reg.get(&o).unwrap_or(&0);
        match o {
            CSR_HW_IF_CONFIG_REG if !self.jamais_pret && v & CSR_HW_IF_CONFIG_REG_BIT_NIC_READY != 0 => v,
            CSR_HW_IF_CONFIG_REG => v & !CSR_HW_IF_CONFIG_REG_BIT_NIC_READY,
            CSR_GP_CNTRL => {
                // Bit 0 : horloge MAC prete (apres INIT_DONE). Bit GOING_TO_SLEEP :
                // le MAC dort et refuse l'acces tant qu'on le laisse dormir.
                let mut r = v & !CSR_GP_CNTRL_REG_FLAG_GOING_TO_SLEEP;
                if !self.pas_d_horloge && v & CSR_GP_CNTRL_REG_FLAG_INIT_DONE != 0 {
                    r |= CSR_GP_CNTRL_REG_FLAG_MAC_CLOCK_READY;
                } else {
                    r &= !CSR_GP_CNTRL_REG_FLAG_MAC_CLOCK_READY;
                }
                if self.pas_d_acces && v & CSR_GP_CNTRL_REG_FLAG_MAC_ACCESS_REQ != 0 {
                    r |= CSR_GP_CNTRL_REG_FLAG_GOING_TO_SLEEP;
                }
                r
            }
            HBUS_TARG_PRPH_RDAT => *self.prph.get(&(self.raddr & 0x000f_ffff)).unwrap_or(&0),
            HBUS_TARG_MEM_RDAT => self.mem_lecture.pop_front().unwrap_or(0),
            _ => v,
        }
    }
    fn ecrit32(&mut self, o: u32, v: u32) {
        self.ecritures.push((o, v));
        match o {
            HBUS_TARG_PRPH_RADDR => self.raddr = v,
            HBUS_TARG_PRPH_WADDR => self.waddr = v,
            HBUS_TARG_PRPH_WDAT => {
                let a = self.waddr & 0x000f_ffff;
                self.prph.insert(a, v);
                if a == UREG_CPU_INIT_RUN & 0x000f_ffff && v == 1 {
                    // Comme le vrai AX200 : MSI-X par defaut, les causes n'apparaissent
                    // dans CSR_INT qu'apres la bascule en MSI par UREG_CHICK.
                    let msi = self.prph.get(&(UREG_CHICK & 0x000f_ffff)) == Some(&UREG_CHICK_MSI_ENABLE);
                    let bit = if !msi { 0 } else if self.erreur_fw { CSR_INT_BIT_SW_ERR } else if self.pas_d_alive { 0 } else { CSR_INT_BIT_ALIVE };
                    *self.reg.entry(CSR_INT).or_insert(0) |= bit;
                }
            }
            CSR_INT => { // ecriture = acquittement (bits a 1 effaces)
                let e = self.reg.entry(CSR_INT).or_insert(0);
                *e &= !v;
            }
            _ => { self.reg.insert(o, v); }
        }
    }
    fn ecrit8(&mut self, o: u32, v: u8) { self.reg.insert(o, v as u32); }
    fn attend_us(&mut self, us: u32) { self.horloge_us += us as u64; }
}

fn nic(s: Simule) -> Nic<Simule> { Nic::new(s) }

#[test]
fn le_demarrage_nominal_atteint_alive_et_lance_le_firmware() {
    let mut n = nic(Simule::default());
    n.bus.reg.insert(CSR_HW_REV, 0x340);
    n.demarre().expect("demarrage");
    assert_eq!(n.hw_rev, 0x340);
    n.nic_init().expect("nic_init");
    n.lance_firmware(0x1_2345_6000).expect("lancement");
    assert_eq!(n.bus.reg[&CSR_CTXT_INFO_BA], 0x2345_6000);
    assert_eq!(n.bus.reg[&(CSR_CTXT_INFO_BA + 4)], 1);
    n.attend_alive(1_000_000).expect("alive");
    assert_eq!(n.verrous(), 0, "le verrou est rendu");
    // L'ordre compte : LTR, puis CPU_INIT_RUN.
    let ordre: Vec<u32> = n.bus.ecritures.iter().map(|e| e.0).collect();
    let i_ltr = ordre.iter().position(|&o| o == CSR_LTR_LONG_VAL_AD).unwrap();
    let i_run = ordre.iter().rposition(|&o| o == HBUS_TARG_PRPH_WDAT).unwrap();
    assert!(i_ltr < i_run);
    assert_eq!(n.bus.prph[&(UREG_CPU_INIT_RUN & 0x000f_ffff)], 1);
}

#[test]
fn une_carte_qui_ne_devient_pas_prete_donne_une_erreur_apres_les_delais_de_la_norme() {
    let mut n = nic(Simule { jamais_pret: true, ..Default::default() });
    assert_eq!(n.demarre(), Err(ErreurHw::CartePasPrete));
    assert!(n.bus.horloge_us > 400_000, "150 ms de sondage puis 9 pauses de 25 ms : {}", n.bus.horloge_us);
}

#[test]
fn horloge_mac_et_acces_nic_absents_sont_des_erreurs_distinctes() {
    let mut n = nic(Simule { pas_d_horloge: true, ..Default::default() });
    assert_eq!(n.demarre(), Err(ErreurHw::HorlogeMac));
    let mut n = nic(Simule { pas_d_acces: true, ..Default::default() });
    n.demarre().unwrap();
    assert_eq!(n.nic_lock(), Err(ErreurHw::AccesNic));
    assert_eq!(n.verrous(), 0);
    assert_eq!(n.ecrit_prph(0x100, 1), Err(ErreurHw::AccesNic), "pas d'ecriture sans verrou");
}

#[test]
fn le_verrou_est_compte_et_rendu_a_la_derniere_liberation() {
    let mut n = nic(Simule::default());
    n.demarre().unwrap();
    n.nic_lock().unwrap(); n.nic_lock().unwrap();
    assert_eq!(n.verrous(), 2);
    n.nic_unlock();
    assert_ne!(n.bus.reg[&CSR_GP_CNTRL] & CSR_GP_CNTRL_REG_FLAG_MAC_ACCESS_REQ, 0, "encore tenu");
    n.nic_unlock();
    assert_eq!(n.bus.reg[&CSR_GP_CNTRL] & CSR_GP_CNTRL_REG_FLAG_MAC_ACCESS_REQ, 0);
}

#[test]
fn le_bit_de_persistance_est_efface_sauf_si_le_wfpm_est_protege() {
    let mut s = Simule::default();
    s.prph.insert(HPM_DEBUG & 0x000f_ffff, PERSISTENCE_BIT | 0x10);
    let mut n = nic(s);
    n.demarre().unwrap();
    assert_eq!(n.bus.prph[&(HPM_DEBUG & 0x000f_ffff)], 0x10);
    let mut s = Simule::default();
    s.prph.insert(HPM_DEBUG & 0x000f_ffff, PERSISTENCE_BIT);
    s.prph.insert(PREG_PRPH_WPROT_22000 & 0x000f_ffff, PREG_WFPM_ACCESS);
    assert_eq!(nic(s).demarre(), Err(ErreurHw::Persistance));
}

#[test]
fn les_defaillances_du_firmware_sont_rapportees() {
    for (s, attendu) in [
        (Simule { pas_d_alive: true, ..Default::default() }, ErreurHw::PasDAlive),
        (Simule { erreur_fw: true, ..Default::default() }, ErreurHw::ErreurFirmware { csr_int: CSR_INT_BIT_SW_ERR }),
    ] {
        let mut n = nic(s);
        n.demarre().unwrap(); n.nic_init().unwrap(); n.lance_firmware(0x1000).unwrap();
        assert_eq!(n.attend_alive(3000), Err(attendu));
    }
}

#[test]
fn l_ecriture_memoire_incremente_l_adresse_et_prend_le_verrou() {
    let mut n = nic(Simule::default());
    n.demarre().unwrap();
    n.ecrit_mem(0x4000, &[1, 2, 3]).unwrap();
    let wd: Vec<u32> = n.bus.ecritures.iter().filter(|e| e.0 == HBUS_TARG_MEM_WDAT).map(|e| e.1).collect();
    assert_eq!(wd, vec![1, 2, 3]);
    assert_eq!(n.verrous(), 0);
}

// ─── Context info ─────────────────────────────────────────────────────────

#[test]
fn la_taille_du_context_info_est_celle_de_la_structure_c() {
    // sizeof(struct iwx_context_info) = 1792 : en-tete 24, rbd 24, hcmd 16, reserved1 16, dump/edbg/pnvm 48, reserved2 64, dram 1536, reserved3 64.
    assert_eq!(ctxt::TAILLE, 1792);
}

#[test]
fn le_context_info_place_chaque_champ_au_bon_decalage() {
    let a = ctxt::Adresses {
        hw_rev: 0x1234_0340, rx_libres: 0x1111_0000_0000, rx_utilises: 0x2222_0000_0000, rx_etat: 0x3333_0000_0000,
        file_commandes: 0x4444_0000_0000, lmac: &[0xA1, 0xA2], umac: &[0xB1], paging: &[0xC1, 0xC2, 0xC3],
    };
    let b = ctxt::construit(&a).unwrap();
    let u16at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let u32at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let u64at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    assert_eq!(u16at(0), 0x0340, "mac_id = 16 bits bas de HW_REV");
    assert_eq!(u16at(4) as usize, 1792 / 4, "taille en mots de 32 bits");
    let attendu = CTXT_INFO_TFD_FORMAT_LONG | (9 << CTXT_INFO_RB_CB_SIZE_POS) | (CTXT_INFO_RB_SIZE_4K << CTXT_INFO_RB_SIZE_POS);
    assert_eq!(u32at(8), attendu, "RX 512 entrees => exposant 9");
    assert_eq!((u64at(24), u64at(32), u64at(40)), (0x1111_0000_0000, 0x2222_0000_0000, 0x3333_0000_0000));
    assert_eq!(u64at(48), 0x4444_0000_0000);
    assert_eq!(b[56], 5, "256 entrees de commande => 8 - 3");
    let dram = 8 + 8 + 8 + 24 + 16 + 16 + 16 + 16 + 16 + 64;
    assert_eq!(u64at(dram), 0xB1, "umac_img[0]");
    assert_eq!(u64at(dram + 64 * 8), 0xA1, "lmac_img[0]");
    assert_eq!(u64at(dram + 64 * 8 + 8), 0xA2);
    assert_eq!(u64at(dram + 2 * 64 * 8 + 16), 0xC3, "virtual_img[2]");
}

#[test]
fn le_decoupage_suit_les_separateurs_et_le_vrai_firmware_donne_trois_groupes() {
    let s = |a| Section { adresse: a, debut: 0, longueur: 4 };
    let d = ctxt::decoupe(&[s(1), s(2), s(ctxt::SEPARATEUR_CPU1_CPU2), s(3), s(ctxt::SEPARATEUR_PAGING), s(4), s(5)]);
    assert_eq!((d.lmac.len(), d.umac.len(), d.paging.len()), (2, 1, 2));
    assert!(ctxt::construit(&ctxt::Adresses { hw_rev: 0, rx_libres: 0, rx_utilises: 0, rx_etat: 0, file_commandes: 0,
        lmac: &[0; 65], umac: &[], paging: &[] }).is_err());
    let Some(d) = charge_fw() else { return };
    let fw = Firmware::analyse(d).unwrap();
    let dec = ctxt::sections_regulieres(&fw);
    println!("lmac {} umac {} paging {}", dec.lmac.len(), dec.umac.len(), dec.paging.len());
    assert!(!dec.lmac.is_empty() && !dec.umac.is_empty());
    assert_eq!(dec.lmac.len() + dec.umac.len() + dec.paging.len() + 2, fw.sections[0].len(), "deux separateurs exactement");
}

// ─── File de commandes et paquets recus ───────────────────────────────────

fn file() -> cmd::FileCmd {
    cmd::FileCmd::new(cmd::Dma { tfd_phys: 0x10_0000, emplacements_phys: 0x20_0000, grand_phys: 0x30_0000 })
}

fn u16at(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
fn u64at(b: &[u8], o: usize) -> u64 { u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) }

#[test]
fn une_petite_commande_tient_en_un_tb_et_l_en_tete_est_celui_du_firmware() {
    let mut f = file();
    let wr = f.envoie(&cmd::Commande { groupe: 2, opcode: 0x11, version: 3, charge: &[0xAA, 0xBB] }).unwrap();
    assert_eq!(wr, 1, "file 0, index suivant");
    let e = &f.emplacements[..10];
    assert_eq!(&e[..4], &[0x11, 2, 0, 0], "opcode, groupe, idx, qid");
    assert_eq!(u16at(e, 4), 2, "longueur de charge");
    assert_eq!((e[7], e[8], e[9]), (3, 0xAA, 0xBB), "version puis charge");
    let t = &f.tfd[..256];
    assert_eq!(u16at(t, 0), 1, "un seul TB");
    assert_eq!(u16at(t, 2), 10, "8 + 2 octets");
    assert_eq!(u64at(t, 4), 0x20_0000);
}

#[test]
fn une_commande_de_plus_de_20_octets_part_en_deux_tb() {
    let mut f = file();
    f.envoie(&cmd::Commande { groupe: 1, opcode: 5, version: 0, charge: &[7u8; 40] }).unwrap();
    let t = &f.tfd[..256];
    assert_eq!(u16at(t, 0), 2);
    assert_eq!((u16at(t, 2), u16at(t, 12)), (20, 28), "20 puis 48 - 20");
    assert_eq!(u64at(t, 14), 0x20_0000 + 20, "le second TB reprend 20 octets plus loin");
}

#[test]
fn le_groupe_zero_part_dans_long_group_et_s_en_souvient() {
    let mut f = file();
    f.envoie(&cmd::Commande { groupe: 0, opcode: 0x6a, version: 0, charge: &[] }).unwrap();
    assert_eq!(f.emplacements[1], cmd::GROUPE_LONG);
    assert!(f.etait_etroite(0));
    f.envoie(&cmd::Commande { groupe: 3, opcode: 1, version: 0, charge: &[] }).unwrap();
    assert!(!f.etait_etroite(1));
}

#[test]
fn une_grosse_charge_passe_par_le_tampon_grand_et_au_dela_c_est_refuse() {
    let mut f = file();
    f.envoie(&cmd::Commande { groupe: 4, opcode: 9, version: 0, charge: &[1u8; 1500] }).unwrap();
    assert_eq!(u64at(&f.tfd[..256], 4), 0x30_0000, "tampon grand");
    assert_eq!(&f.grand[8..12], &[1, 1, 1, 1]);
    assert_eq!(f.envoie(&cmd::Commande { groupe: 4, opcode: 9, version: 0, charge: &vec![0u8; cmd::CHARGE_MAX + 1] }),
        Err(cmd::ErreurCmd::TropGrosse));
}

#[test]
fn la_file_tourne_se_remplit_et_se_libere_dans_l_ordre() {
    let mut f = file();
    let mut dernier = 0;
    for i in 0..(cmd::NB_TFD - 1) {
        dernier = f.envoie(&cmd::Commande { groupe: 1, opcode: i as u8, version: 0, charge: &[] }).unwrap();
    }
    assert_eq!(dernier, (cmd::NB_TFD - 1) as u32);
    assert_eq!(f.envoie(&cmd::Commande { groupe: 1, opcode: 0, version: 0, charge: &[] }), Err(cmd::ErreurCmd::FilePleine));
    assert_eq!(f.termine(0, 1), Err(cmd::ErreurCmd::ReponseInattendue), "pas dans l'ordre");
    assert_eq!(f.termine(5, 0), Err(cmd::ErreurCmd::ReponseInattendue), "autre file");
    f.termine(0, 0).unwrap();
    // Un emplacement libre : l'ecriture suivante reprend a l'indice 255 puis tourne a 0.
    assert_eq!(f.envoie(&cmd::Commande { groupe: 1, opcode: 1, version: 0, charge: &[] }).unwrap(), 0, "tour complet de l'anneau");
    assert_eq!(f.en_file, cmd::NB_TFD - 1);
}

#[test]
fn le_decodage_des_paquets_distingue_reponses_notifications_et_troncatures() {
    // len_n_flags = 8 octets apres le premier mot (code, groupe, idx, qid + 4 de charge).
    let mut p = vec![8, 0, 0, 0, 0x6a, 1, 7, 0, 9, 9, 9, 9];
    let r = cmd::decode_paquet(&p).unwrap();
    assert_eq!((r.code, r.idx, r.qid, r.est_reponse, r.charge), (0x016a, 7, 0, true, &[9u8, 9, 9, 9][..]));
    p[7] = 0x80; // bit 7 : notification
    let n = cmd::decode_paquet(&p).unwrap();
    assert!(!n.est_reponse && n.qid == 0);
    assert!(cmd::decode_paquet(&p[..6]).is_none());
    p[0] = 40; // annonce plus que le tampon
    assert!(cmd::decode_paquet(&p).is_none());
    assert!(cmd::decode_paquet(&[2, 0, 0, 0, 0, 0, 0, 0]).is_none(), "trop court pour un en-tete");
}

// ─── Sequence d'initialisation ────────────────────────────────────────────

#[test]
fn les_commandes_d_initialisation_sont_encodees_comme_le_firmware_les_attend() {
    let c = proto::init_extended_cfg();
    assert_eq!((c.groupe, c.opcode, c.charge.as_slice()), (SYSTEM_GROUP as u8, 3, &[2u8, 0, 0, 0][..]));
    let c = proto::nvm_access_complete();
    assert_eq!((c.groupe, c.opcode, c.charge.len()), (REGULATORY_AND_NVM_GROUP as u8, NVM_ACCESS_COMPLETE as u8, 4));
    assert_eq!(proto::tx_ant_cfg(3).charge, [3, 0, 0, 0]);
    let c = proto::dqa_enable();
    assert_eq!((c.groupe, c.opcode, c.charge.as_slice()), (DATA_PATH_GROUP as u8, 0, &[0u8; 4][..]));
}

#[test]
fn alive_se_decode_et_distingue_succes_et_erreur() {
    let mut p = vec![0xfe, 0xca, 1, 0];
    p.extend_from_slice(&[0u8; 16]);
    p.extend_from_slice(&0x00a0_1234u32.to_le_bytes());
    let a = proto::decode_alive(&p).unwrap();
    assert!(a.ok);
    assert_eq!((a.flags, a.table_erreurs_lmac), (1, Some(0x00a0_1234 & !0xC000_0000)));
    p[0] = 0xad; p[1] = 0xde;
    assert!(!proto::decode_alive(&p).unwrap().ok);
    assert!(proto::decode_alive(&[1, 2]).is_none());
}

#[test]
fn la_sequence_de_mise_en_route_enchaine_alive_init_complete_et_configuration() {
    let alive = proto::Alive { ok: true, flags: 0, table_erreurs_lmac: None };
    let mut s = proto::Sequence::new(false);
    assert_eq!(s.init_complete(), proto::Action::Echec("INIT_COMPLETE hors sequence"));
    s.demarre();
    assert_eq!(s.alive(&alive), proto::Action::Envoyer(2));
    assert_eq!(s.alive(&alive), proto::Action::Echec("ALIVE inattendu"), "un second ALIVE est un redemarrage du firmware");
    let mut s = proto::Sequence::new(false);
    s.demarre(); s.alive(&alive);
    assert_eq!(s.init_complete(), proto::Action::Configurer);
    assert_eq!(s.config_acceptee(), proto::Action::Rien);
    assert_eq!(s.phase, proto::Phase::Pret);
}

#[test]
fn la_lecture_de_la_nvm_s_arrete_apres_init_complete_et_un_alive_en_erreur_echoue() {
    let mut s = proto::Sequence::new(true);
    s.demarre();
    assert!(matches!(s.alive(&proto::Alive { ok: false, flags: 0, table_erreurs_lmac: Some(0x1234) }), proto::Action::Echec(_)));
    let mut s = proto::Sequence::new(true);
    s.demarre(); s.alive(&proto::Alive { ok: true, flags: 0, table_erreurs_lmac: None });
    assert_eq!(s.init_complete(), proto::Action::LireNvm);
    assert_eq!(s.phase, proto::Phase::NvmALire);
}

// ─── Adresse MAC et NVM ───────────────────────────────────────────────────

#[test]
fn l_adresse_mac_est_retournee_et_les_adresses_invalides_refusees() {
    // mot0 = octets 3..0 (poids faible en tete), mot1 = octets 5..4.
    let m = nvm::retourne_adresse(u32::from_le_bytes([0x44, 0x33, 0x22, 0x10]), u32::from_le_bytes([0x66, 0x55, 0, 0]));
    assert_eq!(m, [0x10, 0x22, 0x33, 0x44, 0x55, 0x66]);
    assert!(nvm::adresse_valide(&m));
    assert!(!nvm::adresse_valide(&[0; 6]) && !nvm::adresse_valide(&[0xff; 6]));
    assert!(!nvm::adresse_valide(&[0x02, 0xcc, 0xaa, 0xff, 0xee, 0x00]), "adresse reservee d'Intel");
    assert!(!nvm::adresse_valide(&[0x01, 2, 3, 4, 5, 6]), "multicast");
}

#[test]
fn les_fusibles_oem_priment_sur_l_otp() {
    let strap_ok = (u32::from_le_bytes([0x44, 0x33, 0x22, 0x10]), u32::from_le_bytes([0x66, 0x55, 0, 0]));
    let otp_ok = (u32::from_le_bytes([4, 3, 2, 0x20]), u32::from_le_bytes([6, 5, 0, 0]));
    assert_eq!(nvm::choisit_mac(strap_ok.0, strap_ok.1, otp_ok.0, otp_ok.1), Some([0x10, 0x22, 0x33, 0x44, 0x55, 0x66]));
    assert_eq!(nvm::choisit_mac(0, 0, otp_ok.0, otp_ok.1), Some([0x20, 2, 3, 4, 5, 6]), "repli sur l'OTP");
    assert_eq!(nvm::choisit_mac(0, 0, 0, 0), None);
}

#[test]
fn la_reponse_nvm_get_info_v4_est_decodee() {
    assert_eq!(nvm::TAILLE_REPONSE_V4, 468);
    let mut r = vec![0u8; nvm::TAILLE_REPONSE_V4];
    r[4..6].copy_from_slice(&0x0123u16.to_le_bytes());
    r[7] = 2;
    r[8..12].copy_from_slice(&(nvm::SKU_BANDE_2_4 | nvm::SKU_BANDE_5_2 | nvm::SKU_11N | nvm::SKU_11AC | nvm::SKU_11AX).to_le_bytes());
    r[12..16].copy_from_slice(&3u32.to_le_bytes());
    r[16..20].copy_from_slice(&3u32.to_le_bytes());
    r[20..24].copy_from_slice(&1u32.to_le_bytes());
    r[28..32].copy_from_slice(&0xdead_beefu32.to_le_bytes());
    let d = nvm::decode_nvm_get_info(&r, true).unwrap();
    assert_eq!((d.version, d.nb_adresses, d.antennes_tx, d.antennes_rx), (0x0123, 2, 3, 3));
    assert!(d.bande_2_4() && d.bande_5() && d.n() && d.ac() && d.ax() && d.lar);
    assert_eq!((d.profil_canaux.len(), d.profil_canaux[0]), (110, 0xdead_beef));
    assert!(!nvm::decode_nvm_get_info(&r, false).unwrap().lar, "LAR exige la capacite du firmware");
    assert_eq!(nvm::decode_nvm_get_info(&r[..400], true), Err(nvm::ErreurNvm::Taille(400)));
    let c = nvm::nvm_get_info();
    assert_eq!((c.groupe, c.opcode, c.charge.len()), (REGULATORY_AND_NVM_GROUP as u8, 2, 4));
}

// ─── Moteur : sequence complete contre un firmware simule ─────────────────

/// Ce que le noyau et `wifid` font chacun de leur cote du tube, ici d'un trait.
impl moteur::Carte for Anneaux<Simule> {
    fn commande(&mut self, c: &proto::CommandeOwned) -> Option<u8> {
        self.envoie(&cmd::Commande { groupe: c.groupe, opcode: c.opcode, version: c.version, charge: &c.charge })
    }
    fn cree_file_tx(&mut self) -> Option<u8> { Anneaux::cree_file_tx(self) }
    fn emet(&mut self, trame: &[u8], entete: usize, flags: u32, rate: u32) -> Option<usize> { Anneaux::emet(self, trame, entete, flags, rate) }
    fn file_pleine(&self) -> bool { self.tx.as_ref().map_or(true, |t| t.pleine) }
    fn lit_mac(&mut self) { self.nic.bus.mac_demandee = true; }
    fn table_erreurs(&mut self, lmac: u32) { self.tables_erreurs.1 = lmac; }
}

trait Attelage {
    fn demarre_sequence(&mut self, ctxt: u64) -> Result<(), ErreurHw>;
    fn pompe(&mut self) -> Evenement;
}

impl Attelage for moteur::Moteur<Anneaux<Simule>> {
    fn demarre_sequence(&mut self, ctxt: u64) -> Result<(), ErreurHw> {
        self.carte.nic.demarre()?;
        self.carte.nic.nic_init()?;
        self.seq.demarre();
        self.carte.lance(ctxt)
    }
    fn pompe(&mut self) -> Evenement {
        let e = self.carte.pompe();
        while let Some(p) = self.carte.recus.pop_front() {
            self.recoit(p);
            if std::mem::take(&mut self.carte.nic.bus.mac_demandee) { let r = self.carte.registres_mac(); self.adresse_lue(r); }
        }
        if let Some(e) = self.carte.erreur.take() { self.erreur = Some(e); }
        e
    }
}

fn moteur_sim(lire_nvm: bool) -> moteur::Moteur<Anneaux<Simule>> {
    let mut b = Simule::default();
    b.reg.insert(CSR_HW_REV, 0x340);
    // Adresse MAC en fusibles OTP : 00:11:22:33:44:55 (mot 0 = octets inverses par groupe de 4).
    b.reg.insert(anneaux::MAC_OTP0, 0x3022_1100);
    b.reg.insert(anneaux::MAC_OTP0 + 4, 0x0000_5544);
    let anneaux = Anneaux::new(Nic::new(b), cmd::Dma { tfd_phys: 0x10_0000, emplacements_phys: 0x20_0000, grand_phys: 0x30_0000 }, 0x4000_0000);
    moteur::Moteur::new(anneaux, lire_nvm, true)
}

fn paquet(opcode: u8, groupe: u8, idx: u8, notif: bool, charge: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; 8 + charge.len()];
    p[0..4].copy_from_slice(&((4 + charge.len()) as u32).to_le_bytes());
    p[4] = opcode; p[5] = groupe; p[6] = idx; p[7] = if notif { 0x80 } else { 0 };
    p[8..].copy_from_slice(charge);
    p
}

/// Le « firmware » depose des paquets dans le tampon suivant et leve l'interruption.
fn depose(m: &mut moteur::Moteur<Anneaux<Simule>>, paquets: &[Vec<u8>]) {
    let i = m.carte.rx.cur;
    let tampon = &mut m.carte.rx.tampons[i * anneaux::TAILLE_RB..(i + 1) * anneaux::TAILLE_RB];
    tampon.fill(0);
    let mut off = 0;
    for p in paquets {
        tampon[off..off + p.len()].copy_from_slice(p);
        off += (p.len() + 63) / 64 * 64;
    }
    m.carte.rx.etat[0..2].copy_from_slice(&((i as u16 + 1) % anneaux::NB_RB as u16).to_le_bytes());
    *m.carte.nic.bus.reg.entry(CSR_INT).or_insert(0) |= CSR_INT_BIT_FH_RX;
}

fn alive_ok() -> Vec<u8> { let mut c = vec![0u8; 28]; c[0..2].copy_from_slice(&(ALIVE_STATUS_OK as u16).to_le_bytes()); c }

fn nvm_reponse() -> Vec<u8> {
    let mut r = vec![0u8; nvm::TAILLE_REPONSE_V4];
    r[8..12].copy_from_slice(&(nvm::SKU_BANDE_2_4 | nvm::SKU_BANDE_5_2 | nvm::SKU_11AX).to_le_bytes());
    r[12..16].copy_from_slice(&2u32.to_le_bytes());
    r[16..20].copy_from_slice(&2u32.to_le_bytes());
    r
}

fn nb_ecritures(m: &moteur::Moteur<Anneaux<Simule>>, off: u32) -> usize { m.carte.nic.bus.ecritures.iter().filter(|e| e.0 == off).count() }

#[test]
fn le_moteur_mene_alive_init_nvm_et_adresse_mac_de_bout_en_bout() {
    let mut m = moteur_sim(true);
    m.demarre_sequence(0x1_0000_0000).expect("demarrage");
    assert_eq!(m.pompe(), Evenement::AliveMateriel);
    assert_eq!(nb_ecritures(&m, RFH_Q0_FRBDCB_WIDX_TRG), 1, "descripteurs RX postes");
    // Le premier descripteur pointe le premier tampon, indice dans les 12 bits bas.
    assert_eq!(u64::from_le_bytes(m.carte.rx.libres[8..16].try_into().unwrap()), (0x4000_0000u64 + 4096) | 1);
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    assert_eq!(m.pompe(), Evenement::Trames(1));
    assert_eq!(m.seq.phase, proto::Phase::InitEnvoyee);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 2, "INIT_EXTENDED_CFG + NVM_ACCESS_COMPLETE");
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, 0, 0, true, &[])]);
    m.pompe();
    assert_eq!(m.seq.phase, proto::Phase::NvmALire);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 3, "NVM_GET_INFO");
    // Reponse a la commande d'indice 2 (la troisieme).
    depose(&mut m, &[paquet(2, REGULATORY_AND_NVM_GROUP as u8, 2, false, &nvm_reponse())]);
    m.pompe();
    assert!(m.erreur.is_none(), "{:?}", m.erreur);
    assert_eq!(m.nvm.as_ref().unwrap().antennes_tx, 2);
    assert_eq!(m.mac, Some(nvm::retourne_adresse(0x3022_1100, 0x0000_5544)));
    assert_eq!(m.carte.nic.verrous(), 0);
}

#[test]
fn le_moteur_enchaine_la_configuration_quand_la_nvm_n_est_pas_demandee() {
    let mut m = moteur_sim(false);
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    m.pompe();
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, 0, 0, true, &[])]);
    m.pompe();
    assert_eq!(m.seq.phase, proto::Phase::ConfigEnvoyee);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 3, "2 init + TX_ANT, une commande a la fois");
    // Les reponses des deux commandes d'init arrivent APRES INIT_COMPLETE : elles
    // ne doivent pas etre comptees pour la configuration.
    depose(&mut m, &[paquet(0x58, 0, 0, false, &[]), paquet(0x58, 0, 1, false, &[])]);
    m.pompe();
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 3);
    assert!(m.attente().contains("cmd=0x98") && m.attente().contains("seq=2"), "{}", m.attente());
    assert!(!m.config_complete);
}

#[test]
fn init_complete_dans_un_autre_groupe_est_ignore_et_le_diagnostic_le_dit() {
    let mut m = moteur_sim(false);
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    m.pompe();
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, SYSTEM_GROUP as u8, 0, true, &[])]);
    m.pompe();
    assert_eq!(m.seq.phase, proto::Phase::InitEnvoyee);
    let d = format!("{}\n{}", m.attente(), m.carte.diagnostic());
    assert!(d.contains("INIT_COMPLETE (0x0004)") && d.contains("0x0204") && !m.init_complete_recu, "{}", d);
}

#[test]
fn une_commande_refusee_est_nommee() {
    let mut m = moteur_sim(false);
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    m.pompe();
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, 0, 0, true, &[])]);
    m.pompe();
    depose(&mut m, &[paquet(0x58, 0, 0, false, &[]), paquet(0x58, 0, 1, false, &[]), paquet(0x98, 0x41, 2, false, &[])]);
    m.pompe();
    let e = m.erreur.clone().expect("refus signale");
    assert!(e.contains("cmd=0x98") && e.contains("seq=2"), "{}", e);
}

#[test]
fn le_moteur_rapporte_les_erreurs_firmware_et_un_alive_en_echec() {
    let mut m = moteur_sim(true);
    m.carte.nic.bus.erreur_fw = true;
    m.demarre_sequence(0x1_0000_0000).unwrap();
    assert_eq!(m.pompe(), Evenement::Erreur("SW_ERR"));
    assert!(m.erreur.is_some());
    let mut m = moteur_sim(true);
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(1, 0, 0, true, &[1, 0, 0, 0])]);
    m.pompe();
    assert!(m.erreur.as_deref().unwrap().contains("ALIVE"));
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 0, "aucune commande apres un ALIVE en erreur");
}

#[test]
fn les_tampons_rx_sont_acquittes_et_le_bourrage_invalide_arrete_la_lecture() {
    let mut m = moteur_sim(true);
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(0x77, 3, 9, true, &[1, 2, 3])]);
    m.pompe();
    assert_eq!(m.carte.rx.cur, 1);
    assert_eq!(m.carte.nic.bus.ecritures.last().map(|e| e.0), Some(RFH_Q0_FRBDCB_WIDX_TRG));
    // Trame marquee invalide : ignoree.
    let i = m.carte.rx.cur;
    m.carte.rx.tampons[i * 4096..i * 4096 + 4].copy_from_slice(&FH_RSCSR_FRAME_INVALID.to_le_bytes());
    assert!(anneaux::paquets_du_tampon(&m.carte.rx.tampons[i * 4096..(i + 1) * 4096]).is_empty());
    assert_eq!(anneaux::Rx::widx_apres(0), 504);
    assert_eq!(anneaux::Rx::widx_apres(20), 16);
}

// ─── Configuration apres INIT et scan ─────────────────────────────────────

fn rx_mpdu(trame: &[u8], status: u32, mflg2: u8, energie: u8, canal: u8) -> Vec<u8> {
    let mut d = vec![0u8; scan::DESC_RX_V1];
    d[0..2].copy_from_slice(&(trame.len() as u16).to_le_bytes());
    d[3] = mflg2;
    d[12..16].copy_from_slice(&status.to_le_bytes());
    d[32] = energie;
    d[34] = canal;
    d.extend_from_slice(trame);
    d
}

fn balise(ssid: &[u8], canal: u8) -> Vec<u8> {
    let mut t = vec![0x80, 0, 0, 0];
    t.extend_from_slice(&[0xff; 6]);
    t.extend_from_slice(&[2, 3, 4, 5, 6, 7]);
    t.extend_from_slice(&[2, 3, 4, 5, 6, 7]);
    t.extend_from_slice(&[0, 0]);
    t.extend_from_slice(&[0u8; 8]); // horodatage
    t.extend_from_slice(&[100, 0, 0x01, 0x04]); // intervalle, capacites
    t.extend_from_slice(&[0, ssid.len() as u8]);
    t.extend_from_slice(ssid);
    t.extend_from_slice(&[3, 1, canal]);
    t
}

#[test]
fn les_commandes_de_configuration_ont_l_encodage_du_firmware() {
    let b = scan::bt_config();
    assert_eq!((b.groupe, b.opcode, b.charge), (0, 0x9b, vec![3, 0, 0, 0, 0, 0, 0, 0]));
    let soc = scan::soc_config(carte::soc(None));
    assert_eq!((soc.groupe, soc.opcode, soc.charge), (2, 1, vec![1, 0, 0, 0, 0, 0, 0, 0]));
    let m = scan::mcc_update(*b"ZZ");
    assert_eq!((m.opcode, m.charge.len()), (0xc8, 28));
    assert_eq!(&m.charge[0..3], &[b'Z', b'Z', 0x10], "mcc = 'Z'<<8|'Z' en little endian, source GET_CURRENT");
    assert_eq!(scan::scan_cfg(4, 3, 3).charge[2], 0xff);
    assert_eq!(scan::scan_cfg(5, 3, 3).charge[2], 0);
    assert_eq!(scan::scan_cfg(5, 3, 3).charge[4..12], [3, 0, 0, 0, 3, 0, 0, 0]);
    assert_eq!(scan::power_table().charge, vec![0; 4]);
    assert_eq!(scan::beacon_filter_off().charge.len(), 60, "sizeof(iwx_beacon_filter_cmd) mesure en C");
}

#[test]
fn la_requete_de_scan_a_la_taille_et_les_champs_de_la_structure_c() {
    let canaux = scan::canaux_par_defaut();
    assert_eq!(canaux.len(), 38);
    let c = scan::scan_req(15, [2, 0, 0, 0, 0, 1], b"", &canaux);
    assert_eq!((c.groupe, c.opcode, c.charge.len()), (1, 0x0d, 1940));
    let f = &c.charge;
    assert_eq!(u32::from_le_bytes(f[4..8].try_into().unwrap()), 6, "priorite EXT_6");
    let flags = u16::from_le_bytes(f[8..10].try_into().unwrap());
    assert_eq!(flags, (1 << 1) | (1 << 2) | (1 << 7) | (1 << 11), "passif sans SSID");
    assert_eq!((f[12], f[13], f[14], f[15], f[16]), (10, 10, 2, 8, 10));
    assert_eq!(u16::from_le_bytes(f[18..20].try_into().unwrap()), 300);
    assert_eq!((f[40], f[41]), (110, 110));
    // Canaux : v14 -> (flags u32, canal, bande, iter, intervalle)
    assert_eq!((f[44], f[45]), (1 << 5, 38));
    assert_eq!((f[48 + 4], f[48 + 5]), (1, 1), "canal 1, bande 2,4 GHz");
    assert_eq!((f[48 + 13 * 8 + 4], f[48 + 13 * 8 + 5]), (36, 0), "canal 36, bande 5 GHz");
    assert_eq!(f[44 + 540 + 2], 1, "une iteration");
    // Sondage : en-tete MAC avec notre adresse, IE de debits.
    let pr = 44 + 540 + 12;
    assert_eq!(u16::from_le_bytes(f[pr + 2..pr + 4].try_into().unwrap()), 26);
    assert_eq!(&f[pr + 20 + 10..pr + 20 + 16], &[2, 0, 0, 0, 0, 1]);
    assert_eq!(f[pr + 20 + 26], 1, "IE debits");
    // v17 : bande dans les bits 30-31 des drapeaux du canal, psd_20 = -128.
    let c17 = scan::scan_req(17, [2, 0, 0, 0, 0, 1], b"", &canaux);
    let o = 48 + 13 * 8;
    assert_eq!(u32::from_le_bytes(c17.charge[o..o + 4].try_into().unwrap()), 0);
    assert_eq!((c17.charge[o + 4], c17.charge[o + 5]), (36, 0x80));
    let o1 = 48;
    assert_eq!(u32::from_le_bytes(c17.charge[o1..o1 + 4].try_into().unwrap()) >> 30, 1, "2,4 GHz = bande 1");
}

#[test]
fn un_scan_dirige_porte_le_ssid_et_n_est_plus_force_passif() {
    let c = scan::scan_req(15, [2; 6], b"MonReseau", &scan::canaux_par_defaut());
    let f = &c.charge;
    let flags = u16::from_le_bytes(f[8..10].try_into().unwrap());
    assert_eq!(flags & (1 << 11), 0);
    let d = 44 + 540 + 12 + 536;
    assert_eq!((f[d], f[d + 1]), (0, 9));
    assert_eq!(&f[d + 2..d + 11], b"MonReseau");
    assert_eq!(u32::from_le_bytes(f[48..52].try_into().unwrap()), 1, "bit SSID dans les drapeaux de canal");
}

#[test]
fn le_decodage_des_trames_recues_rend_trame_rssi_et_canal() {
    let t = balise(b"Maison", 6);
    let ok = scan::decode_rx_mpdu(&rx_mpdu(&t, 3, 0, 52, 6)).unwrap();
    assert_eq!((ok.trame.clone(), ok.rssi, ok.canal, ok.chiffree_ccmp), (t.clone(), -52, 6, false));
    assert!(scan::decode_rx_mpdu(&rx_mpdu(&t, 1, 0, 52, 6)).is_none(), "overrun_ok manquant");
    assert!(scan::decode_rx_mpdu(&rx_mpdu(&t, 0, 0, 52, 6)).is_none(), "CRC faux");
    assert!(scan::decode_rx_mpdu(&[0u8; 20]).is_none());
    // Remplissage : deux octets apres l'en-tete MAC (24) sont retires.
    let mut avec_pad = t[..24].to_vec();
    avec_pad.extend_from_slice(&[0xAA, 0xBB]);
    avec_pad.extend_from_slice(&t[24..]);
    let p = scan::decode_rx_mpdu(&rx_mpdu(&avec_pad, 3, 0x20, 40, 1)).unwrap();
    assert_eq!(p.trame, t);
    // Pas de signal d'energie : -127.
    assert_eq!(scan::decode_rx_mpdu(&rx_mpdu(&t, 3, 0, 0, 1)).unwrap().rssi, -127);
}

#[test]
fn la_fin_de_scan_se_decode() {
    let mut c = vec![0u8; 16];
    c[0] = 7;
    c[6] = 0;
    assert_eq!(scan::decode_fin_scan(&c), Some(scan::FinScan { uid: 7, statut: 0 }));
    assert_eq!(scan::decode_fin_scan(&c[..8]), None);
}

fn moteur_pret() -> moteur::Moteur<Anneaux<Simule>> { moteur_pret_avec(false) }

fn moteur_pret_avec(dqa: bool) -> moteur::Moteur<Anneaux<Simule>> {
    let mut m = moteur_sim(false);
    m.dqa = dqa;
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    m.pompe();
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, 0, 0, true, &[])]);
    m.pompe();
    depose(&mut m, &[paquet(0x58, 0, 0, false, &[]), paquet(0x58, 0, 1, false, &[])]);
    m.pompe();
    m
}

#[test]
fn la_suite_de_configuration_s_enchaine_une_commande_a_la_fois_jusqu_a_config_complete() {
    let mut m = moteur_pret();
    assert_eq!(m.seq.phase, proto::Phase::ConfigEnvoyee);
    assert!(!m.config_complete);
    let avant = nb_ecritures(&m, HBUS_TARG_WRPTR);
    assert_eq!(avant, 3, "2 init + TX_ANT");
    // TX_ANT, BT, SOC, POWER, MCC (LAR), SCAN_CFG, BEACON : indices 2..8.
    // Pas de DQA : ce firmware ne l'annonce pas et plante dessus.
    for i in 2..9u8 {
        assert!(!m.config_complete);
        depose(&mut m, &[paquet(0x99, 0, i, false, &[0, 0, 0, 0])]);
        m.pompe();
    }
    assert!(m.config_complete, "erreur={:?}", m.erreur);
    assert_eq!(m.seq.phase, proto::Phase::Pret);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 9);
    assert_eq!(m.statuts.len(), 7);
    assert!(m.statuts.iter().all(|&(_, s)| s == 0));
}

#[test]
fn dqa_n_est_envoyee_qu_a_un_firmware_qui_l_annonce() {
    let mut m = moteur_pret_avec(true);
    for i in 2..10u8 {
        assert!(!m.config_complete);
        depose(&mut m, &[paquet(0x99, 0, i, false, &[0, 0, 0, 0])]);
        m.pompe();
    }
    assert!(m.config_complete, "erreur={:?}", m.erreur);
    assert_eq!(m.statuts.len(), 8, "une commande de plus : DQA_ENABLE");
}

#[test]
fn un_scan_collecte_les_balises_puis_s_arrete_a_la_notification_de_fin() {
    let mut m = moteur_pret();
    assert_eq!(m.lance_scan(b"").err(), Some("configuration du firmware incomplete"));
    for i in 2..9u8 {
        depose(&mut m, &[paquet(0x99, 0, i, false, &[0, 0, 0, 0])]);
        m.pompe();
    }
    m.mac = Some([2, 0, 0, 0, 0, 1]);
    m.lance_scan(b"").unwrap();
    assert!(m.scan_en_cours);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 10);
    let b1 = rx_mpdu(&balise(b"Maison", 6), 3, 0, 50, 6);
    let b2 = rx_mpdu(&balise(b"Cafe", 1), 3, 0, 70, 1);
    depose(&mut m, &[paquet(scan::REPLY_RX_MPDU_CMD, 0, 0, true, &b1), paquet(scan::REPLY_RX_MPDU_CMD, 0, 0, true, &b2)]);
    m.pompe();
    assert_eq!(m.balises.len(), 2);
    assert!(m.scan_en_cours);
    // Reponse de la commande, puis la notification de fin (groupe LONG).
    let mut fin = vec![0u8; 16];
    fin[6] = 0;
    depose(&mut m, &[paquet(scan::SCAN_COMPLETE_UMAC, 1, 0, true, &fin)]);
    m.pompe();
    assert!(!m.scan_en_cours);
    assert_eq!(m.scan_fini, Some(scan::FinScan { uid: 0, statut: 0 }));
    assert!(m.erreur.is_none());
}

// ─── Tailles et decalages mesures sur if_iwxreg.h compile en C (gcc, __packed) ───

#[test]
fn les_commandes_de_connexion_ont_la_taille_des_structures_c() {
    assert_eq!(assoc::phy_ctxt(1, 6, true).charge.len(), 32);
    assert_eq!(assoc::rlc_config(3, 1, 1).charge.len(), 32);
    assert_eq!(assoc::mac_ctxt(1, [2; 6], [3; 6], false, 0, 100, 1).charge.len(), 148);
    assert_eq!(assoc::binding(1).charge.len(), 28);
    assert_eq!(assoc::add_sta([3; 6], false).charge.len(), 48);
    assert_eq!(assoc::add_sta_key(&[7; 16], 1, true, 0).charge.len(), 76);
    assert_eq!(tx::scd_queue_add(0x1000, 0x2000, 8).len(), 36);
    assert_eq!(assoc::session_protection(300).charge.len(), 24);
    assert_eq!(scan::mcc_update(*b"ZZ").charge.len(), 28);
    assert_eq!(scan::scan_cfg(5, 3, 3).charge.len(), 12);
    assert_eq!(scan::scan_req(15, [2; 6], b"", &scan::canaux_par_defaut()).charge.len(), 1940);
}

#[test]
fn les_champs_des_commandes_de_connexion_sont_aux_decalages_c() {
    let phy = assoc::phy_ctxt(1, 36, false);
    assert_eq!(u32::from_le_bytes(phy.charge[8..12].try_into().unwrap()), 36, "canal sur 32 bits");
    assert_eq!((phy.charge[12], phy.charge[13], phy.charge[14]), (0, 0, 0), "bande 5 GHz, 20 MHz");
    assert!(phy.charge[16..32].iter().all(|&o| o == 0), "lmac 0 ; chaines portees par RLC_CONFIG");
    let rlc = assoc::rlc_config(3, 2, 2);
    assert_eq!((rlc.groupe, rlc.opcode, rlc.version), (5, 8, 2));
    assert_eq!(u32::from_le_bytes(rlc.charge[4..8].try_into().unwrap()), (3 << 1) | (2 << 10) | (2 << 12));
    let mac = assoc::mac_ctxt(1, [2, 0, 0, 0, 0, 9], [3, 0, 0, 0, 0, 8], true, 5, 100, 2);
    let c = &mac.charge;
    assert_eq!(u32::from_le_bytes(c[8..12].try_into().unwrap()), 5, "BSS_STA");
    assert_eq!((&c[16..22], &c[24..30]), (&[2, 0, 0, 0, 0, 9][..], &[3, 0, 0, 0, 0, 8][..]));
    let filtre = u32::from_le_bytes(c[52..56].try_into().unwrap());
    assert_eq!(filtre & (1 << 6), 0, "associe avec DTIM connu : plus de balises vers l'hote");
    assert_eq!(u32::from_le_bytes(c[100..104].try_into().unwrap()), 1, "is_assoc");
    assert_eq!(u32::from_le_bytes(c[116..120].try_into().unwrap()), 100, "bi");
    assert_eq!(u32::from_le_bytes(c[124..128].try_into().unwrap()), 200, "dtim_interval");
    assert_eq!(u32::from_le_bytes(c[136..140].try_into().unwrap()), 5, "assoc_id");
    // Quatre EDCA, FIFO en puissances de deux.
    assert_eq!((c[60 + 5], c[68 + 5], c[76 + 5], c[84 + 5]), (1, 2, 4, 8));
    let sta = assoc::add_sta([3, 0, 0, 0, 0, 8], false);
    assert_eq!((&sta.charge[8..14], sta.charge[16], sta.charge[35]), (&[3, 0, 0, 0, 0, 8][..], 0, 0));
    assert_eq!(u32::from_le_bytes(sta.charge[24..28].try_into().unwrap()), (3 << 26) | (3 << 28));
    let cle = assoc::add_sta_key(&[0xAB; 16], 2, true, 0x1122);
    let k = &cle.charge;
    assert_eq!((k[0], k[1]), (0, 1), "station 0, offset de cle 1 pour le groupe");
    assert_eq!(u16::from_le_bytes([k[2], k[3]]), 2 | (1 << 3) | (2 << 8) | (1 << 14));
    assert_eq!(&k[4..20], &[0xAB; 16]);
    assert_eq!(u64::from_le_bytes(k[68..76].try_into().unwrap()), 0x1122);
    let q = tx::scd_queue_add(0xAABB_0000, 0xCCDD_0000, 8);
    assert_eq!(u64::from_le_bytes(q[20..28].try_into().unwrap()), 0xCCDD_0000, "bc_dram_addr");
    assert_eq!(u64::from_le_bytes(q[28..36].try_into().unwrap()), 0xAABB_0000, "tfdq_dram_addr");
    assert_eq!((u32::from_le_bytes(q[4..8].try_into().unwrap()), u32::from_le_bytes(q[16..20].try_into().unwrap())), (1, 8), "station 0, taille");
}

#[test]
fn les_trames_d_authentification_et_d_association_sont_bien_formees() {
    let (sta, ap) = ([2, 0, 0, 0, 0, 1], [3, 0, 0, 0, 0, 2]);
    let a = assoc::trame_auth(sta, ap);
    assert_eq!((a[0], a.len()), (0xb0, 30));
    assert_eq!((&a[4..10], &a[10..16], &a[16..22]), (&ap[..], &sta[..], &ap[..]));
    assert_eq!(&a[24..30], &[0, 0, 1, 0, 0, 0], "systeme ouvert, sequence 1, statut 0");
    let r = assoc::trame_assoc_req(sta, ap, b"Maison", true, &[48, 2, 1, 0]);
    assert_eq!(r[0], 0x00);
    assert_eq!(&r[24..28], &[0x31, 0x04, 10, 0]);
    assert_eq!((r[28], r[29], &r[30..36]), (0, 6, &b"Maison"[..]));
    assert!(r.ends_with(&[48, 2, 1, 0]));
    // Reponses.
    let mut rep = vec![0xb0, 0, 0, 0];
    rep.extend_from_slice(&sta); rep.extend_from_slice(&ap); rep.extend_from_slice(&ap);
    rep.extend_from_slice(&[0, 0, 0, 0, 2, 0, 0, 0]);
    assert_eq!(assoc::decode_auth(&rep, ap), assoc::RepAuth::Acceptee);
    rep[28] = 13;
    assert_eq!(assoc::decode_auth(&rep, ap), assoc::RepAuth::Refusee(13));
    let mut ar = vec![0x10, 0, 0, 0];
    ar.extend_from_slice(&sta); ar.extend_from_slice(&ap); ar.extend_from_slice(&ap);
    ar.extend_from_slice(&[0, 0, 0x31, 0x04, 0, 0, 0x05, 0xc0]);
    assert_eq!(assoc::decode_assoc_resp(&ar, ap), assoc::RepAssoc::Acceptee { aid: 5 });
    ar[26] = 17;
    assert_eq!(assoc::decode_assoc_resp(&ar, ap), assoc::RepAssoc::Refusee(17));
    assert_eq!(assoc::decode_assoc_resp(&ar[..20], ap), assoc::RepAssoc::Autre);
}

#[test]
fn la_conversion_ethernet_80211_est_reversible() {
    let (sta, ap, dest) = ([2, 0, 0, 0, 0, 1], [3, 0, 0, 0, 0, 2], [9, 8, 7, 6, 5, 4]);
    let mut eth = Vec::new();
    eth.extend_from_slice(&dest); eth.extend_from_slice(&sta); eth.extend_from_slice(&[0x08, 0x00]);
    eth.extend_from_slice(b"charge utile IPv4");
    let t = assoc::eth_vers_80211(&eth, ap, sta, true).unwrap();
    assert_eq!((t[0], t[1]), (0x08, 0x41), "donnees, vers le DS, protegee");
    assert_eq!((&t[4..10], &t[10..16], &t[16..22]), (&ap[..], &sta[..], &dest[..]));
    assert_eq!(&t[24..32], &[0xaa, 0xaa, 0x03, 0, 0, 0, 0x08, 0x00]);
    // Reception : depuis le DS (addr1 = nous, addr2 = BSSID, addr3 = source d'origine).
    let mut rx = vec![0x08, 0x02, 0, 0];
    rx.extend_from_slice(&sta); rx.extend_from_slice(&ap); rx.extend_from_slice(&dest);
    rx.extend_from_slice(&[0, 0, 0xaa, 0xaa, 0x03, 0, 0, 0, 0x08, 0x06]);
    rx.extend_from_slice(b"arp");
    let e = assoc::trame_80211_vers_eth(&rx).unwrap();
    assert_eq!((&e[0..6], &e[6..12], &e[12..14], &e[14..]), (&sta[..], &dest[..], &[0x08, 0x06][..], &b"arp"[..]));
    assert!(assoc::trame_80211_vers_eth(&rx[..20]).is_none());
    assert!(assoc::eth_vers_80211(&eth[..10], ap, sta, false).is_none());
}

#[test]
fn la_commande_d_emission_porte_la_longueur_le_remplissage_et_le_debit() {
    let t = assoc::trame_auth([2, 0, 0, 0, 0, 1], [3, 0, 0, 0, 0, 2]);
    let c = tx::commande_tx(5, 9, &t, 24, assoc::TX_FLAGS_CMD_RATE, assoc::debit_gestion(true, false));
    assert_eq!(&c.octets[0..4], &[0x1c, 0, 5, 9]);
    assert_eq!(u16::from_le_bytes([c.octets[4], c.octets[5]]) as usize, t.len());
    assert_eq!(u16::from_le_bytes([c.octets[6], c.octets[7]]), 12 << 8, "en-tete MAC de 24 octets = 12 mots, sans remplissage");
    assert_eq!(u32::from_le_bytes(c.octets[20..24].try_into().unwrap()), (1 << 14) | (1 << 9) | 10, "1 Mb/s CCK v1");
    assert_eq!(c.octets.len(), 4 + 20 + 24);
    assert_eq!(c.longueur_tb1, c.octets.len() - tx::FIRST_TB_SIZE);
    // En-tete de 26 octets (QoS) : deux octets de remplissage.
    let q = tx::commande_tx(0, 9, &vec![0u8; 60], 26, 0, 0);
    assert_eq!(u16::from_le_bytes([q.octets[6], q.octets[7]]), (13 << 8) | (1 << 13));
    assert_eq!(q.octets.len(), 4 + 20 + 26 + 2);
    assert_eq!(assoc::debit_gestion(false, true), (1 << 14) | (1 << 8));
    assert_eq!(assoc::debit_gestion(false, false), (1 << 14) | 13);
    assert_eq!(tx::entree_bc(1500, 3), (375 | (0 << 12)) as u16);
}

// ─── Connexion a un point d'acces (reseau ouvert) contre un firmware simule ──

const STA: [u8; 6] = [2, 0, 0, 0, 0, 1];
const AP: [u8; 6] = [3, 0, 0, 0, 0, 2];

fn moteur_configure() -> moteur::Moteur<Anneaux<Simule>> {
    let mut m = moteur_pret();
    for i in 2..9u8 {
        depose(&mut m, &[paquet(0x99, 0, i, false, &[0, 0, 0, 0])]);
        m.pompe();
    }
    assert!(m.config_complete);
    m.mac = Some(STA);
    m.carte.reserve_tx(tx::DmaTx { tfd_phys: 0x50_0000, cmds_phys: 0x60_0000, donnees_phys: 0x70_0000, bc_phys: 0x80_0000 });
    m
}

fn derniere_commande(m: &moteur::Moteur<Anneaux<Simule>>) -> u8 { ((m.carte.cmd.courant() + 255) % 256) as u8 }

fn repond(m: &mut moteur::Moteur<Anneaux<Simule>>, charge: &[u8]) {
    let i = derniere_commande(m);
    depose(m, &[paquet(0x08, 1, i, false, charge)]);
    m.pompe();
}

fn trame_rx(t: &[u8]) -> Vec<u8> {
    paquet(scan::REPLY_RX_MPDU_CMD, 0, 0, true, &rx_mpdu(t, 3, 0, 50, 6))
}

fn params_ouvert() -> connexion::Params {
    connexion::Params { mac: STA, bssid: AP, ssid: b"Maison".to_vec(), canal: 6, bande_24: true, rx_valides: 3, intervalle_balise: 100, pmk: None, rsn_ap: vec![], snonce: [1; 32], reprise: false }
}

fn rep_auth() -> Vec<u8> {
    let mut r = vec![0xb0, 0, 0, 0];
    r.extend_from_slice(&STA); r.extend_from_slice(&AP); r.extend_from_slice(&AP);
    r.extend_from_slice(&[0, 0, 0, 0, 2, 0, 0, 0]);
    r
}

fn rep_assoc() -> Vec<u8> {
    let mut r = vec![0x10, 0, 0, 0];
    r.extend_from_slice(&STA); r.extend_from_slice(&AP); r.extend_from_slice(&AP);
    r.extend_from_slice(&[0, 0, 0x31, 0x04, 0, 0, 0x05, 0xc0]);
    r
}

#[test]
fn le_moteur_connecte_un_reseau_ouvert_de_bout_en_bout_et_fait_passer_des_donnees() {
    let mut m = moteur_configure();
    m.connecte_ap(params_ouvert()).unwrap();
    let base = nb_ecritures(&m, HBUS_TARG_WRPTR);
    // PHY, chaines (RLC), MAC, liaison, station (ADD_STA rend un statut 1 = succes).
    repond(&mut m, &[]);
    repond(&mut m, &[]);
    repond(&mut m, &[]);
    repond(&mut m, &[0, 0, 0, 0]);
    repond(&mut m, &[1, 0, 0, 0]);
    // Protection de session (pas de statut), puis creation de la file d'emission.
    repond(&mut m, &[]);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), base + 6, "RLC, MAC, liaison, station, protection puis SCD_QUEUE_CONFIG");
    assert!(m.carte.tx.is_some());
    repond(&mut m, &[1, 0, 0, 0, 0, 0, 0, 0]); // file 1, pointeur d'ecriture 0
    // L'authentification est partie sur la file de donnees (WRPTR = qid << 16 | 1).
    let dernier = m.carte.nic.bus.ecritures.iter().rev().find(|e| e.0 == HBUS_TARG_WRPTR).unwrap().1;
    assert_eq!(dernier, (1 << 16) | 1);
    let tx = m.carte.tx.as_ref().unwrap();
    assert_eq!(u16::from_le_bytes([tx.tfd[0], tx.tfd[1]]), 3, "TFD de l'authentification : commande, en-tete, corps de 6 octets");
    assert_eq!(u16::from_le_bytes([tx.tfd[22], tx.tfd[23]]), 6, "TB2 = corps de la trame d'authentification");
    assert_eq!(u64::from_le_bytes(tx.tfd[4..12].try_into().unwrap()), 0x60_0000, "TB0 = commande");
    assert_eq!(tx.cmds[0], 0x1c);
    // L'AP repond ; la requete d'association part ; reponse ; contexte MAC mis a jour.
    depose(&mut m, &[trame_rx(&rep_auth())]);
    m.pompe();
    assert_eq!(m.carte.tx.as_ref().unwrap().cur, 2, "requete d'association emise");
    depose(&mut m, &[trame_rx(&rep_assoc())]);
    m.pompe();
    repond(&mut m, &[]); // MAC_CONTEXT_CMD modifie
    assert!(m.connecte, "erreur_conn={:?}", m.erreur_conn);
    // Donnees : IPv4 vers l'AP.
    let mut eth = vec![9, 8, 7, 6, 5, 4];
    eth.extend_from_slice(&STA);
    eth.extend_from_slice(&[0x08, 0x00]);
    eth.extend_from_slice(b"ping");
    m.envoie_eth(&eth).unwrap();
    let tx = m.carte.tx.as_ref().unwrap();
    assert_eq!(tx.cur, 3);
    let t = 2 * 256;
    assert_eq!(u16::from_le_bytes([tx.tfd[t], tx.tfd[t + 1]]), 3, "commande + en-tete + charge utile");
    // La charge utile (LLC/SNAP + IP) est dans son propre tampon DMA.
    assert_eq!(&tx.donnees[2 * tx::TAILLE_DONNEES..2 * tx::TAILLE_DONNEES + 12], &[0xaa, 0xaa, 0x03, 0, 0, 0, 8, 0, b'p', b'i', b'n', b'g']);
    // Reception : trame de donnees chiffree-dechiffree par le firmware, depuis l'AP.
    let mut rx = vec![0x08, 0x02, 0, 0];
    rx.extend_from_slice(&STA); rx.extend_from_slice(&AP); rx.extend_from_slice(&[9, 8, 7, 6, 5, 4]);
    rx.extend_from_slice(&[0, 0, 0xaa, 0xaa, 0x03, 0, 0, 0, 0x08, 0x06]);
    rx.extend_from_slice(b"reponse");
    depose(&mut m, &[trame_rx(&rx)]);
    m.pompe();
    let e = m.rx_eth.pop_front().expect("trame Ethernet recue");
    assert_eq!(&e[12..14], &[0x08, 0x06]);
    assert_eq!(&e[14..], b"reponse");
    // La meme trame en clair sur un reseau WPA2 est ignoree.
    m.derniere.as_mut().unwrap().pmk = Some([0; 32]);
    depose(&mut m, &[trame_rx(&rx)]);
    m.pompe();
    assert!(m.rx_eth.is_empty(), "donnee en clair refusee sous WPA2");
    // Les reponses d'emission liberent la file.
    let mut reponse_tx = paquet(assoc::TX_CMD, 1, 2, false, &[0; 16]);
    reponse_tx[7] = assoc::QUEUE_DONNEES; // la reponse d'emission porte le numero de file
    depose(&mut m, &[reponse_tx]);
    m.pompe();
    assert_eq!(m.carte.tx.as_ref().unwrap().en_file, 0);
}

#[test]
fn un_refus_du_firmware_ou_de_l_ap_remonte_une_erreur_et_n_emet_plus() {
    let mut m = moteur_configure();
    m.connecte_ap(params_ouvert()).unwrap();
    repond(&mut m, &[0xef, 0xbe, 0, 0]); // PHY_CONTEXT refuse
    assert_eq!(m.erreur_conn, Some("le firmware a refuse une commande de connexion"));
    assert!(!m.connecte);
    assert_eq!(m.envoie_eth(&[0; 20]).err(), Some("pas de connexion"));
}

#[test]
fn la_file_d_emission_numerote_libere_et_se_declare_pleine() {
    let mut f = tx::FileTx::new(1, tx::DmaTx { tfd_phys: 0x1000, cmds_phys: 0x2000, donnees_phys: 0x3000, bc_phys: 0x4000 });
    let trame = vec![0x08u8; 60];
    for i in 0..230 {
        let d = f.envoie(&trame, 24, 0, 0).unwrap();
        assert_eq!((d.idx, d.wrptr), (i, (1 << 16) | ((i + 1) % 256) as u32));
    }
    assert!(f.pleine, "au-dessus de la marque haute (224)");
    assert_eq!(f.termine(209), 210);
    assert!(!f.pleine, "sous la marque basse (192)");
    assert_eq!(f.en_file, 20);
    assert_eq!(f.envoie(&vec![0u8; 5000], 24, 0, 0).err(), Some(tx::ErreurTx::TropGrosse));
    // Entree de la table des octets : 60 octets, 3 TB -> 15 mots, un morceau de 64 octets (code 0).
    assert_eq!(u16::from_le_bytes([f.bc[0], f.bc[1]]), 15);
    assert_eq!(u16::from_le_bytes([f.bc[512], f.bc[513]]), 15, "les 64 premieres entrees sont dupliquees");
}

#[test]
fn le_releve_d_erreur_du_firmware_lit_les_tables_umac_et_lmac() {
    let mut m = moteur_sim(true);
    m.carte.nic.demarre().unwrap();
    m.carte.tables_erreurs = (0x80_0000, 0x40_0000);
    // Table UMAC : valid=1, erreur_id=0x70 ; table LMAC : valid=1, erreur_id=0x4.
    let mut mem: Vec<u32> = vec![1, 0x70];
    mem.extend((0..14).map(|i| 0x100 + i));
    mem.extend([1u32, 4]);
    mem.extend((0..14).map(|i| 0x200 + i));
    m.carte.nic.bus.mem_lecture = mem.into();
    let r = m.carte.rapport_erreur_fw();
    assert!(r.contains("UMAC table=0x800000 valid=0x1 erreur_id=0x70"), "{r}");
    assert!(r.contains("LMAC table=0x400000 valid=0x1 erreur_id=0x4"), "{r}");
    assert_eq!(m.carte.nic.verrous(), 0, "le verrou du NIC est rendu");
    let mut vide = moteur_sim(true);
    assert!(vide.carte.rapport_erreur_fw().contains("aucune table"));
}

#[test]
fn une_desauthentification_demonte_puis_la_reconnexion_reutilise_la_file_d_emission() {
    let mut m = moteur_configure();
    m.connecte_ap(params_ouvert()).unwrap();
    for charge in [&[][..], &[][..], &[][..], &[0, 0, 0, 0][..], &[1, 0, 0, 0][..], &[][..]] { repond(&mut m, charge); }
    repond(&mut m, &[1, 0, 0, 0, 0, 0, 0, 0]);
    depose(&mut m, &[trame_rx(&rep_auth())]);
    m.pompe();
    depose(&mut m, &[trame_rx(&rep_assoc())]);
    m.pompe();
    repond(&mut m, &[]);
    assert!(m.connecte);
    // Desauthentification de l'AP (raison 3).
    let mut d = vec![0xc0, 0, 0, 0];
    d.extend_from_slice(&STA); d.extend_from_slice(&AP); d.extend_from_slice(&AP);
    d.extend_from_slice(&[0, 0, 3, 0]);
    let avant = nb_ecritures(&m, HBUS_TARG_WRPTR);
    depose(&mut m, &[trame_rx(&d)]);
    m.pompe();
    assert!(!m.connecte && m.perdue);
    for _ in 0..3 { repond(&mut m, &[0, 0, 0, 0]); } // station, liaison, contexte MAC retires
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), avant + 3);
    assert_eq!(m.erreur_conn, Some("connexion perdue"));
    assert_eq!(m.envoie_eth(&[0; 20]).err(), Some("pas de connexion"));
    // Reconnexion avec les derniers parametres : contexte PHY modifie, aucune nouvelle file d'emission.
    let p = m.derniere.take().expect("derniers parametres");
    let cmds_avant = nb_ecritures(&m, HBUS_TARG_WRPTR);
    m.connecte_ap(p).unwrap();
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), cmds_avant + 1);
    let tx_avant = m.carte.tx.as_ref().unwrap().cur;
    for charge in [&[][..], &[][..], &[][..], &[0, 0, 0, 0][..], &[1, 0, 0, 0][..], &[][..]] { repond(&mut m, charge); }
    assert_eq!(m.carte.tx.as_ref().unwrap().cur, tx_avant + 1, "l'authentification repart par la file existante");
    depose(&mut m, &[trame_rx(&rep_auth())]);
    m.pompe();
    depose(&mut m, &[trame_rx(&rep_assoc())]);
    m.pompe();
    repond(&mut m, &[]);
    assert!(m.connecte, "reconnecte ; erreur_conn={:?}", m.erreur_conn);
}

#[test]
fn une_trame_ccmp_dechiffree_perd_son_en_tete_et_une_trame_non_authentifiee_est_jetee() {
    const CCM: u32 = 3 | (2 << 8);
    const VERIFIEE: u32 = CCM | (1 << 6) | (1 << 11);
    // Donnee depuis le DS, protegee : en-tete 802.11, 8 octets CCMP, LLC/SNAP.
    let mut t = vec![0x08, 0x42, 0, 0];
    t.extend_from_slice(&[1; 6]); t.extend_from_slice(&[2; 6]); t.extend_from_slice(&[3; 6]);
    t.extend_from_slice(&[0, 0]);
    t.extend_from_slice(&[5, 0, 0, 0x20, 0, 0, 0, 0]);
    t.extend_from_slice(&[0xaa, 0xaa, 0x03, 0, 0, 0, 0x08, 0x00, b'o', b'k']);
    let r = scan::decode_rx_mpdu(&rx_mpdu(&t, VERIFIEE, 0, 50, 36)).expect("trame");
    assert!(r.chiffree_ccmp);
    let e = assoc::trame_80211_vers_eth(&r.trame).expect("Ethernet");
    assert_eq!((&e[12..14], &e[14..]), (&[0x08, 0x00][..], &b"ok"[..]));
    assert!(scan::decode_rx_mpdu(&rx_mpdu(&t, CCM | (1 << 11), 0, 50, 36)).is_none(), "MIC faux");
    assert!(scan::decode_rx_mpdu(&rx_mpdu(&t, CCM | (1 << 6), 0, 50, 36)).is_none(), "pas dechiffree");
}

// ─── AX201 : la meme famille, dans le chipset d'un portable ────────────────

#[test]
fn chaque_portable_recoit_le_firmware_de_sa_puce() {
    use carte::*;
    let f = |produit, rev, rf| identifie(produit, rev, rf).map(|c| c.firmware.trim_start_matches("/lib/firmware/iwlwifi-").to_string());
    const HR: u32 = 0x10A << 12;
    const JF: u32 = 0x105 << 12;
    assert_eq!(f(AX200, 0x340, HR).unwrap(), "cc-a0-77.ucode");
    assert_eq!(f(0x02f0, 0x351, HR).unwrap(), "QuZ-a0-hr-b0-77.ucode");
    assert_eq!(f(0xa0f0, 0x351, JF).unwrap(), "QuZ-a0-jf-b0-77.ucode");
    assert_eq!(f(0xa0f0, 0x332, HR).unwrap(), "Qu-c0-hr-b0-77.ucode");
    assert_eq!(f(0x34f0, 0x331, HR).unwrap(), "Qu-b0-hr-b0-77.ucode");
    assert_eq!(f(0x34f0, 0x332, 0x108 << 12).unwrap(), "Qu-c0-jf-b0-77.ucode");
    assert_eq!(f(0xa0f0, 0x370, HR), None, "une puce que personne n'a decrite n'a pas de firmware au hasard");
    assert_eq!(f(0xa0f0, 0xffff_ffff, HR), None, "une carte muette non plus");
    assert_eq!(f(0x2725, 0x420, HR), None, "l'AX210 parle un autre protocole");
    assert!(connue(0x8086, 0xa0f0) && !connue(0x8086, 0x2725) && !connue(0x10ec, 0xa0f0) && !connue(0x8086, 0x15f3));
    // Les valeurs qu'OpenBSD compare : Qu C0 = 0x338, QuZ = 0x354.
    assert_eq!((revision(0x332), revision(0x351)), (0x338, 0x354));
}

#[test]
fn une_puce_integree_perd_son_alimentation_puis_demarre() {
    let mut n = nic(Simule::default());
    let puce = carte::identifie(0xa0f0, 0x332, 0x10A << 12).unwrap();
    n.integree = puce.integree;
    n.bus.reg.insert(CSR_HW_REV, 0x332);
    n.demarre().expect("demarrage");
    let hpm = |a: u32| a & 0x000f_ffff;
    assert_eq!(n.bus.prph[&hpm(HPM_HIPM_GEN_CFG)], HPM_HIPM_GEN_CFG_CR_PG_EN | HPM_HIPM_GEN_CFG_CR_SLP_EN, "FORCE_ACTIVE pose, puis retire");
    assert_eq!(n.bus.ecritures.iter().filter(|e| e.0 == CSR_RESET && e.1 & CSR_RESET_REG_FLAG_SW_RESET != 0).count(), 2, "remise a zero avant et apres");
    n.nic_init().unwrap();
    let r = n.bus.reg[&CSR_HW_IF_CONFIG_REG];
    assert_eq!(r & (CSR_HW_IF_CONFIG_REG_MSK_MAC_STEP | CSR_HW_IF_CONFIG_REG_MSK_MAC_DASH), 2 << CSR_HW_IF_CONFIG_REG_POS_MAC_STEP, "etape C");
    n.lance_firmware(0x1000).unwrap();
    assert!(!n.bus.ecritures.iter().any(|e| e.0 == CSR_LTR_LONG_VAL_AD), "la LTR d'une puce integree passe par le HPM");
    assert_eq!((n.bus.prph[&hpm(HPM_MAC_LTR_CSR)], n.bus.prph[&hpm(HPM_UMAC_LTR)]), (0xf, ltr_demarrage()));
    n.attend_alive(1_000_000).unwrap();
    assert_eq!(n.verrous(), 0);
    // Delai LTR dans les bits 2 et 3, quartz lent en microsecondes.
    assert_eq!(scan::soc_config(carte::soc(puce.integree)).charge, [4, 0, 0, 0, 0xF4, 1, 0, 0]);
    assert_eq!(scan::soc_config(carte::soc(carte::identifie(0x43f0, 0x351, 0).unwrap().integree)).charge, [10, 0, 0, 0, 0xE0, 0x2E, 0, 0]);
}

/// Les firmwares des portables parlent-ils le protocole de celui de l'AX200, que le
/// Trigkey qualifie ? `BO_FW_PORTABLES` : le dossier de linux-firmware.
#[test]
fn les_vrais_firmwares_des_portables_parlent_comme_celui_de_l_ax200() {
    let (Some(ax200), Ok(dossier)) = (charge_fw(), std::env::var("BO_FW_PORTABLES")) else {
        eprintln!("NOT_RUN : BO_FW_IWX ou BO_FW_PORTABLES absent");
        return;
    };
    let ax200 = Firmware::analyse(ax200).unwrap();
    // Ce pilote n'emploie que les groupes 0, 1, 2, 3 et 5, et jamais 0xC4.
    let employee = |k: &(u8, u8)| matches!(k.0, 0..=3 | 5) && *k != (0, 0xC4);
    let versions = |f: &Firmware| f.versions_commandes.iter().map(|v| ((v.groupe, v.commande), (v.version_commande, v.version_notif))).collect::<std::collections::BTreeMap<_, _>>();
    let reference = versions(&ax200);
    for puce in ["QuZ-a0", "Qu-b0", "Qu-c0"] {
        for radio in ["hr", "jf"] {
            let fw = Firmware::analyse(std::fs::read(format!("{dossier}/iwlwifi-{puce}-{radio}-b0-77.ucode")).unwrap()).unwrap();
            let la = versions(&fw);
            let ecarts: Vec<_> = reference.keys().chain(la.keys()).filter(|k| reference.get(k) != la.get(k)).collect();
            println!("{puce}-{radio} version={:?} sections={} ecarts={ecarts:x?}", fw.version, fw.sections[0].len());
            assert_eq!(fw.version.0, ax200.version.0, "la generation 77 du protocole");
            assert!(ecarts.is_empty() || radio == "jf", "le Wi-Fi 6 des portables est celui de l'AX200, commande pour commande");
            assert!(!ecarts.iter().any(|k| employee(k)), "{puce}-{radio}");
            for bit in [2, 12, 40, 48] { assert_eq!(fw.capa_active(bit), ax200.capa_active(bit), "{puce}-{radio} capacite {bit}"); }
            assert!(fw.iml.is_none(), "context info de deuxieme generation");
            let d = ctxt::sections_regulieres(&fw);
            assert!(!d.lmac.is_empty() && !d.umac.is_empty() && d.lmac.len().max(d.umac.len()).max(d.paging.len()) <= MAX_DRAM_ENTRY as usize);
        }
    }
}
