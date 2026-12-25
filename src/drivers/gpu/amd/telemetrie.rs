//! Ce que le GPU dit de lui-meme (BOUCHAUD_TELEMETRIE_GPU_V1).
//!
//! Le microcontroleur d'alimentation (SMU) tient une table de mesures et la
//! copie en memoire a la demande : occupation, frequences, temperatures,
//! puissance. ENTREE : rien. SORTIE : `courantes()`, vide tant que rien n'a ete
//! lu. Lecture seule : aucun reglage d'energie n'est touche.
//!
//! Sources, MIT : Linux v6.12, smu12_driver_if.h (`SmuMetrics_t`, interface 14),
//! smu_v12_0_ppsmc.h, renoir_ppt.c.

/// Une seconde de mesures. Unites dans les noms.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Mesures {
    pub occupation_pct: u16,
    pub video_pct: u16,
    pub mhz: u16,
    pub memoire_mhz: u16,
    pub temperature_c: u16,
    pub puce_c: u16,
    /// Le coeur de processeur le plus chaud.
    pub coeur_c: u16,
    /// Toute la puce, processeur compris : elle n'a qu'une alimentation.
    pub puissance_w: u16,
    pub limite_w: u16,
    pub tension_mv: u16,
    /// Pourquoi la puce se retient, un bit par cause ; 0 : rien ne la retient.
    pub bride: u16,
}

/// Les causes de `bride`, dans l'ordre de `THROTTLER_STATUS_BIT_*`.
pub const BRIDE_PUISSANCE: u16 = 0b1111;
pub const BRIDE_CHALEUR: u16 = 0b111_0000 | 0b110_0000_0000;

/// Mots de 16 bits de la table.
pub const MOTS: usize = 74;

/// `None` : la table n'est pas celle attendue, plutot qu'un chiffre faux.
pub fn decode(t: &[u16; MOTS]) -> Option<Mesures> {
    let coeur = t[48..56].iter().copied().max().unwrap_or(0);
    let m = Mesures {
        occupation_pct: t[22] / 100,
        video_pct: t[23] / 100,
        mhz: t[17],
        memoire_mhz: t[15],
        temperature_c: t[60] / 100,
        puce_c: t[61] / 100,
        coeur_c: coeur / 100,
        puissance_w: t[31],
        limite_w: t[65],
        tension_mv: t[24],
        bride: t[62],
    };
    let plausible = m.occupation_pct <= 100 && m.video_pct <= 100 && (1..=125).contains(&m.temperature_c)
        && (1..=125).contains(&m.puce_c) && m.coeur_c <= 125 && m.mhz <= 4000 && m.memoire_mhz <= 4000 && m.puissance_w <= 200;
    plausible.then_some(m)
}

#[cfg(not(test))]
pub use materiel::{courantes, nom, releve};
#[cfg(not(test))]
mod materiel {
    use super::*;
    use super::super::acces::{ouvre, smu, Gpu};
    use super::super::memoire::{MC, ZONE};
    use crate::kernel::sync::SpinLock;
    use crate::kernel::timer::monotonic_ns;

    /// Une page de la zone du pilote, entre le PSP et l'anneau de copie.
    const TABLE: u64 = 0x1_0000;
    const VERSION: u32 = 14;
    const PERIODE_NS: u64 = 1_000_000_000;
    const ECHECS_MAX: u32 = 3;

    enum Etat { Neuf, Pret(Gpu), Renonce }
    struct Lecteur { etat: Etat, echecs: u32, quand: u64 }
    static LECTEUR: SpinLock<Option<Lecteur>> = SpinLock::new(Some(Lecteur { etat: Etat::Neuf, echecs: 0, quand: 0 }));
    static VUES: SpinLock<Option<(u64, Mesures)>> = SpinLock::new(None);

