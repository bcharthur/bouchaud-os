//! BOUCHAUD_PLAFOND_UTIL_V1 -- a quelle vitesse faire tourner une tache.
//!
//! Un fond d'ecran doit etre a l'heure, pas rapide. Sans plafond, chacune de ses
//! cent images par seconde pousse un coeur a sa frequence et a sa tension
//! maximales (1,39 V) ; l'energie suit le carre de la tension. Trigkey,
//! 25/12/2026 : le fond coutait 26 W des 34 de la puce, et Nautile calculait 20 %
//! moins vite avec lui que sans.
//!
//! Regle pure, sans materiel : `tools/smp/test_plafond.rs`.

/// Pleine capacite : acceleration comprise. L'echelle est celle de Linux
/// (`sched_util_max`).
pub const PLEIN: u32 = 1024;
pub const PALIERS_MAX: usize = 8;

/// Le palier materiel (0 : le plus rapide, accelere) pour une tache plafonnee a
/// `plafond` : le plus lent qui tient encore cette part du palier zero.
/// `mhz[i]` : frequence du palier `i`, decroissante ; 0 : palier absent.
pub fn palier(plafond: u32, mhz: &[u32]) -> usize {
    if plafond >= PLEIN || mhz.is_empty() {
        return 0;
    }
    let voulu = u64::from(plafond) * u64::from(mhz[0]);
    mhz.iter().rposition(|&m| m != 0 && u64::from(m) * u64::from(PLEIN) >= voulu).unwrap_or(0)
}

/// Frequence d'un palier AMD Zen, d'apres son registre de definition :
/// `CpuFid * 200 / CpuDfsId`, 0 s'il n'est pas valide.
pub fn mhz_zen(definition: u64) -> u32 {
    let (fid, did) = ((definition & 0xff) as u32, ((definition >> 8) & 0x3f) as u32);
    if definition >> 63 == 0 || did == 0 { 0 } else { fid * 200 / did }
}

/// Ce que demande `struct sched_attr` (Linux, 56 octets) : le plafond, ou rien si
/// l'appel demande autre chose que de borner l'utilisation.
pub fn plafond_demande(attr: &[u8]) -> Option<u32> {
    const GARDE_TOUT: u64 = 0x08 | 0x10;
    const BORNE_MAX: u64 = 0x40;
    let mot = |i: usize| attr.get(i..i + 4).map(|o| u32::from_le_bytes([o[0], o[1], o[2], o[3]]));
    let drapeaux = u64::from(mot(8)?) | u64::from(mot(12)?) << 32;
    if mot(0)? < 56 || drapeaux != GARDE_TOUT | BORNE_MAX {
        return None;
    }
    match mot(52)? {
        u32::MAX => Some(PLEIN),
        v if v <= PLEIN => Some(v),
        _ => None,
    }
}
