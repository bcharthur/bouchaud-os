// SPDX-License-Identifier: ISC AND BSD-3-Clause
// Derive d'OpenBSD if_iwx.c (ISC) et if_iwxreg.h (Intel, BSD-3-Clause) : voir THIRD_PARTY_LICENSES/.
//! Couche materielle de l'AX200 (famille 22000) : acces aux registres, reveil de
//! la carte, chargement du firmware par « context info » (BOUCHAUD_IWX_HW_V1).
//!
//! Generique sur un `Bus` (acces aux registres + delais) : le pilote reel
//! branche le BAR0 mappe (MMIO), les tests branchent un NIC SIMULE
//! (`tools/iwx/test_iwx.rs`) qui reproduit les poignees de main du materiel
//! (NIC_READY, MAC_CLOCK_READY, acces MAC, ALIVE) et leurs defaillances.
//!
//! # Provenance
//!
//! Adapte de `if_iwx.c` d'OpenBSD (Copyright (c) 2014, 2016 genua gmbh,
//! Stefan Sperling ; licence ISC) : `iwx_poll_bit`, `iwx_nic_lock/unlock`,
//! `iwx_{read,write}_prph`, `iwx_write_mem`, `iwx_set_hw_ready`,
//! `iwx_prepare_card_hw`, `iwx_clear_persistence_bit`, `iwx_sw_reset`,
//! `iwx_apm_init`, `iwx_start_hw`, `iwx_nic_config`, `iwx_nic_init`,
//! `iwx_ctxt_info_init`. Les constantes viennent de `regs.rs` (generees).

extern crate alloc;
use alloc::vec::Vec;
use super::carte::Horloge;
use super::regs::*;

/// Acces aux registres du NIC et aux delais.
pub trait Bus {
    fn lit32(&mut self, o: u32) -> u32;
    fn ecrit32(&mut self, o: u32, v: u32);
    fn ecrit8(&mut self, o: u32, v: u8);
    /// Attente de `us` microsecondes (le simulateur avance son horloge).
    fn attend_us(&mut self, us: u32);
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ErreurHw {
    /// La carte ne devient pas « prete » (NIC_READY).
    CartePasPrete,
    /// L'horloge MAC ne se stabilise pas.
    HorlogeMac,
    /// Acces aux registres internes refuse.
    AccesNic,
    /// Le bit de persistance ne peut pas etre efface (WFPM protege).
    Persistance,
    /// Le firmware n'a pas signale ALIVE.
    PasDAlive,
    /// Erreur materielle ou logicielle signalee par le firmware pendant le chargement.
    ErreurFirmware { csr_int: u32 },
}

pub const DELAI_PRET_US: u32 = 150_000;
const DIVERS_HW_READY_TIMEOUT: u32 = 50;

pub struct Nic<B: Bus> {
    pub bus: B,
    verrous: u32,
    /// Revision materielle lue dans CSR_HW_REV.
    pub hw_rev: u32,
    pub phy_cfg: u32,
    /// La moitie numerique est dans le chipset (`carte::Carte::integree`).
    pub integree: Option<Horloge>,
}

#[inline]
fn famille_ax200_masque_prph() -> u32 {
    0x000f_ffff
}

impl<B: Bus> Nic<B> {
    pub fn new(bus: B) -> Self {
        Nic { bus, verrous: 0, hw_rev: 0, phy_cfg: 0, integree: None }
    }

    pub fn definit_bits(&mut self, o: u32, bits: u32) {
        let v = self.bus.lit32(o);
        self.bus.ecrit32(o, v | bits);
    }

    pub fn efface_bits(&mut self, o: u32, bits: u32) {
        let v = self.bus.lit32(o);
        self.bus.ecrit32(o, v & !bits);
    }

    /// `iwx_poll_bit` : `true` si `(reg & masque) == (bits & masque)` avant `timo` us.
    pub fn attend_bit(&mut self, reg: u32, bits: u32, masque: u32, mut timo: u32) -> bool {
        loop {
            if self.bus.lit32(reg) & masque == bits & masque {
                return true;
            }
            if timo < 10 {
                return false;
            }
            timo -= 10;
            self.bus.attend_us(10);
        }
    }

    // --- Verrou d'acces aux registres internes (« NIC lock ») ----------------

    pub fn nic_lock(&mut self) -> Result<(), ErreurHw> {
        if self.verrous > 0 {
            self.verrous += 1;
            return Ok(());
        }
        self.definit_bits(CSR_GP_CNTRL, CSR_GP_CNTRL_REG_FLAG_MAC_ACCESS_REQ);
        self.bus.attend_us(2);
        let masque = CSR_GP_CNTRL_REG_FLAG_MAC_CLOCK_READY | CSR_GP_CNTRL_REG_FLAG_GOING_TO_SLEEP;
        if self.attend_bit(CSR_GP_CNTRL, CSR_GP_CNTRL_REG_VAL_MAC_ACCESS_EN, masque, 150_000) {
            self.verrous = 1;
            Ok(())
        } else {
            Err(ErreurHw::AccesNic)
        }
    }

