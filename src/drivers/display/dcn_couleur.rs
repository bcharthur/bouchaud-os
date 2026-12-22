//! Attenuation RGB sur le bloc de sortie MPC0 du DCN 2.1.
//! Registres AMD dcn_2_1_0_offset.h et dcn_2_1_0_sh_mask.h. La matrice
//! inactive est remplie avant sa selection (Linux dcn20_mpc.c, MIT).
//! Pas de modification des horloges, adresses de surface ou PLL.

/// Six couples de coefficients signes S2.13, diagonale RGB sans decalage.
fn matrice(pourcent: u8) -> [u32; 6] {
    let gain = (u32::from(pourcent.clamp(20, 100)) * 8192 + 50) / 100;
    [gain, 0, gain << 16, 0, 0, gain]
}

#[cfg(not(test))]
pub fn applique(pourcent: u8) -> bool {
    use crate::drivers::dcn_audio::{otg_affichant, Registres};
    use crate::kernel::sync::SleepMutex;

    const FORMAT: usize = 0x15b6;
    const MODE: usize = 0x15b7;
    const A: usize = 0x15b8;
    const B: usize = 0x15be;
    const SEG: usize = 0x34c0;
    static BANQUE: SleepMutex<u32> = SleepMutex::new(0);
    let mut banque = BANQUE.lock();
    let Some(r) = Registres::ouvre() else {
        return false;
    };
    let lire = |o| r.lis(SEG, o);
    // Ne jamais remplacer une conversion de couleur appartenant au firmware.
    if otg_affichant(r) != Some(0) || lire(FORMAT) & 1 != 0 || lire(MODE) != *banque {
        return false;
    }
    let cible = match (pourcent, *banque) {
        (100.., _) => 0,
        (_, 1) => 2,
        _ => 1,
    };
    if cible != 0 {
        let depart = if cible == 1 { A } else { B };
        let coefficients = matrice(pourcent);
        for (i, &v) in coefficients.iter().enumerate() {
            r.ecris(SEG, depart + i, v);
        }
        if coefficients
            .iter()
            .enumerate()
            .any(|(i, &v)| lire(depart + i) != v)
        {
            r.ecris(SEG, MODE, 0);
            *banque = 0;
            return false;
        }
    }
    r.ecris(SEG, MODE, cible);
    if lire(MODE) != cible {
        r.ecris(SEG, MODE, 0);
        *banque = 0;
        return false;
    }
    *banque = cible;
    crate::serial_println!(
        "BOUCHAUD_DCN_COULEUR sortie=0 banque={} luminosite={}",
        cible,
        pourcent
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagonale_sans_decalage() {
        assert_eq!(matrice(100), [8192, 0, 8192 << 16, 0, 0, 8192]);
        assert_eq!(matrice(50), [4096, 0, 4096 << 16, 0, 0, 4096]);
        assert_eq!(matrice(0), matrice(20));
        for v in 20..100 {
            assert!(matrice(v)[0] < matrice(v + 1)[0]);
        }
    }
}
