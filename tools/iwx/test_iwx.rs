//! Banc hote du pilote iwx (AX200) : analyse du firmware contre le VRAI fichier
//! et machines a etats contre un NIC simule.
//!     BO_FW_IWX=/chemin/iwlwifi-cc-a0-77.ucode rustc --edition 2021 --test -o /tmp/iwx tools/iwx/test_iwx.rs && BO_FW_IWX=... /tmp/iwx
#[path = "../../src/drivers/network/iwx/fw.rs"]
mod fw;
#[path = "../../src/drivers/network/iwx/regs.rs"]
mod regs;
#[path = "../../src/drivers/network/iwx/hw.rs"]
mod hw;
#[path = "../../src/drivers/network/iwx/ctxt.rs"]
mod ctxt;
#[path = "../../src/drivers/network/iwx/cmd.rs"]
mod cmd;
#[path = "../../src/drivers/network/iwx/proto.rs"]
mod proto;
#[path = "../../src/drivers/network/iwx/nvm.rs"]
mod nvm;
#[path = "../../src/drivers/network/iwx/scan.rs"]
mod scan;
#[path = "../../src/drivers/network/iwx/moteur.rs"]
mod moteur;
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
                    let bit = if self.erreur_fw { CSR_INT_BIT_SW_ERR } else if self.pas_d_alive { 0 } else { CSR_INT_BIT_ALIVE };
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
    let c = proto::phy_config(0x0033_0018, Calibration { flow_trigger: 7, event_trigger: 9 });
    assert_eq!((c.groupe, c.opcode), (0, 0x6a), "groupe 0 : partira dans LONG_GROUP");
    assert_eq!(c.charge, [0x18, 0, 0x33, 0, 9, 0, 0, 0, 7, 0, 0, 0], "phy_cfg, event_trigger, flow_trigger");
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
    assert_eq!(s.init_complete(), proto::Action::Envoyer(proto::NB_CONFIG));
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

fn moteur_sim(lire_nvm: bool) -> moteur::Moteur<Simule> {
    let mut b = Simule::default();
    b.reg.insert(CSR_HW_REV, 0x340);
    // Adresse MAC en fusibles OTP : 00:11:22:33:44:55 (mot 0 = octets inverses par groupe de 4).
    b.reg.insert(nvm::MAC_OTP0, 0x3022_1100);
    b.reg.insert(nvm::MAC_OTP1, 0x0000_5544);
    moteur::Moteur::new(Nic::new(b), cmd::Dma { tfd_phys: 0x10_0000, emplacements_phys: 0x20_0000, grand_phys: 0x30_0000 },
        0x4000_0000, lire_nvm, Calibration::default(), 0x1234, true)
}

fn paquet(opcode: u8, groupe: u8, idx: u8, notif: bool, charge: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; 8 + charge.len()];
    p[0..4].copy_from_slice(&((4 + charge.len()) as u32).to_le_bytes());
    p[4] = opcode; p[5] = groupe; p[6] = idx; p[7] = if notif { 0x80 } else { 0 };
    p[8..].copy_from_slice(charge);
    p
}

/// Le « firmware » depose des paquets dans le tampon suivant et leve l'interruption.
fn depose(m: &mut moteur::Moteur<Simule>, paquets: &[Vec<u8>]) {
    let i = m.rx.cur;
    let tampon = &mut m.rx.tampons[i * moteur::TAILLE_RB..(i + 1) * moteur::TAILLE_RB];
    tampon.fill(0);
    let mut off = 0;
    for p in paquets {
        tampon[off..off + p.len()].copy_from_slice(p);
        off += (p.len() + 63) / 64 * 64;
    }
    m.rx.etat[0..2].copy_from_slice(&((i as u16 + 1) % moteur::NB_RB as u16).to_le_bytes());
    *m.nic.bus.reg.entry(CSR_INT).or_insert(0) |= CSR_INT_BIT_FH_RX;
}

