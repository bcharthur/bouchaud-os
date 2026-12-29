// Immutable RAMFS snapshot used by one persistence transaction.

struct SnapshotEntree {
    chemin: String,
    contenu: Vec<u8>,
    meta: Meta,
}

/// Synchronisations qui ont du ecarter un cache pour tenir dans la zone.
static TX_CACHES_ECARTES: AtomicU64 = AtomicU64::new(0);

/// Ce que la zone peut porter : `ENTREES_MAX` fichiers, et le contenu d'une
/// demi-zone (sa table reservee deduite).
const LIMITES_ZONE: crate::fs::cache_jetable::Limites = crate::fs::cache_jetable::Limites {
    entrees_max: ENTREES_MAX,
    secteurs_max: SECTEURS_DEMI - SECTEURS_TABLE,
    taille_secteur: SECTOR_SIZE,
};

/// Retire de la collecte les arbres `CACHEDIR.TAG` qu'il faut abandonner pour
/// que le reste tienne. BOUCHAUD_PERSIST_CACHE_JETABLE_V1.
///
/// `None` : meme sans les caches, le contenu ne tient pas. L'ecriture ne peut
/// que echouer ; autant ne pas copier tout `/persist` avant de le dire.
fn ecarte_les_caches_qui_debordent(meta: Vec<Entree>) -> Option<Vec<Entree>> {
    use crate::fs::cache_jetable::{selectionne, Fichier, Verdict};
    let groupes = meta.iter().filter_map(|e| e.groupe).max().map_or(0, |g| g as usize + 1);
    let fichiers: Vec<Fichier> = meta.iter().map(|e| Fichier { octets: e.longueur, groupe: e.groupe }).collect();
    let mut ecartes = vec![false; groupes];
    match selectionne(&fichiers, &LIMITES_ZONE, &mut ecartes) {
        Verdict::ToutTient => Some(meta),
        Verdict::NeTientPas => {
            // Pas de cache a abandonner, ou pas assez : l'echec qui suit est
            // celui d'un contenu NON jetable, et il doit se voir.
            crate::serial_println!(
                "BOUCHAUD_PERSIST_DEBORDE fichiers={} max={} secteurs_max={} jetable=insuffisant",
                meta.len(), ENTREES_MAX, LIMITES_ZONE.secteurs_max
            );
            None
        }
        Verdict::Ecarte { arbres, fichiers, octets } => {
            // Une ligne a la premiere fois, puis une sur 64 : un navigateur
            // qui deborde le fait a chaque `fsync`.
            let n = TX_CACHES_ECARTES.fetch_add(1, Ordering::Relaxed);
            if n % 64 == 0 {
                crate::serial_println!(
                    "BOUCHAUD_PERSIST_CACHE_ECARTE arbres={} fichiers={} octets={} total_fichiers={} fois={}",
                    arbres, fichiers, octets, meta.len(), n + 1
                );
            }
            Some(meta.into_iter()
                .filter(|e| !e.groupe.map_or(false, |g| ecartes[g as usize]))
                .collect())
        }
    }
}

/// Copie de l'etat a ecrire, ou le resultat de la synchronisation quand il n'y
/// a rien a copier : pas de zone, contenu trop grand, memoire insuffisante.
/// Un `fsync` sans zone copiait tout `/persist`, un bloc contigu par fichier,
/// et paniquait au-dela de 128 Mio.
fn rassemble_snapshot() -> Result<Vec<SnapshotEntree>, Echec> {
    // BOUCHAUD_PERSIST_INSTANTANE_UNIQUE_V1 : la collecte (chemins, noeuds,
    // longueurs) et la copie des contenus se font sous UNE prise du RAMFS.
    // Elles en faisaient deux : un fichier tronque ou supprime entre les
    // deux -- un service Ladybird qui ecrit son cache pendant le `fsync` du
    // navigateur -- faisait copier `content[..longueur]` d'un contenu devenu
    // vide : panique noyau (run 37654172489, banc cache et SQL,
    // snapshot.rs:66 « range end index 28872 out of range for slice of
    // length 0 »). La presence de la zone est lue AVANT la prise : elle
    // interroge le volume, pas le RAMFS.
    if debut().is_none() {
        return Err(Echec::SansZone);
    }
    let systeme = fs();
    let retenues = ecarte_les_caches_qui_debordent(rassemble_sous(&systeme)).ok_or(Echec::Ecriture)?;
    let mut out = Vec::with_capacity(retenues.len());
    for entree in retenues {
        let noeud = &systeme.nodes[entree.noeud];
        let mut contenu = Vec::new();
        contenu.try_reserve_exact(entree.longueur).map_err(|_| Echec::Ecriture)?;
        if noeud.creux != 0 {
            contenu.resize(entree.longueur, 0);
            crate::kernel::partage::lit_garde(entree.noeud, &mut contenu);
        } else {
            contenu.extend_from_slice(&noeud.content[..entree.longueur]);
        }
        out.push(SnapshotEntree { chemin: entree.chemin, contenu, meta: entree.meta });
    }
    Ok(out)
}

/// Ce que `/persist` occupe dans sa zone, et ce que la zone peut porter :
/// `(secteurs_utilises, secteurs_max, fichiers, fichiers_max)`, ou `None` sans
/// zone. Sert `statfs` : l'espace libre d'un chemin persistant est celui de
/// la ZONE, pas celui de la memoire vive.
pub fn occupation() -> Option<(u64, u64, usize, usize)> {
    debut()?;
    let meta = rassemble();
    let secteurs: u64 = meta
        .iter()
        .map(|e| crate::fs::cache_jetable::secteurs(e.longueur, SECTOR_SIZE))
        .sum();
    Some((secteurs, LIMITES_ZONE.secteurs_max, meta.len(), ENTREES_MAX))
}
