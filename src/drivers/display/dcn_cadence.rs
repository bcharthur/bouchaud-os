//! Frequence reelle de l'ecran, lue sur le generateur de temps (OTG) du
//! moteur d'affichage AMD (DCN 2.1 : Renoir, Lucienne, Cezanne).
//!
//! BOUCHAUD_DCN_CADENCE_V1
//!
//! Le GOP ne dit pas a quelle frequence l'ecran est balaye : Atelier composait
//! donc a 60 Hz « par hypothese ». L'OTG compte les images reellement emises
//! (`OTG_STATUS_FRAME_COUNT`, 24 bits). Deux changements de ce compteur,
//! dates par le TSC a une seconde d'intervalle environ, donnent la frequence
//! a quelques millioniemes pres -- 59,951 Hz n'est pas 60.
//!
//! LECTURE SEULE : aucun registre n'est ecrit. Les offsets sont ceux de Linux
//! (`asic_reg/dcn/dcn_2_1_0_offset.h`, licence MIT) deja employes par
//! `dcn_audio` sur le Trigkey. Le GOP reste le chemin d'affichage.

pub const OTG_H_TOTAL: usize = 0x1b2a;
pub const OTG_V_TOTAL: usize = 0x1b2f;
pub const OTG_CONTROL: usize = 0x1b41;
pub const OTG_STATUS_FRAME_COUNT: usize = 0x1b4c;
/// `OTG_CONTROL.OTG_CURRENT_MASTER_EN_STATE` : l'OTG balaye reellement.
pub const OTG_ACTIF: u32 = 1 << 16;
pub const MASQUE_COMPTEUR: u32 = 0x00ff_ffff;
/// Intervalle minimal entre les deux reperes.
pub const INTERVALLE_MIN_NS: u64 = 1_000_000_000;
/// Attente maximale d'un changement d'image (une image a 23 Hz : 43 ms).
pub const ATTENTE_FRONT_NS: u64 = 50_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repere {
    pub trame: u32,
    pub t_ns: u64,
}

/// Frequence en millihertz entre deux reperes pris chacun SUR un changement
/// d'image. Compteur de 24 bits : le debordement est gere.
pub fn frequence_mhz(a: Repere, b: Repere) -> Option<u64> {
    let images = (b.trame.wrapping_sub(a.trame) & MASQUE_COMPTEUR) as u128;
    let duree = b.t_ns.checked_sub(a.t_ns)? as u128;
    if images == 0 || duree == 0 {
        return None;
    }
    Some(((images * 1_000_000_000_000 + duree / 2) / duree) as u64)
}

/// Une frequence d'ecran credible : de 23 a 500 Hz.
pub fn plausible(mhz: u64) -> bool {
    (23_000..=500_000).contains(&mhz)
}

/// Horloge pixel deduite, en kHz : controle de coherence pour le journal.
/// Les registres `*_TOTAL` contiennent le total moins un.
pub fn horloge_pixel_khz(mhz: u64, h_total_reg: u32, v_total_reg: u32) -> u64 {
    let (h, v) = ((h_total_reg & 0x7fff) as u64 + 1, (v_total_reg & 0x7fff) as u64 + 1);
    mhz * h * v / 1_000_000
}

/// Phase depuis la ligne observee au changement du compteur physique.
pub fn phase_ligne_ns(ligne: u32, origine: u32, total: u32, periode: u64) -> Option<u64> {
    if total < 2 || total > 32768 || ligne >= total || origine >= total || periode == 0 {
        return None;
    }
    let distance = (ligne + total - origine) % total;
    periode.checked_mul(distance as u64).map(|d| d / total as u64)
}