fn alive_ok() -> Vec<u8> { let mut c = vec![0u8; 28]; c[0..2].copy_from_slice(&(ALIVE_STATUS_OK as u16).to_le_bytes()); c }

fn nvm_reponse() -> Vec<u8> {
    let mut r = vec![0u8; nvm::TAILLE_REPONSE_V4];
    r[8..12].copy_from_slice(&(nvm::SKU_BANDE_2_4 | nvm::SKU_BANDE_5_2 | nvm::SKU_11AX).to_le_bytes());
    r[12..16].copy_from_slice(&2u32.to_le_bytes());
    r[16..20].copy_from_slice(&2u32.to_le_bytes());
    r
}

fn nb_ecritures(m: &moteur::Moteur<Simule>, off: u32) -> usize { m.nic.bus.ecritures.iter().filter(|e| e.0 == off).count() }

#[test]
fn le_moteur_mene_alive_init_nvm_et_adresse_mac_de_bout_en_bout() {
    let mut m = moteur_sim(true);
    m.demarre_sequence(0x1_0000_0000).expect("demarrage");
    assert_eq!(m.pompe(), moteur::Evenement::AliveMateriel);
    assert_eq!(nb_ecritures(&m, RFH_Q0_FRBDCB_WIDX_TRG), 1, "descripteurs RX postes");
    // Le premier descripteur pointe le premier tampon, indice dans les 12 bits bas.
    assert_eq!(u64::from_le_bytes(m.rx.libres[8..16].try_into().unwrap()), (0x4000_0000u64 + 4096) | 1);
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    assert_eq!(m.pompe(), moteur::Evenement::Trames(1));
    assert_eq!(m.seq.phase, proto::Phase::InitEnvoyee);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 2, "INIT_EXTENDED_CFG + NVM_ACCESS_COMPLETE");
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, SYSTEM_GROUP as u8, 0, true, &[])]);
    m.pompe();
    assert_eq!(m.seq.phase, proto::Phase::NvmALire);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 3, "NVM_GET_INFO");
    // Reponse a la commande d'indice 2 (la troisieme).
    depose(&mut m, &[paquet(2, REGULATORY_AND_NVM_GROUP as u8, 2, false, &nvm_reponse())]);
    m.pompe();
    assert!(m.erreur.is_none(), "{:?}", m.erreur);
    assert_eq!(m.nvm.as_ref().unwrap().antennes_tx, 2);
    assert_eq!(m.mac, Some(nvm::retourne_adresse(0x3022_1100, 0x0000_5544)));
    assert_eq!(m.nic.verrous(), 0);
}

#[test]
fn le_moteur_enchaine_la_configuration_quand_la_nvm_n_est_pas_demandee() {
    let mut m = moteur_sim(false);
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    m.pompe();
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, SYSTEM_GROUP as u8, 0, true, &[])]);
    m.pompe();
    assert_eq!(m.seq.phase, proto::Phase::ConfigEnvoyee);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 5);
    // Les deux premieres commandes (idx 0, 1) sont acquittees, puis les trois de configuration.
    let reps: Vec<_> = (0..5u8).map(|i| paquet(0x58, 0, i, false, &[])).collect();
    depose(&mut m, &reps);
    assert_eq!(m.pompe(), moteur::Evenement::Trames(5));
    assert_eq!(m.seq.phase, proto::Phase::Pret);
    assert_eq!(m.cmd.en_file, 1, "la suite de configuration a envoye BT_CONFIG et attend sa reponse");
}

