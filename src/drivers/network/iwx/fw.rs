// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Analyse du firmware iwlwifi (format TLV) pour l'Intel AX200
//! (BOUCHAUD_IWX_FW_V1). PUR : aucun acces materiel, verifie sur l'hote contre
//! le vrai `iwlwifi-cc-a0-77.ucode`.
//!
//! # Provenance
//!
//! Adapte de `iwx_read_firmware()` et `iwx_firmware_store_section()` du pilote
//! OpenBSD `if_iwx.c` (Copyright (c) 2014, 2016 genua gmbh <info@genua.de>,
//! Stefan Sperling ; Copyright (c) 2014 Fixup Software Ltd. ; licence ISC) et
//! des constantes de `if_iwxreg.h` (Intel Corporation, BSD / ISC). Reecriture
//! en Rust, indices de TLV identiques. Difference voulue : un type de TLV
//! inconnu est IGNORE (le pilote OpenBSD le refuse) pour accepter les
//! firmwares plus recents sans recompiler. Notice :
//! `THIRD_PARTY_NOTICES.md`.
//!
//! Le firmware lui-meme (licence « Redistributable-iwlwifi_firmware », Intel)
//! n'est PAS dans le depot : `tools/lab/prepare-firmware-wifi-bt.py` le depose
//! sur le disque de donnees.

extern crate alloc;
use alloc::vec::Vec;

pub const MAGIC: u32 = 0x0a4c5749; // "IWL\n"
pub const SECTIONS_MAX: usize = 69;
pub const NB_API: usize = 128;
pub const NB_CAPA: usize = 128;
pub const CANAUX_SCAN_DEFAUT: u32 = 40;
pub const CANAUX_SCAN_MAX: u32 = 67;
/// Bit de controle de cache dans les adresses de debogage du firmware.
pub const ADDR_CACHE_CONTROL: u32 = 0xC000_0000;

// Types de TLV (if_iwxreg.h).
pub mod tlv {
    pub const PROBE_MAX_LEN: u32 = 6;
    pub const PAN: u32 = 7;
    pub const FLAGS: u32 = 18;
    pub const SEC_RT: u32 = 19;
    pub const SEC_INIT: u32 = 20;
    pub const SEC_WOWLAN: u32 = 21;
    pub const DEF_CALIB: u32 = 22;
    pub const PHY_SKU: u32 = 23;
    pub const NUM_OF_CPU: u32 = 27;
    pub const CSCHEME: u32 = 28;
    pub const API_CHANGES_SET: u32 = 29;
    pub const ENABLED_CAPABILITIES: u32 = 30;
    pub const N_SCAN_CHANNELS: u32 = 31;
    pub const PAGING: u32 = 32;
    pub const SEC_RT_USNIFFER: u32 = 34;
    pub const FW_VERSION: u32 = 36;
    pub const CMD_VERSIONS: u32 = 48;
    pub const IML: u32 = 52;
    pub const UMAC_DEBUG_ADDRS: u32 = 54;
    pub const LMAC_DEBUG_ADDRS: u32 = 55;
    pub const PNVM_DATA: u32 = 74;
}

/// Image de firmware : regulier, initial (calibration), wowlan, usniffer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TypeImage {
    Regulier = 0,
    Init = 1,
    Wow = 2,
    Usniffer = 3,
}
pub const NB_TYPES: usize = 4;

