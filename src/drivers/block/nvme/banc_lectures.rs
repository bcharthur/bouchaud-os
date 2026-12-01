//! Profil de mesure sur une image préparée par run_nvme_parallele.sh.
use core::sync::atomic::{AtomicU64, Ordering};
use crate::kernel::timer::monotonic_ns;

pub const OCTETS: usize = 4096;
const N: usize = super::SONDE_LECTEURS * super::SONDE_LECTURES as usize;
static NS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

pub fn adresse(numero: u64) -> u64 {
    let index = numero % N as u64;
    // 73 est premier avec 1024 : mêmes blocs dans un autre ordre.
    let bloc = if numero / N as u64 % 2 == 0 { index } else { (index * 73 + 17) % N as u64 };
    8192 + bloc * 8
}

pub fn termine(numero: u64, debut: u64) {
    NS[numero as usize % N].store(monotonic_ns().saturating_sub(debut), Ordering::Relaxed);
}

pub fn verifie(lba: u64, donnees: &[u8]) -> bool {
    donnees.chunks_exact(512).enumerate().all(|(i, secteur)| {
        let mot = (lba + i as u64).to_le_bytes();
        secteur.chunks_exact(8).all(|valeur| valeur == mot)
    })
}

pub fn bilan(debut: u64, prochain: u64) {
    let duree = monotonic_ns().saturating_sub(debut).max(1);
    let mut ns: alloc::vec::Vec<_> = NS.iter().map(|n| n.load(Ordering::Acquire)).collect();
    ns.sort_unstable();
    let rang = |p: usize| ns[(N * p).div_ceil(100) - 1];
    let motif = if (prochain - 1) / N as u64 % 2 == 0 { "sequentiel" } else { "permutation" };
    crate::serial_println!("NVME_MESURE motif={} lectures={} octets={} duree_ns={} iops={} ko_s={} p50_ns={} p95_ns={} p99_ns={}",
        motif, N, N * OCTETS, duree, N as u64 * 1_000_000_000 / duree,
        (N * OCTETS / 1024) as u64 * 1_000_000_000 / duree, rang(50), rang(95), rang(99));
}
