//! BOUCHAUD_VFS_MONTAGES_V1 -- la resolution par point de montage, sur l'hote.

extern crate alloc;

#[path = "../../src/fs/vfs/chemins.rs"]
mod chemins;
use chemins::{ajoute_absents, descripteur_designe, inode_de, sans_barre_finale, sous_point};

#[test]
fn une_barre_finale_designe_le_repertoire() {
    // busybox `ps` : stat("/proc/42/") puis lecture de /proc/42/stat.
    assert_eq!(sous_point("/proc", "/proc/42/").map(sans_barre_finale), Some(("42", true)));
    assert_eq!(sans_barre_finale("42"), ("42", false));
    assert_eq!(sans_barre_finale("self/"), ("self", true));
    assert_eq!(sans_barre_finale("bouchaud//"), ("bouchaud", true));
    // `/proc/` : la racine du montage, sans exigence nouvelle.
    assert_eq!(sous_point("/proc", "/proc/").map(sans_barre_finale), Some(("", false)));
    assert_eq!(sans_barre_finale(""), ("", false));
}

#[test]
fn un_point_ne_prefixe_qu_a_une_frontiere_de_composant() {
    assert_eq!(sous_point("/proc", "/proc/meminfo"), Some("meminfo"));
    assert_eq!(sous_point("/proc", "/proc"), Some(""));
    assert_eq!(sous_point("/proc", "/processus/x"), None);
    assert_eq!(sous_point("/dev", "/devices"), None);
    assert_eq!(sous_point("/proc", "/proc/self/status"), Some("self/status"));
}

#[test]
fn la_racine_couvre_tout() {
    assert_eq!(sous_point("/", "/etc/hosts"), Some("etc/hosts"));
    assert_eq!(sous_point("/", "/"), Some(""));
    assert_eq!(sous_point("/", "relatif"), None);
}

#[test]
fn l_inode_est_stable_et_distingue() {
    assert_eq!(inode_de("meminfo"), inode_de("meminfo"));
    assert_ne!(inode_de("meminfo"), inode_de("uptime"));
    assert_ne!(inode_de(""), 0);
}

#[test]
fn l_union_garde_le_ramfs_et_ajoute_le_vivant_sans_doublon() {
    // `/proc` : l'instantane RAMFS de demarrage (cpuinfo, meminfo) et procfs
    // (meminfo vivant, pids). `meminfo` n'apparait qu'une fois.
    let mut base = vec![("cpuinfo", false), ("meminfo", false)];
    ajoute_absents(&mut base, vec![("meminfo", false), ("1", true), ("42", true), ("42", true)], |e| e.0);
    assert_eq!(base, vec![("cpuinfo", false), ("meminfo", false), ("1", true), ("42", true)]);
}

#[test]
fn l_union_d_un_repertoire_vide_est_le_systeme_monte() {
    let mut base: Vec<(&str, bool)> = Vec::new();
    ajoute_absents(&mut base, vec![("null", false), ("input", true)], |e| e.0);
    assert_eq!(base, vec![("null", false), ("input", true)]);
}

#[test]
fn un_chemin_de_descripteur_designe_son_numero() {
    assert_eq!(descripteur_designe("/dev/stdin"), Some(0));
    assert_eq!(descripteur_designe("/dev/stdout"), Some(1));
    assert_eq!(descripteur_designe("/dev/stderr"), Some(2));
    assert_eq!(descripteur_designe("/dev/fd/63"), Some(63));
    assert_eq!(descripteur_designe("/proc/self/fd/0"), Some(0));
    assert_eq!(descripteur_designe("/dev/fd"), None);
    assert_eq!(descripteur_designe("/dev/fd/"), None);
    assert_eq!(descripteur_designe("/dev/fd/-1"), None);
    assert_eq!(descripteur_designe("/dev/fd/3x"), None);
    assert_eq!(descripteur_designe("/dev/fd/99999999999"), None);
    assert_eq!(descripteur_designe("/proc/12/fd/0"), None);
    assert_eq!(descripteur_designe("/dev/null"), None);
}

#[test]
fn seuls_les_chemins_absolus_deja_canoniques_evitent_la_normalisation() {
    for chemin in ["/", "/dev/null", "/proc/self/fd/7", "/tmp/.git/..cache", "/été/…"] {
        assert!(chemins::deja_canonique(chemin), "{chemin}");
    }
    for chemin in ["", "dev/null", "//", "/dev//fd/7", "/proc/42/", "/./dev", "/tmp/../dev", "/a/.", "/a/.."] {
        assert!(!chemins::deja_canonique(chemin), "{chemin}");
    }
}