    pub fn nic_unlock(&mut self) {
        if self.verrous > 0 {
            self.verrous -= 1;
            if self.verrous == 0 {
                self.efface_bits(CSR_GP_CNTRL, CSR_GP_CNTRL_REG_FLAG_MAC_ACCESS_REQ);
            }
        }
    }

    pub fn verrous(&self) -> u32 {
        self.verrous
    }

    // --- Registres internes (periph) et memoire du firmware --------------------

    pub fn lit_prph_sans_verrou(&mut self, adresse: u32) -> u32 {
        self.bus.ecrit32(HBUS_TARG_PRPH_RADDR, (adresse & famille_ax200_masque_prph()) | (3 << 24));
        self.bus.lit32(HBUS_TARG_PRPH_RDAT)
    }

    pub fn ecrit_prph_sans_verrou(&mut self, adresse: u32, v: u32) {
        self.bus.ecrit32(HBUS_TARG_PRPH_WADDR, (adresse & famille_ax200_masque_prph()) | (3 << 24));
        self.bus.ecrit32(HBUS_TARG_PRPH_WDAT, v);
    }

    /// Lecture sous verrou : le verrou DOIT etre tenu.
    pub fn lit_prph(&mut self, adresse: u32) -> Result<u32, ErreurHw> {
        if self.verrous == 0 {
            return Err(ErreurHw::AccesNic);
        }
        Ok(self.lit_prph_sans_verrou(adresse))
    }

    pub fn ecrit_prph(&mut self, adresse: u32, v: u32) -> Result<(), ErreurHw> {
        if self.verrous == 0 {
            return Err(ErreurHw::AccesNic);
        }
        self.ecrit_prph_sans_verrou(adresse, v);
        Ok(())
    }

    /// Ecrit `mots` dans la memoire du NIC a `adresse` (l'adresse s'incremente seule).
    pub fn ecrit_mem(&mut self, adresse: u32, mots: &[u32]) -> Result<(), ErreurHw> {
        self.nic_lock()?;
        self.bus.ecrit32(HBUS_TARG_MEM_WADDR, adresse);
        for m in mots {
            self.bus.ecrit32(HBUS_TARG_MEM_WDAT, *m);
        }
        self.nic_unlock();
        Ok(())
    }