#[cfg(not(test))]
mod materiel {
    use super::*;
    use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};
    use crate::drivers::dcn_audio::{otg_affichant, Registres};

    const RIEN: u8 = 0;
    const ARME: u8 = 1;
    const FINI: u8 = 2;
    // Réutiliser la projection MMIO permanente, sans relire PCI dans la boucle.
    static SORTIE:crate::kernel::sync::SpinLock<Option<(Registres,usize)>>=crate::kernel::sync::SpinLock::new(None);
    pub fn compteur()->Option<u32>{
        let (r,otg)=(*SORTIE.lock())?;
        let n=r.lis_otg(otg,OTG_STATUS_FRAME_COUNT);
        (n!=u32::MAX).then_some(n & MASQUE_COMPTEUR)
    }

    // DCN 2.1, OTG_STATUS_POSITION.OTG_VERT_COUNT (bits 0..14).
    const POSITION: usize = 0x1b4a;
    static ORIGINE: AtomicU64 = AtomicU64::new(u64::MAX);
    static LIGNES: AtomicU64 = AtomicU64::new(0);

    /// Une lecture par presentation, sans attendre le vblank. Rejeter une
    /// lecture interrompue, qui daterait la ligne au mauvais instant.
    pub fn front_recent(periode: u64) -> Option<u64> {
        let (r, otg) = (*SORTIE.lock())?;
        let debut = crate::kernel::timer::monotonic_ns();
        let pos = r.lis_otg(otg, POSITION);
        let fin = crate::kernel::timer::monotonic_ns();
        if pos == u32::MAX || fin.checked_sub(debut)? > 50_000 { return None; }
        let total = LIGNES.load(Ordering::Acquire) as u32;
        let origine = ORIGINE.load(Ordering::Relaxed) as u32;
        let phase = phase_ligne_ns(pos & 0x7fff, origine, total, periode)?;
        (debut + (fin - debut) / 2).checked_sub(phase)
    }

    static ETAT: AtomicU8 = AtomicU8::new(RIEN);
    static OTG: AtomicU64 = AtomicU64::new(0);
    static DEBUT_TRAME: AtomicU64 = AtomicU64::new(0);
    static DEBUT_NS: AtomicU64 = AtomicU64::new(0);
    static FRONT_NS: AtomicU64 = AtomicU64::new(0);
    pub fn dernier_front_ns()->u64 {FRONT_NS.load(Ordering::Acquire)}
    static FREQUENCE_MHZ: AtomicU64 = AtomicU64::new(0);

    /// Attend le prochain changement d'image (au plus `ATTENTE_FRONT_NS`).
    fn front(r: Registres, otg: usize) -> Option<Repere> {
        let lit = || r.lis_otg(otg, OTG_STATUS_FRAME_COUNT) & MASQUE_COMPTEUR;
        let maintenant = crate::kernel::timer::monotonic_ns;
        let limite = maintenant() + ATTENTE_FRONT_NS;
        let depart = lit();
        loop {
            let c = lit();
            if c != depart {
                return Some(Repere { trame: c, t_ns: maintenant() });
            }
            if maintenant() > limite {
                return None;
            }
            core::hint::spin_loop();
        }
    }

    /// Le mode de l'ecran a change : oublier la mesure et la refaire.
    pub fn oublie() {
        LIGNES.store(0, Ordering::Release);
        FREQUENCE_MHZ.store(0, Ordering::Relaxed);
        FRONT_NS.store(0, Ordering::Release);
        ETAT.store(RIEN, Ordering::Release);
    }

    /// Premier repere. Appele une fois par le compositeur ; sans AMD DCN 2.1
    /// ou sans OTG actif, ne fait rien. Cout : au plus une image d'attente.
    pub fn amorce() {
        if ETAT.load(Ordering::Acquire) != RIEN {
            return;
        }
        let Some(r) = Registres::ouvre() else { ETAT.store(FINI, Ordering::Release); return };
        let Some(otg) = otg_affichant(r) else {
            crate::serial_println!("BOUCHAUD_DCN_CADENCE verdict=aucune-sortie");
            ETAT.store(FINI, Ordering::Release);
            return;
        };
        if r.lis_otg(otg, OTG_CONTROL) & OTG_ACTIF == 0 {
            crate::serial_println!("BOUCHAUD_DCN_CADENCE otg={} verdict=otg-arrete", otg);
            ETAT.store(FINI, Ordering::Release);
            return;
        }
        let Some(d) = front(r, otg) else {
            crate::serial_println!("BOUCHAUD_DCN_CADENCE otg={} verdict=image-arretee", otg);
            ETAT.store(FINI, Ordering::Release);
            return;
        };
        *SORTIE.lock()=Some((r,otg));
        OTG.store(otg as u64, Ordering::Relaxed);
        DEBUT_TRAME.store(d.trame as u64, Ordering::Relaxed);
        DEBUT_NS.store(d.t_ns, Ordering::Relaxed);
        ETAT.store(ARME, Ordering::Release);
    }

    /// Second repere, une fois l'intervalle minimal ecoule : rend la frequence
    /// mesuree, UNE fois. Cout : au plus une image d'attente, une seule fois.
    pub fn mesure_si_prete(maintenant_ns: u64) -> Option<u64> {
        if ETAT.load(Ordering::Acquire) != ARME {
            return None;
        }
        let debut = Repere {
            trame: DEBUT_TRAME.load(Ordering::Relaxed) as u32,
            t_ns: DEBUT_NS.load(Ordering::Relaxed),
        };
        if maintenant_ns.saturating_sub(debut.t_ns) < INTERVALLE_MIN_NS {
            return None;
        }
        ETAT.store(FINI, Ordering::Release);
        let r = Registres::ouvre()?;
        let otg = OTG.load(Ordering::Relaxed) as usize;
        let fin = front(r, otg)?;
        let pos = r.lis_otg(otg, POSITION);
        let delai = crate::kernel::timer::monotonic_ns().saturating_sub(fin.t_ns);
        let mhz = frequence_mhz(debut, fin)?;
        let (h, v) = (r.lis_otg(otg, OTG_H_TOTAL), r.lis_otg(otg, OTG_V_TOTAL));
        let retenue = plausible(mhz);
        let total = (v & 0x7fff) + 1;
        if retenue && v != u32::MAX && pos != u32::MAX && (pos & 0x7fff) < total && delai <= 50_000 {
            ORIGINE.store((pos & 0x7fff) as u64, Ordering::Relaxed);
            LIGNES.store(total as u64, Ordering::Release);
            crate::serial_println!("BOUCHAUD_DCN_GRILLE origine={} lignes={} delai_ns={}", pos & 0x7fff, total, delai);
        }
        crate::serial_println!(
            "BOUCHAUD_DCN_CADENCE otg={} images={} duree_us={} hz={}.{:03} total={}x{} pixel_khz={} verdict={}",
            otg, (fin.trame.wrapping_sub(debut.trame) & MASQUE_COMPTEUR),
            (fin.t_ns - debut.t_ns) / 1000, mhz / 1000, mhz % 1000,
            (h & 0x7fff) + 1, (v & 0x7fff) + 1, horloge_pixel_khz(mhz, h, v),
            if retenue { "mesuree" } else { "implausible" },
        );
        retenue.then(|| { FRONT_NS.store(fin.t_ns, Ordering::Release); FREQUENCE_MHZ.store(mhz, Ordering::Relaxed); mhz })
    }

    /// Derniere frequence mesuree, en millihertz.
    pub fn frequence_mhz_mesuree() -> Option<u64> {
        Some(FREQUENCE_MHZ.load(Ordering::Relaxed)).filter(|&f| f != 0)
    }
}

#[cfg(not(test))]
pub use materiel::{oublie, front_recent,dernier_front_ns,compteur, amorce, frequence_mhz_mesuree, mesure_si_prete};
