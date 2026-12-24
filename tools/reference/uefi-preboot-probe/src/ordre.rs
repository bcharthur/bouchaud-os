//! L'ordre de demarrage UEFI, calcul pur (`tools/update/test_ordre_uefi.rs`).

use alloc::vec::Vec;

/// Le chemin d'un peripherique passe-t-il par un disque NVMe ou SATA, sans USB ?
/// `(type, sous-type)` de chaque noeud ; 3 : « messaging ».
pub fn disque_interne(noeuds: impl Iterator<Item = (u8, u8)>) -> bool {
    let (mut interne, mut usb) = (false, false);
    for n in noeuds {
        match n {
            (3, 0x17) | (3, 0x12) => interne = true, // NVMe, SATA
            (3, 0x05) | (3, 0x0f) | (3, 0x10) => usb = true, // USB, classe, WWID
            _ => {}
        }
    }
    interne && !usb
}

/// `BootOrder` avec `entree` en tete, les autres dans leur ordre. `None` : elle
/// y est deja, ou la variable est mal formee ; rien a ecrire.
pub fn en_tete(ordre: &[u8], entree: [u8; 2]) -> Option<Vec<u8>> {
    if ordre.len() % 2 != 0 || ordre.starts_with(&entree) { return None; }
    let mut neuf = Vec::from(entree);
    for e in ordre.chunks_exact(2).filter(|e| **e != entree) { neuf.extend_from_slice(e); }
    Some(neuf)
}
