//! Peripheriques bloc et occupation des systemes de fichiers.
//!
//! L'ATA (`drivers::ata`) sert a charger une archive userland au demarrage ;
//! la zone persistante vit dans `fs::persistance`.

use crate::drivers::ata::{self, Drive, SECTOR_SIZE};

/// Un disque de donnees est-il present ?
pub fn present() -> bool {
    ata::present(Drive::Slave)
}

/// Commande `df` : ce qui reste de place, et ou.
pub fn print_df() {
    use crate::fs::{persistance, ramfs, tar};
    let mio = |secteurs: u64| secteurs * SECTOR_SIZE as u64 / (1024 * 1024);

    match persistance::occupation() {
        Some((pris, max, fichiers, fichiers_max)) => {
            crate::println!("Disque (/persist, garde au redemarrage)");
            crate::println!("  libre    {} Mio sur {} ({} % utilises)",
                mio(max.saturating_sub(pris)), mio(max), pris * 100 / max.max(1));
            crate::println!("  fichiers {} sur {}", fichiers, fichiers_max);
        }
        None => crate::println!("Disque : aucune zone persistante, rien n'est garde au redemarrage"),
    }
    // Le garde du RAMFS se prend APRES `occupation`, qui le prend aussi.
    let noeuds = ramfs::fs().used_nodes();
    crate::println!("Memoire (/, perdue au redemarrage)");
    crate::println!("  fichiers {} sur {}", noeuds, ramfs::MAX_NODES);
    if tar::mounted().is_some() {
        let (fichiers, octets, _, _) = crate::fs::backing::stats();
        crate::println!("Systeme (lecture seule)");
        crate::println!("  {} fichiers, {} Mio", fichiers, octets / (1024 * 1024));
    }
    let (maitre, esclave) = ata::capacities();
    for (disque, secteurs) in [(Drive::Master, maitre), (Drive::Slave, esclave)] {
        if secteurs != 0 {
            crate::println!("{} : {} Mio", disque.label(), mio(secteurs));
        }
    }
}
