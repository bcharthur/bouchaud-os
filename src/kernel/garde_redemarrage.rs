//! BOUCHAUD_GARDE_REDEMARRAGE_V1 -- un redemarrage ordonne ne fige jamais la machine.
//!
//! Le 8 decembre 2026, apres l'installation OTA de 2d881ebd, l'ancien systeme
//! n'a jamais atteint le chargeur : le manifeste signe donnait 3 essais au
//! candidat et le premier demarrage enregistre en avait encore 2 (l'essai est
//! consomme AVANT de booter). La pile reseau repondait encore (RST TCP) : le
//! noyau attendait dans le chemin ordonne (synchronisation de /persist, vidange
//! de la boite noire, ecran d'extinction), sans borne. Il a fallu un
//! redemarrage manuel.
//!
//! Le garde arme une echeance au debut du redemarrage ; l'interruption
//! d'horloge (atomiques seulement, aucun verrou) reinitialise le materiel si
//! l'echeance est depassee. META est deja durable avant toute demande de
//! redemarrage : ne perdre que la fin de /persist vaut mieux qu'une machine figee.

#[cfg(not(test))]
use core::sync::atomic::{AtomicU64, Ordering};

/// Budget du chemin ordonne. Large : une cle USB lente ecrit /persist et la
/// boite noire en quelques secondes ; deux minutes n'est atteint que bloque.
pub const BUDGET_NS: u64 = 120 * 1_000_000_000;

/// 0 = desarme ; `u64::MAX` = reinitialisation deja declenchee.
#[cfg(not(test))]
static ECHEANCE_NS: AtomicU64 = AtomicU64::new(0);

/// Decision pure : faut-il forcer, a `maintenant`, pour une `echeance` lue ?
pub const fn doit_forcer(echeance: u64, maintenant: u64) -> bool {
    echeance != 0 && echeance != u64::MAX && maintenant >= echeance
}

/// Echeance a armer, sans jamais repousser une echeance deja armee.
pub const fn echeance_armee(actuelle: u64, maintenant: u64) -> u64 {
    if actuelle != 0 {
        return actuelle;
    }
    let n = maintenant.saturating_add(BUDGET_NS);
    if n == 0 { 1 } else { n }
}

#[cfg(not(test))]
pub fn arme() {
    let maintenant = crate::kernel::timer::monotonic_ns();
    let _ = ECHEANCE_NS.fetch_update(Ordering::AcqRel, Ordering::Acquire, |e| {
        let n = echeance_armee(e, maintenant);
        if n == e { None } else { Some(n) }
    });
}

/// Appele par l'interruption d'horloge, en mode amorcage : aucun verrou.
#[cfg(not(test))]
#[inline]
pub fn surveille() {
    let e = ECHEANCE_NS.load(Ordering::Relaxed);
    if e == 0 {
        return;
    }
    if doit_forcer(e, crate::kernel::timer::monotonic_ns())
        && ECHEANCE_NS.compare_exchange(e, u64::MAX, Ordering::AcqRel, Ordering::Relaxed).is_ok()
    {
        ecrit_serie_sans_verrou(b"\r\nBOUCHAUD_REDEMARRAGE_FORCE raison=chemin_ordonne_bloque\r\n");
        crate::kernel::power::reinitialise_materiel();
    }
}

/// COM1 directement, sans le verrou de la console : celui qui la tient est
/// peut-etre celui qui bloque.
#[cfg(not(test))]
fn ecrit_serie_sans_verrou(octets: &[u8]) {
    use crate::arch::x86_64::ports::{inb, outb};
    for &o in octets {
        let mut n = 0u32;
        // LSR bit 5 : registre d'emission vide ; borne pour ne jamais rester ici.
        while unsafe { inb(0x3FD) } & 0x20 == 0 && n < 100_000 {
            n += 1;
            core::hint::spin_loop();
        }
        unsafe { outb(0x3F8, o) };
    }
}