    /// Les dernieres mesures, si elles ont moins de trois secondes.
    pub fn courantes() -> Option<Mesures> {
        let (quand, m) = (*VUES.lock())?;
        (monotonic_ns().saturating_sub(quand) < 3 * PERIODE_NS).then_some(m)
    }

    /// Le nom public de la puce, tel que `amdgpu.ids` de libdrm le donne.
    pub fn nom() -> Option<&'static str> {
        let g = crate::arch::x86_64::pci::find_display()?;
        ((g.vendor, g.device) == (0x1002, 0x1638)).then_some("AMD Radeon Graphics")
    }

    /// Demande une table, une fois par seconde au plus. Fil de mesures seulement :
    /// le SMU peut faire attendre. Trois refus de suite, et l'on n'y revient plus.
    pub fn releve() {
        // Pendant la mise en route de la carte, le SMU a mieux a faire.
        if !super::super::clients::ouvert() { return; }
        // Le lecteur sort de sa case pendant l'attente : jamais deux a la fois.
        let Some(mut l) = LECTEUR.lock().take() else { return };
        let t = monotonic_ns();
        if !matches!(l.etat, Etat::Renonce) && t.saturating_sub(l.quand) >= PERIODE_NS {
            l.quand = t;
            match lit(&mut l) {
                Ok(m) => { l.echecs = 0; *VUES.lock() = Some((t, m)); }
                Err(cause) => {
                    l.echecs += 1;
                    if l.echecs >= ECHECS_MAX || matches!(cause, "puce-inconnue" | "interface-inconnue") { l.etat = Etat::Renonce; }
                    crate::serial_println!("BOUCHAUD_GPU_TELEMETRIE refus={} echecs={} renonce={}", cause, l.echecs, matches!(l.etat, Etat::Renonce) as u8);
                }
            }
        }
        *LECTEUR.lock() = Some(l);
    }

    fn lit(l: &mut Lecteur) -> Result<Mesures, &'static str> {
        let g = match l.etat {
            Etat::Pret(g) => g,
            _ => {
                let g = ouvre()?;
                if smu(g, 0x3, 0)? != VERSION { return Err("interface-inconnue"); }
                let a = MC + ZONE + TABLE;
                smu(g, 0x1a, (a >> 32) as u32)?;
                smu(g, 0x1b, a as u32)?;
                l.etat = Etat::Pret(g);
                g
            }
        };
        // Une table non ecrite se voit : elle reste a zero, donc invraisemblable.
        for o in (0..MOTS as u64 * 2).step_by(4) { g.pose(TABLE + o, 0); }
        g.relit(TABLE);
        g.vidange();
        smu(g, 0x1c, 7)?;
        g.relecture();
        let mut t = [0u16; MOTS];
        for (i, deux) in t.chunks_mut(2).enumerate() {
            let v = g.relit(TABLE + 4 * i as u64);
            deux[0] = v as u16;
            if let Some(d) = deux.get_mut(1) { *d = (v >> 16) as u16; }
        }
        decode(&t).ok_or("table-invraisemblable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_du_smu() {
        // Rangs comptes sur `SmuMetrics_t` : 18 horloges, 4 moyennes, 2 activites...
        let mut t = [0u16; MOTS];
        (t[15], t[17], t[22], t[24], t[31], t[50], t[60], t[61], t[65]) = (1600, 2000, 3742, 1100, 41, 7150, 6225, 6400, 54);
        let m = decode(&t).unwrap();
        assert_eq!((m.occupation_pct, m.mhz, m.memoire_mhz, m.puissance_w, m.limite_w), (37, 2000, 1600, 41, 54));
        assert_eq!((m.temperature_c, m.puce_c, m.coeur_c, m.tension_mv), (62, 64, 71, 1100));
        // Jamais ecrite, ou d'une autre version : rien, pas des zeros.
        assert_eq!(decode(&[0; MOTS]), None);
        t[22] = 40_000;
        assert_eq!(decode(&t), None);
    }
}
