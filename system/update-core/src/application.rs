//! L'ordre des versions d'une application (BOUCHAUD_MAJ_APPLICATIONS_V1), le meme
//! pour l'agent qui telecharge et pour le noyau qui installe.

fn nombres(version: &str) -> Option<[u32; 4]> {
    let mut lus = [0; 4];
    let mut rang = 0;
    for morceau in version.split('.') {
        if morceau.is_empty() || !morceau.bytes().all(|b| b.is_ascii_digit()) { return None; }
        *lus.get_mut(rang)? = morceau.parse().ok()?;
        rang += 1;
    }
    Some(lus)
}

/// `neuve` vient-elle apres `ancienne` ? Une a quatre suites de chiffres, separees
/// par des points ; autrement on ne sait pas, donc non.
pub fn plus_recente(neuve: &str, ancienne: &str) -> bool {
    matches!((nombres(neuve), nombres(ancienne)), (Some(n), Some(a)) if n > a)
}
