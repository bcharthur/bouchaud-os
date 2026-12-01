// Le préfixe entier emprunte le snapshot. Seul le dernier secteur incomplet
// demande un remplissage à zéro, borné indépendamment de la taille du fichier.
fn ecrit_contenu(
    secteur: u64,
    contenu: &[u8],
    mut ecrit: impl FnMut(u64, usize, &[u8]) -> usize,
) -> bool {
    let entiers = contenu.len() / SECTOR_SIZE;
    let (prefixe, fin) = contenu.split_at(entiers * SECTOR_SIZE);
    if entiers != 0 && ecrit(secteur, entiers, prefixe) != entiers {
        return false;
    }
    if fin.is_empty() {
        return true;
    }
    let mut dernier = [0; SECTOR_SIZE];
    dernier[..fin.len()].copy_from_slice(fin);
    ecrit(secteur + entiers as u64, 1, &dernier) == 1
}