#[test]
fn le_moteur_rapporte_les_erreurs_firmware_et_un_alive_en_echec() {
    let mut m = moteur_sim(true);
    m.nic.bus.erreur_fw = true;
    m.demarre_sequence(0x1_0000_0000).unwrap();
    assert_eq!(m.pompe(), moteur::Evenement::Erreur("SW_ERR"));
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
    assert_eq!(m.rx.cur, 1);
    assert_eq!(m.nic.bus.ecritures.last().map(|e| e.0), Some(RFH_Q0_FRBDCB_WIDX_TRG));
    // Trame marquee invalide : ignoree.
    let i = m.rx.cur;
    m.rx.tampons[i * 4096..i * 4096 + 4].copy_from_slice(&FH_RSCSR_FRAME_INVALID.to_le_bytes());
    assert!(moteur::paquets_du_tampon(&m.rx.tampons[i * 4096..(i + 1) * 4096]).is_empty());
    assert_eq!(moteur::Rx::widx_apres(0), 504);
    assert_eq!(moteur::Rx::widx_apres(20), 16);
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
    let soc = scan::soc_config(false, 0, 0);
    assert_eq!((soc.groupe, soc.opcode, soc.charge), (2, 1, vec![1, 0, 0, 0, 0, 0, 0, 0]));
    let m = scan::mcc_update(*b"ZZ");
    assert_eq!((m.opcode, m.charge.len()), (0xc8, 28));
    assert_eq!(&m.charge[0..3], &[b'Z', b'Z', 0x10], "mcc = 'Z'<<8|'Z' en little endian, source GET_CURRENT");
    assert_eq!(scan::scan_cfg(4, 3, 3).charge[2], 0xff);
    assert_eq!(scan::scan_cfg(5, 3, 3).charge[2], 0);
    assert_eq!(scan::scan_cfg(5, 3, 3).charge[4..12], [3, 0, 0, 0, 3, 0, 0, 0]);
    assert_eq!(scan::power_table().charge, vec![0; 4]);
    assert_eq!(scan::beacon_filter_off().charge.len(), 56);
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

fn moteur_pret() -> moteur::Moteur<Simule> {
    let mut m = moteur_sim(false);
    m.demarre_sequence(0x1_0000_0000).unwrap();
    m.pompe();
    depose(&mut m, &[paquet(1, 0, 0, true, &alive_ok())]);
    m.pompe();
    depose(&mut m, &[paquet(INIT_COMPLETE_NOTIF as u8, SYSTEM_GROUP as u8, 0, true, &[])]);
    m.pompe();
    let reps: Vec<_> = (0..5u8).map(|i| paquet(0x58, 0, i, false, &[])).collect();
    depose(&mut m, &reps);
    m.pompe();
    m
}

#[test]
fn la_suite_de_configuration_s_enchaine_une_commande_a_la_fois_jusqu_a_config_complete() {
    let mut m = moteur_pret();
    assert_eq!(m.seq.phase, proto::Phase::Pret);
    assert!(!m.config_complete);
    let avant = nb_ecritures(&m, HBUS_TARG_WRPTR);
    assert_eq!(avant, 6, "2 init + 3 config + BT_CONFIG");
    // BT, SOC, POWER, MCC (LAR), SCAN_CFG, BEACON : six commandes, indices 5..10.
    for i in 5..11u8 {
        assert!(!m.config_complete);
        depose(&mut m, &[paquet(0x99, 0, i, false, &[0, 0, 0, 0])]);
        m.pompe();
    }
    assert!(m.config_complete, "erreur={:?}", m.erreur);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 11);
    assert_eq!(m.statuts.len(), 6);
    assert!(m.statuts.iter().all(|&(_, s)| s == 0));
}

#[test]
fn un_scan_collecte_les_balises_puis_s_arrete_a_la_notification_de_fin() {
    let mut m = moteur_pret();
    assert_eq!(m.lance_scan(b"").err(), Some("configuration du firmware incomplete"));
    for i in 5..11u8 {
        depose(&mut m, &[paquet(0x99, 0, i, false, &[0, 0, 0, 0])]);
        m.pompe();
    }
    m.mac = Some([2, 0, 0, 0, 0, 1]);
    m.lance_scan(b"").unwrap();
    assert!(m.scan_en_cours);
    assert_eq!(nb_ecritures(&m, HBUS_TARG_WRPTR), 12);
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