/// Une section : adresse de chargement dans le NIC, et sa place dans le fichier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub adresse: u32,
    pub debut: usize,
    pub longueur: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Calibration {
    pub flow_trigger: u32,
    pub event_trigger: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionCommande {
    pub groupe: u8,
    pub commande: u8,
    pub version_commande: u8,
    pub version_notif: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurFw {
    /// Fichier trop court ou premiere ecriture non nulle.
    Invalide,
    /// Magie absente.
    Magie,
    /// Un TLV deborde du fichier.
    Tronque { type_tlv: u32 },
    /// Un TLV a une taille impossible pour son type.
    Taille { type_tlv: u32 },
    /// Trop de sections pour un meme type.
    TropDeSections,
    /// Valeur hors limite (canaux, nombre de CPU, index d'API).
    Borne { type_tlv: u32 },
}

pub struct Firmware {
    pub donnees: Vec<u8>,
    pub version: (u8, u8, u8),
    pub flags: u32,
    pub api: [u32; NB_API / 32],
    pub capa: [u32; NB_CAPA / 32],
    pub sections: [Vec<Section>; NB_TYPES],
    pub calib: [Calibration; NB_TYPES],
    pub phy_sku: u32,
    pub canaux_scan: u32,
    pub probe_max_len: u32,
    pub versions_commandes: Vec<VersionCommande>,
    pub iml: Option<(usize, usize)>,
    pub pnvm: Option<(usize, usize)>,
    pub umac_erreurs: u32,
    pub lmac_erreurs: u32,
    pub nb_cpu: u32,
}

fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

impl Firmware {
    /// Analyse un fichier `.ucode` complet.
    pub fn analyse(donnees: Vec<u8>) -> Result<Firmware, ErreurFw> {
        // En-tete : 4 octets nuls, magie, nom (64), version (4), ... = 88 octets
        // jusqu'a `data` (struct iwx_tlv_ucode_header : zero, magic, human_readable[64], ver, build, ignore u64).
        const ENTETE: usize = 4 + 4 + 64 + 4 + 4 + 8;
        if donnees.len() < ENTETE || u32le(&donnees, 0) != 0 {
            return Err(ErreurFw::Invalide);
        }
        if u32le(&donnees, 4) != MAGIC {
            return Err(ErreurFw::Magie);
        }
        let ver = u32le(&donnees, 72);
        let mut fw = Firmware {
            version: ((ver >> 24) as u8, (ver >> 16) as u8, (ver >> 8) as u8),
            flags: 0,
            api: [0; NB_API / 32],
            capa: [0; NB_CAPA / 32],
            sections: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            calib: [Calibration::default(); NB_TYPES],
            phy_sku: 0,
            canaux_scan: CANAUX_SCAN_DEFAUT,
            probe_max_len: 0,
            versions_commandes: Vec::new(),
            iml: None,
            pnvm: None,
            umac_erreurs: 0,
            lmac_erreurs: 0,
            nb_cpu: 1,
            donnees: Vec::new(),
        };
        let mut i = ENTETE;
        while donnees.len() - i >= 8 {
            let (type_tlv, lg) = (u32le(&donnees, i + 4 - 4), u32le(&donnees, i + 4) as usize);
            let debut = i + 8;
            if donnees.len() - debut < lg {
                return Err(ErreurFw::Tronque { type_tlv });
            }
            let v = &donnees[debut..debut + lg];
            let taille = |n: usize| if lg != n { Err(ErreurFw::Taille { type_tlv }) } else { Ok(()) };
            match type_tlv {
                tlv::PROBE_MAX_LEN => {
                    if lg < 4 { return Err(ErreurFw::Taille { type_tlv }); }
                    fw.probe_max_len = u32le(v, 0);
                }
                tlv::PAN => taille(0)?,
                tlv::FLAGS => {
                    if lg < 4 { return Err(ErreurFw::Taille { type_tlv }); }
                    fw.flags = u32le(v, 0);
                }
                tlv::NUM_OF_CPU => {
                    taille(4)?;
                    fw.nb_cpu = u32le(v, 0);
                    if !(1..=2).contains(&fw.nb_cpu) { return Err(ErreurFw::Borne { type_tlv }); }
                }
                tlv::SEC_RT => fw.section(TypeImage::Regulier, v, debut)?,
                tlv::SEC_INIT => fw.section(TypeImage::Init, v, debut)?,
                tlv::SEC_WOWLAN => fw.section(TypeImage::Wow, v, debut)?,
                tlv::SEC_RT_USNIFFER => fw.section(TypeImage::Usniffer, v, debut)?,
                tlv::DEF_CALIB => {
                    taille(12)?;
                    let t = u32le(v, 0) as usize;
                    if t >= NB_TYPES { return Err(ErreurFw::Borne { type_tlv }); }
                    fw.calib[t] = Calibration { flow_trigger: u32le(v, 4), event_trigger: u32le(v, 8) };
                }
                tlv::PHY_SKU => { taille(4)?; fw.phy_sku = u32le(v, 0); }
                tlv::API_CHANGES_SET => {
                    taille(8)?;
                    let idx = u32le(v, 0) as usize;
                    if idx >= NB_API / 32 { return Err(ErreurFw::Borne { type_tlv }); }
                    fw.api[idx] |= u32le(v, 4);
                }
                tlv::ENABLED_CAPABILITIES => {
                    taille(8)?;
                    let idx = u32le(v, 0) as usize;
                    if idx >= NB_CAPA / 32 { return Err(ErreurFw::Borne { type_tlv }); }
                    fw.capa[idx] |= u32le(v, 4);
                }
                tlv::N_SCAN_CHANNELS => {
                    taille(4)?;
                    fw.canaux_scan = u32le(v, 0);
                    if fw.canaux_scan > CANAUX_SCAN_MAX { return Err(ErreurFw::Borne { type_tlv }); }
                }
                tlv::FW_VERSION => {
                    taille(12)?;
                    fw.version = (u32le(v, 0) as u8, u32le(v, 4) as u8, u32le(v, 8) as u8);
                }
                tlv::UMAC_DEBUG_ADDRS => {
                    taille(8)?;
                    fw.umac_erreurs = u32le(v, 0) & !ADDR_CACHE_CONTROL;
                }
                tlv::LMAC_DEBUG_ADDRS => {
                    taille(32)?;
                    fw.lmac_erreurs = u32le(v, 0) & !ADDR_CACHE_CONTROL;
                }
                tlv::IML => fw.iml = Some((debut, lg)),
                tlv::PNVM_DATA => {
                    if fw.pnvm.is_none() { fw.pnvm = Some((debut, lg)); }
                }
                tlv::CMD_VERSIONS => {
                    for e in v.chunks_exact(4) {
                        fw.versions_commandes.push(VersionCommande {
                            groupe: e[1] , commande: e[0], version_commande: e[2], version_notif: e[3],
                        });
                    }
                }
                // Inconnu ou sans usage ici : ignore (voir l'en-tete).
                _ => {}
            }
            let avance = (lg + 3) & !3;
            if avance > donnees.len() - debut {
                break; // bourrage final absent
            }
            i = debut + avance;
        }
        fw.donnees = donnees;
        Ok(fw)
    }

    fn section(&mut self, t: TypeImage, v: &[u8], debut_tlv: usize) -> Result<(), ErreurFw> {
        if v.len() < 4 {
            return Err(ErreurFw::Taille { type_tlv: 0 });
        }
        let liste = &mut self.sections[t as usize];
        if liste.len() >= SECTIONS_MAX {
            return Err(ErreurFw::TropDeSections);
        }
        liste.push(Section { adresse: u32le(v, 0), debut: debut_tlv + 4, longueur: v.len() - 4 });
        Ok(())
    }

    /// Les octets d'une section.
    pub fn octets(&self, s: &Section) -> &[u8] {
        &self.donnees[s.debut..s.debut + s.longueur]
    }

    pub fn api_active(&self, bit: usize) -> bool {
        bit < NB_API && self.api[bit / 32] & (1 << (bit % 32)) != 0
    }

    pub fn capa_active(&self, bit: usize) -> bool {
        bit < NB_CAPA && self.capa[bit / 32] & (1 << (bit % 32)) != 0
    }

    /// Version d'une commande annoncee par le firmware (groupe, id), ou `defaut`.
    pub fn version_commande(&self, groupe: u8, commande: u8, defaut: u8) -> u8 {
        self.versions_commandes.iter()
            .find(|c| c.groupe == groupe && c.commande == commande)
            .map_or(defaut, |c| c.version_commande)
    }
}