    /// Lit `n` mots de la memoire du NIC a `adresse` (l'adresse s'incremente seule).
    pub fn lit_mem(&mut self, adresse: u32, n: usize) -> Result<Vec<u32>, ErreurHw> {
        self.nic_lock()?;
        self.bus.ecrit32(HBUS_TARG_MEM_RADDR, adresse);
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.bus.lit32(HBUS_TARG_MEM_RDAT));
        }
        self.nic_unlock();
        Ok(v)
    }

    // --- Reveil de la carte ------------------------------------------------

    pub fn hw_pret(&mut self) -> bool {
        self.definit_bits(CSR_HW_IF_CONFIG_REG, CSR_HW_IF_CONFIG_REG_BIT_NIC_READY);
        let pret = self.attend_bit(CSR_HW_IF_CONFIG_REG, CSR_HW_IF_CONFIG_REG_BIT_NIC_READY,
            CSR_HW_IF_CONFIG_REG_BIT_NIC_READY, DIVERS_HW_READY_TIMEOUT);
        if pret {
            self.definit_bits(CSR_MBOX_SET_REG, CSR_MBOX_SET_REG_OS_ALIVE);
        }
        pret
    }

    pub fn prepare_carte(&mut self) -> Result<(), ErreurHw> {
        if self.hw_pret() {
            return Ok(());
        }
        self.definit_bits(CSR_DBG_LINK_PWR_MGMT_REG, CSR_RESET_LINK_PWR_MGMT_DISABLED);
        self.bus.attend_us(1000);
        let mut t = 0u32;
        for _ in 0..10 {
            self.definit_bits(CSR_HW_IF_CONFIG_REG, CSR_HW_IF_CONFIG_REG_PREPARE);
            loop {
                if self.hw_pret() {
                    return Ok(());
                }
                self.bus.attend_us(200);
                t += 200;
                if t >= DELAI_PRET_US {
                    break;
                }
            }
            self.bus.attend_us(25_000);
        }
        Err(ErreurHw::CartePasPrete)
    }

    /// Efface le bit de persistance de la famille 22000 (sinon le firmware ne
    /// repart pas d'un etat propre).
    pub fn efface_persistance(&mut self) -> Result<(), ErreurHw> {
        let hpm = self.lit_prph_sans_verrou(HPM_DEBUG);
        if hpm != 0xa5a5_a5a0 && hpm & PERSISTENCE_BIT != 0 {
            let wprot = self.lit_prph_sans_verrou(PREG_PRPH_WPROT_22000);
            if wprot & PREG_WFPM_ACCESS != 0 {
                return Err(ErreurHw::Persistance);
            }
            self.ecrit_prph_sans_verrou(HPM_DEBUG, hpm & !PERSISTENCE_BIT);
        }
        Ok(())
    }

    pub fn reset_logiciel(&mut self) {
        self.definit_bits(CSR_RESET, CSR_RESET_REG_FLAG_SW_RESET);
        self.bus.attend_us(5000);
    }

    /// `iwx_apm_init` : sortie de D0U vers D0A, horloge MAC stable.
    pub fn apm_init(&mut self) -> Result<(), ErreurHw> {
        self.definit_bits(CSR_GIO_CHICKEN_BITS, CSR_GIO_CHICKEN_BITS_REG_BIT_L1A_NO_L0S_RX);
        self.definit_bits(CSR_DBG_HPET_MEM_REG, CSR_DBG_HPET_MEM_REG_VAL);
        self.definit_bits(CSR_HW_IF_CONFIG_REG, CSR_HW_IF_CONFIG_REG_BIT_HAP_WAKE_L1A);
        // L0s toujours desactive : instable avec ces puces (commentaire d'origine).
        self.definit_bits(CSR_GIO_REG, CSR_GIO_REG_VAL_L0S_DISABLED);
        self.definit_bits(CSR_GP_CNTRL, CSR_GP_CNTRL_REG_FLAG_INIT_DONE);
        let pret = CSR_GP_CNTRL_REG_FLAG_MAC_CLOCK_READY;
        if !self.attend_bit(CSR_GP_CNTRL, pret, pret, 25_000) {
            return Err(ErreurHw::HorlogeMac);
        }
        Ok(())
    }

    /// `iwx_force_power_gating` : une puce integree doit perdre son alimentation une
    /// fois, sinon elle garde l'etat que le micrologiciel lui a laisse.
    fn coupe_l_alimentation(&mut self) -> Result<(), ErreurHw> {
        self.nic_lock()?;
        for (pose, retire) in [(HPM_HIPM_GEN_CFG_CR_FORCE_ACTIVE, 0), (HPM_HIPM_GEN_CFG_CR_PG_EN | HPM_HIPM_GEN_CFG_CR_SLP_EN, 0), (0, HPM_HIPM_GEN_CFG_CR_FORCE_ACTIVE)] {
            let v = self.lit_prph_sans_verrou(HPM_HIPM_GEN_CFG);
            self.ecrit_prph_sans_verrou(HPM_HIPM_GEN_CFG, (v | pose) & !retire);
            self.bus.attend_us(20);
        }
        self.nic_unlock();
        Ok(())
    }

    /// `iwx_start_hw` (famille 22000).
    pub fn demarre(&mut self) -> Result<(), ErreurHw> {
        self.prepare_carte()?;
        self.efface_persistance()?;
        self.reset_logiciel();
        if self.integree.is_some() {
            self.definit_bits(CSR_GP_CNTRL, CSR_GP_CNTRL_REG_FLAG_INIT_DONE);
            self.bus.attend_us(20);
            let pret = CSR_GP_CNTRL_REG_FLAG_MAC_CLOCK_READY;
            if !self.attend_bit(CSR_GP_CNTRL, pret, pret, 25_000) { return Err(ErreurHw::HorlogeMac); }
            self.coupe_l_alimentation()?;
            self.reset_logiciel();
        }
        self.apm_init()?;
        self.passe_en_msi();
        self.hw_rev = self.bus.lit32(CSR_HW_REV);
        Ok(())
    }

    /// `iwx_conf_msix_hw` sans MSI-X : l'AX200 demarre en MSI-X, ou les causes
    /// (dont ALIVE) n'apparaissent pas dans `CSR_INT`, que le moteur scrute.
    /// Comme OpenBSD, un verrou refuse n'arrete pas le demarrage.
    fn passe_en_msi(&mut self) {
        if self.nic_lock().is_ok() {
            self.ecrit_prph_sans_verrou(UREG_CHICK, UREG_CHICK_MSI_ENABLE);
            self.nic_unlock();
        }
    }

    /// `iwx_nic_config` : revision MAC et configuration radio du firmware.
    pub fn nic_config(&mut self) {
        let rev = if self.integree.is_some() { super::carte::revision(self.hw_rev) } else { self.hw_rev };
        let phy = self.phy_cfg;
        let (type_, step, dash) = ((phy >> 0) & 0xfff, (phy >> 12) & 3, (phy >> 14) & 3);
        let mut reg = ((rev & 0xC) >> 2) << CSR_HW_IF_CONFIG_REG_POS_MAC_STEP;
        reg |= (rev & 3) << CSR_HW_IF_CONFIG_REG_POS_MAC_DASH;
        reg |= type_ << CSR_HW_IF_CONFIG_REG_POS_PHY_TYPE;
        reg |= step << CSR_HW_IF_CONFIG_REG_POS_PHY_STEP;
        reg |= dash << CSR_HW_IF_CONFIG_REG_POS_PHY_DASH;
        let masque = CSR_HW_IF_CONFIG_REG_MSK_MAC_DASH | CSR_HW_IF_CONFIG_REG_MSK_MAC_STEP
            | CSR_HW_IF_CONFIG_REG_MSK_PHY_STEP | CSR_HW_IF_CONFIG_REG_MSK_PHY_DASH
            | CSR_HW_IF_CONFIG_REG_MSK_PHY_TYPE | CSR_HW_IF_CONFIG_REG_BIT_RADIO_SI
            | CSR_HW_IF_CONFIG_REG_BIT_MAC_SI;
        let v = self.bus.lit32(CSR_HW_IF_CONFIG_REG);
        self.bus.ecrit32(CSR_HW_IF_CONFIG_REG, (v & !masque) | reg);
    }

    /// `iwx_nic_init` (hors anneaux, que le firmware configure lui-meme).
    pub fn nic_init(&mut self) -> Result<(), ErreurHw> {
        self.apm_init()?;
        self.nic_config();
        self.bus.ecrit8(CSR_INT_COALESCING, 0x40);
        self.definit_bits(CSR_MAC_SHADOW_REG_CTRL, 0x800f_ffff);
        Ok(())
    }

    /// Declenche l'auto-chargement du firmware : adresse du context info,
    /// LTR, puis `UREG_CPU_INIT_RUN`.
    pub fn lance_firmware(&mut self, ctxt_info_phys: u64) -> Result<(), ErreurHw> {
        self.bus.ecrit32(CSR_CTXT_INFO_BA, ctxt_info_phys as u32);
        self.bus.ecrit32(CSR_CTXT_INFO_BA + 4, (ctxt_info_phys >> 32) as u32);
        self.nic_lock()?;
        // LTR : ~250 us pour contourner les latences du demarrage ; le firmware
        // le reinitialise plus tard.
        if self.integree.is_some() {
            self.ecrit_prph_sans_verrou(HPM_MAC_LTR_CSR, HPM_MAC_LRT_ENABLE_ALL);
            self.ecrit_prph_sans_verrou(HPM_UMAC_LTR, ltr_demarrage());
        } else {
            self.bus.ecrit32(CSR_LTR_LONG_VAL_AD, ltr_demarrage());
        }
        let r = self.ecrit_prph(UREG_CPU_INIT_RUN, 1);
        self.nic_unlock();
        r
    }

    /// Attend ALIVE (le firmware se signale par CSR_INT) jusqu'a `timo_us`.
    pub fn attend_alive(&mut self, timo_us: u32) -> Result<(), ErreurHw> {
        let mut t = 0;
        loop {
            let v = self.bus.lit32(CSR_INT);
            if v & CSR_INT_BIT_ALIVE != 0 {
                self.bus.ecrit32(CSR_INT, CSR_INT_BIT_ALIVE);
                return Ok(());
            }
            if v & (CSR_INT_BIT_SW_ERR | CSR_INT_BIT_HW_ERR) != 0 {
                return Err(ErreurHw::ErreurFirmware { csr_int: v });
            }
            if t >= timo_us {
                return Err(ErreurHw::PasDAlive);
            }
            self.bus.attend_us(1000);
            t += 1000;
        }
    }
}

/// Valeur LTR de demarrage (`iwx_set_ltr`).
pub fn ltr_demarrage() -> u32 {
    CSR_LTR_LONG_VAL_AD_NO_SNOOP_REQ
        | ((CSR_LTR_LONG_VAL_AD_SCALE_USEC << CSR_LTR_LONG_VAL_AD_NO_SNOOP_SCALE_SHIFT)
            & CSR_LTR_LONG_VAL_AD_NO_SNOOP_SCALE_MASK)
        | ((250 << CSR_LTR_LONG_VAL_AD_NO_SNOOP_VAL_SHIFT) & CSR_LTR_LONG_VAL_AD_NO_SNOOP_VAL_MASK)
        | CSR_LTR_LONG_VAL_AD_SNOOP_REQ
        | ((CSR_LTR_LONG_VAL_AD_SCALE_USEC << CSR_LTR_LONG_VAL_AD_SNOOP_SCALE_SHIFT)
            & CSR_LTR_LONG_VAL_AD_SNOOP_SCALE_MASK)
        | (250 & CSR_LTR_LONG_VAL_AD_SNOOP_VAL)
}
