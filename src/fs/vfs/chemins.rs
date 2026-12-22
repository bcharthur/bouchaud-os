//! Fonctions PURES du VFS (BOUCHAUD_VFS_MONTAGES_V1) : `tools/fs/test_vfs.rs`.

/// Le reste de `chemin` sous `point`, si `point` le prefixe a une frontiere
/// de composant. Pur : teste sur l'hote.
pub fn sous_point<'a>(point: &str, chemin: &'a str) -> Option<&'a str> {
    if point == "/" {
        return chemin.strip_prefix('/');
    }
    let reste = chemin.strip_prefix(point)?;
    if reste.is_empty() {
        Some("")
    } else {
        reste.strip_prefix('/')
    }
}

/// `relatif` sans ses `/` finaux, et s'il en portait. `/proc/42/` designe
/// le repertoire `42` (POSIX : une barre finale ne se resout que vers un
/// repertoire). busybox `ps`, `top` et `pgrep` font `stat("/proc/<pid>/")`
/// avant de lire un processus : sans ce retrait, procfs recevait `42/`, ne
/// le reconnaissait pas, et `ps` n'affichait aucun processus. Pur.
pub fn sans_barre_finale(relatif: &str) -> (&str, bool) {
    let nu = relatif.trim_end_matches('/');
    (nu, nu.len() != relatif.len())
}

/// Inode stable d'un chemin relatif (FNV-1a) : le meme fichier a la meme
/// identite d'une ouverture a l'autre, sans table a tenir.
pub fn inode_de(relatif: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in relatif.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h | 1
}


/// BOUCHAUD_VFS_DOSSIERS_MONTES_V1 -- l'union d'un repertoire RAMFS et du
/// systeme monte dessus : ajoute a `base` les entrees de `montees` dont le nom
/// n'y figure pas encore (le RAMFS garde son entree : meme nom, une seule
/// ligne dans `ls`, et c'est l'ouverture qui choisit le systeme monte).
/// Ordre stable : celui de `base`, puis celui de `montees`. Pur.
pub fn ajoute_absents<T>(base: &mut alloc::vec::Vec<T>, montees: impl IntoIterator<Item = T>, nom: impl Fn(&T) -> &str) {
    for entree in montees {
        if !base.iter().any(|b| nom(b) == nom(&entree)) {
            base.push(entree);
        }
    }
}

/// Chemin déjà identique à sa normalisation lexicale, sans allocation.
/// Une barre finale hors racine demande le traitement des répertoires.
pub fn deja_canonique(chemin: &str) -> bool {
    chemin == "/" || chemin.strip_prefix('/').is_some_and(|reste| {
        reste.split('/').all(|c| !matches!(c, "" | "." | ".."))
    })
}

/// BOUCHAUD_DESCRIPTEUR_PAR_CHEMIN_V1 -- le numero de descripteur que designe
/// un chemin canonique : `/dev/stdin|stdout|stderr`, `/dev/fd/N`,
/// `/proc/self/fd/N`. L'ouvrir duplique ce descripteur du processus courant
/// (ce que bash attend de `<(...)` et `cat /dev/stdin` d'un tube). Pur.
pub fn descripteur_designe(chemin: &str) -> Option<i32> {
    match chemin {
        "/dev/stdin" => return Some(0),
        "/dev/stdout" => return Some(1),
        "/dev/stderr" => return Some(2),
        _ => {}
    }
    let numero = chemin
        .strip_prefix("/dev/fd/")
        .or_else(|| chemin.strip_prefix("/proc/self/fd/"))?;
    if numero.is_empty() || numero.len() > 9 || !numero.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    numero.parse::<i32>().ok()
}
