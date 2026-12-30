// « Supprimer toutes mes donnees » (BOUCHAUD_EFFACEMENT_V1).
//
// La demande remplace les deux superblocs de `/persist` par une marque : des ce
// secteur ecrit, l'ancien etat n'est plus montable, et plus rien ne s'ecrit de
// la session. Au demarrage suivant, avant tout montage, chaque octet non nul des
// zones de la personne est remis a zero ; la marque part en dernier. Une coupure
// a n'importe quel instant laisse donc soit la demande a terminer, soit rien.
//
// Limite : un SSD garde hors d'atteinte des copies d'usure de ses cellules.
// Seul un chiffrement les couvrirait.

const MARQUE_EFFACEMENT: &[u8; 16] = b"BOUCHAUD-EFFACE1";
const TRANCHE_EFFACEE: u64 = 2048;

/// Note la demande, durablement. Au retour `true`, il reste a redemarrer.
pub fn demande_effacement() -> bool {
    let Some(base) = debut() else { return false };
    let _transaction = TRANSACTION.lock();
    // Plus aucune synchronisation : elle reecrirait un etat par-dessus.
    note_montage(EtatMontage::Echec("effacement_demande"));
    let mut deux = vec![0u8; 2 * SECTOR_SIZE];
    for secteur in deux.chunks_mut(SECTOR_SIZE) { secteur[..16].copy_from_slice(MARQUE_EFFACEMENT); }
    let note = volume_ecrit(base, 2, &deux) == 2 && volume_barriere();
    crate::serial_println!("BOUCHAUD_EFFACEMENT demande={}", note as u8);
    note
}

pub fn effacement_demande() -> bool { etat_montage() == EtatMontage::Echec("effacement_demande") }

/// Avant le montage : termine un effacement demande. `None` : rien n'etait
/// demande. `Some(false)` : le disque a refuse, la marque reste pour la suite.
fn termine_l_effacement() -> Option<bool> {
    let base = debut()?;
    let mut deux = vec![0u8; 2 * SECTOR_SIZE];
    if volume_lit(base, 2, &mut deux) != 2 || !deux.chunks(SECTOR_SIZE).any(|s| s.starts_with(MARQUE_EFFACEMENT)) {
        return None;
    }
    let debut_ms = crate::kernel::timer::monotonic_ms();
    crate::serial_println!("BOUCHAUD_EFFACEMENT debut");
    use crate::gui::notifications::{pose, Cible, Icone};
    pose(Icone::Stockage, "Suppression de vos donn\u{e9}es", "Encore une minute ou deux. \u{c9}teindre ne l'annule pas.", Cible::Aucune);
    let mut effaces = 0u64;
    let mut fait = true;
    // L'atelier et ses blocs gardes n'existent que sur un volume assez grand.
    let atelier = crate::fs::atelier::zones(volume_secteurs());
    for (lba, secteurs) in atelier.into_iter().flatten().chain([(base + 2, SECTEURS_ZONE - 2)]) {
        match remet_a_zero(lba, secteurs) {
            Some(n) => effaces += n,
            None => { fait = false; break; }
        }
    }
    deux.fill(0);
    let fait = fait && volume_barriere() && volume_ecrit(base, 2, &deux) == 2 && volume_barriere();
    crate::serial_println!("BOUCHAUD_EFFACEMENT fin={} octets={} ms={}", fait as u8, effaces * SECTOR_SIZE as u64,
        crate::kernel::timer::monotonic_ms() - debut_ms);
    if fait {
        pose(Icone::Stockage, "Vos donn\u{e9}es ont \u{e9}t\u{e9} supprim\u{e9}es", "Cet ordinateur est comme au premier jour.", Cible::Aucune);
    } else {
        pose(Icone::Alerte, "Suppression incompl\u{e8}te", "Rien n'est ouvert ; elle reprendra au prochain d\u{e9}marrage.", Cible::Aucune);
    }
    Some(fait)
}

/// Rend le nombre de secteurs ecrits : lire d'abord epargne l'usure du disque.
fn remet_a_zero(lba: u64, secteurs: u64) -> Option<u64> {
    let mut lu = vec![0u8; TRANCHE_EFFACEE as usize * SECTOR_SIZE];
    let zeros = vec![0u8; lu.len()];
    let (mut fait, mut ecrits) = (0, 0);
    while fait < secteurs {
        let n = (secteurs - fait).min(TRANCHE_EFFACEE) as usize;
        let octets = n * SECTOR_SIZE;
        // Un secteur illisible se remplace aussi : son contenu doit partir.
        let vide = volume_lit(lba + fait, n, &mut lu[..octets]) == n && lu[..octets] == zeros[..octets];
        if !vide {
            if volume_ecrit(lba + fait, n, &zeros[..octets]) != n { return None; }
            ecrits += n as u64;
        }
        fait += n as u64;
    }
    Some(ecrits)
}
