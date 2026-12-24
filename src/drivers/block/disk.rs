//! Peripheriques bloc et occupation des systemes de fichiers.
//!
//! L'ATA (`drivers::ata`) sert a charger une archive userland au demarrage ;
//! la zone persistante vit dans `fs::persistance`.

use crate::drivers::ata::{self, Drive, SECTOR_SIZE};

/// Un disque de donnees est-il present ?
pub fn present() -> bool {
    ata::present(Drive::Slave)
}

/// Affiche l'occupation des systemes de fichiers (commande `df`).
pub fn print_df() {
    use crate::fs::{persistance, ramfs, tar};
    let mio = |secteurs: u64| secteurs * SECTOR_SIZE as u64 / (1024 * 1024);

    match persistance::occupation() {
        Some((pris, max, fichiers, fichiers_max)) => crate::println!(
            "Disque /persist : {} Mio libres sur {} ({} % utilises), {} fichiers sur {}",
            mio(max.saturating_sub(pris)), mio(max), pris * 100 / max.max(1), fichiers, fichiers_max
        ),
        None => crate::println!("Disque /persist : aucune zone, rien n'est garde au redemarrage"),
    }
    crate::println!("");
    // Le garde du RAMFS se prend APRES `occupation`, qui le prend aussi, et se
    // rend aussitot : l'affichage n'a pas a le tenir.
    let noeuds = ramfs::fs().used_nodes();
    let (master, slave) = ata::capacities();

    crate::println!("Sys. fichiers   Type     Inodes       Etat");
    crate::println!(
        "ramfs /         RAMFS    {:>4}/{:<5}  monte (volatil)",
        noeuds,
        ramfs::MAX_NODES
    );

    crate::println!("");
    crate::println!("Peripheriques bloc:");
    for (drive, sectors) in [(Drive::Master, master), (Drive::Slave, slave)] {
        if sectors == 0 {
            crate::println!("  {:<22} absent", drive.label());
        } else {
            crate::println!(
                "  {:<22} {} secteurs ({} Mio)",
                drive.label(),
                sectors,
                mio(sectors)
            );
        }
    }

    match tar::mounted() {
        Some((files, dirs, bytes)) => {
            crate::println!("");
            crate::println!(
                "Archive userland indexee depuis hdb : {} fichiers, {} repertoires, {} Kio logiques",
                files,
                dirs,
                bytes / 1024
            );
            let (lazy_files, lazy_bytes, read_ops, read_bytes) = crate::fs::backing::stats();
            crate::println!(
                "  backing paresseux : {} fichiers, {} Kio ; lectures={} ({} Kio)",
                lazy_files,
                lazy_bytes / 1024,
                read_ops,
                read_bytes / 1024
            );
        }
        None => {
            crate::println!("");
            crate::println!("Aucune archive userland (voir tools/userland/mkdisk.sh)");
        }
    }
}
