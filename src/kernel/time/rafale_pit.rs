//! P13_REVEIL_COEUR_MUET_V3 -- decisions pures sur les tics de rattrapage du PIT
//! (voir `idt/timer.rs`). Testees sur l'hote : `tools/smp/test-rafale-pit.sh`.

/// `true` si l'entree a `entree_tsc` est un tic de rattrapage.
#[inline]
pub fn tic_de_rafale(precedente_tsc: u64, entree_tsc: u64, cycles_par_ms: u64) -> bool {
    precedente_tsc != 0 && cycles_par_ms >= 8 && entree_tsc.wrapping_sub(precedente_tsc) < cycles_par_ms / 8
}

/// Tics perdus entre deux entrees a cadence normale (`0` sous 50 ms d'ecart).
#[inline]
pub fn tics_perdus(precedente_tsc: u64, entree_tsc: u64, cycles_par_ms: u64) -> u64 {
    if precedente_tsc == 0 || cycles_par_ms == 0 {
        return 0;
    }
    let ecart = entree_tsc.wrapping_sub(precedente_tsc);
    if ecart < cycles_par_ms.saturating_mul(50) { 0 } else { (ecart / cycles_par_ms).saturating_sub(1) }
}

