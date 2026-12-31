//! Le contenu d'un nœud : lire, ecrire, changer de taille, rendre durable.
//!
//! Commun a la couche POSIX (`compat/linux/file.rs`) et aux poignees natives
//! (`kernel/native/stockage.rs`) : aucune des deux ne passe par l'autre, et les
//! deux suivent les memes regles pour les gros fichiers et les projections.

use alloc::vec::Vec;

use super::{atelier, backing, persistance, ramfs};
use crate::kernel::partage;
use crate::kernel::sync::SleepMutex;

/// Pourquoi une operation n'a pas eu lieu. Chaque ABI le dit a sa maniere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refus {
    Place,
    TropGrand,
    /// Un fichier du systeme.
    Systeme,
    /// La memoire de l'appelant.
    Adresse,
    Disque,
}

/// Une reference sur un nœud : supprime, son contenu reste a qui le tient, et son
/// numero ne va a personne d'autre. A prendre et a rendre HORS de `fs()`.
pub struct Tenu(usize);

impl Tenu {
    pub fn prend(node: usize) -> Tenu { partage::ouvre(node); Tenu(node) }
    pub fn noeud(&self) -> usize { self.0 }
}

impl Drop for Tenu {
    fn drop(&mut self) { partage::ferme(self.0); }
}

/// Taille d'une tranche de copie entre espace utilisateur et noyau.
///
/// BOUCHAUD_COPIE_BORNEE_V1 : un `read`/`write` ne tient jamais plus que cela
/// de tas noyau, quelle que soit la taille demandee par le programme.
pub const TRANCHE_COPIE: usize = 256 * 1024;

/// Lit `wanted` octets de `node` a `offset`, par tranches donnees a `depose`
/// avec leur position depuis le debut.
///
/// Rend le nombre d'octets copies (moins que `wanted` seulement en fin de
/// fichier), ou `Adresse` si rien n'a pu etre depose chez l'appelant.
pub fn lit(node: usize, offset: usize, wanted: usize, mut depose: impl FnMut(usize, &[u8]) -> bool) -> Result<usize, Refus> {
    partage::coherence_avant_lecture(node);
    let mut tampon = alloc::vec![0u8; wanted.min(TRANCHE_COPIE)];
    let mut copies = 0usize;
    while copies < wanted {
        let n = (wanted - copies).min(tampon.len());
        let got = backing::read_at(node, offset + copies, &mut tampon[..n]);
        if got == 0 {
            break;
        }
        if !depose(copies, &tampon[..got]) {
            return if copies > 0 { Ok(copies) } else { Err(Refus::Adresse) };
        }
        copies += got;
        // PAS d'arret sur une lecture courte : `backing::read_at` s'arrete a
        // la frontiere d'une etendue du disque paresseux (64 Kio), sans que ce
        // soit la fin du fichier. Rendre ce morceau a l'appelant donnait des
        // `read`/`pread` courts au milieu d'un fichier ordinaire -- ce
        // qu'aucun lecteur n'attend : la JVM lisait des classes tronquees
        // dans `lib/modules` (ClassFormatError). Seul `got == 0` est la fin.
    }
    Ok(copies)
}

/// Ecrit dans un `memfd` creux et l'agrandit au besoin. Les pages recoivent
/// les octets AVANT que la taille ne les rende visibles.
/// Serialise les ecritures par descripteur dans les `memfd` creux
/// (BOUCHAUD_MEMFD_CREUX_SERIALISE_V1). Dormant : tenu pendant l'allocation.
pub static ECRITURES_CREUX: SleepMutex<()> = SleepMutex::new(());

pub fn ecrit_creux(node: usize, debut: usize, data: &[u8]) -> Result<usize, Refus> {
    let Some(fin) = debut.checked_add(data.len()).filter(|fin| *fin <= ramfs::MAX_CREUX) else {
        return Err(Refus::TropGrand);
    };
    let ecrits = partage::ecrit_creux(node, debut, data);
    if ecrits == 0 && fin > debut {
        return Err(Refus::Place);
    }
    let mut fs = ramfs::fs();
    let creux = &mut fs.nodes[node].creux;
    *creux = (*creux).max(debut + ecrits);
    fs.touche(node);
    Ok(ecrits)
}

/// Un fichier qui atteindrait `fin` doit-il quitter le tas
/// (BOUCHAUD_GROS_FICHIERS_V1) ? Jamais sous `/persist`.
pub fn doit_grossir(fs: &ramfs::FileSystem, node: usize, fin: usize) -> bool {
    fin > ramfs::SEUIL_GROS && fs.nodes[node].creux == 0
        && fs.racine_durable(node) != Some(ramfs::Durable::Persist)
}

/// Agrandit un fichier ordinaire, zeros a la fin. La longueur vient d'un
/// programme : `resize` seul ferait paniquer le noyau quand le tas n'a pas de
/// bloc assez grand. `false` = plus de place.
pub fn agrandit(content: &mut Vec<u8>, longueur: usize) -> bool {
    if longueur <= content.len() {
        return true;
    }
    let manque = longueur - content.len();
    if content.try_reserve(manque).is_err() && content.try_reserve_exact(manque).is_err() {
        return false;
    }
    content.resize(longueur, 0);
    true
}

/// Change la taille d'un fichier que l'appelant tient.
pub fn retaille(node: usize, length: usize) -> Result<(), Refus> {
    if length > ramfs::MAX_CREUX {
        return Err(Refus::TropGrand);
    }
    // BOUCHAUD_MEMFD_CREUX_SERIALISE_V1 : une troncature d'un fichier creux
    // choisit la taille logique, efface les pages au-dela, puis la publie ;
    // une ecriture creuse fait les memes pas dans l'autre sens. Les deux
    // doivent s'exclure : sinon une reduction efface le contenu d'une page
    // qu'une ecriture concurrente vient de remplir (donnees perdues), ou la
    // taille `creux` publiee ne designe plus les pages reellement remplies.
    // Le meme verrou dormant que l'ecriture, pris AVANT `fs` comme elle.
    let _ecriture = ECRITURES_CREUX.lock();
    let (nomme, creux, grossir) = {
        let fs = ramfs::fs();
        // Un `memfd` vide sait devenir creux sans rien recopier.
        let direct = fs.est_anonyme(node) && fs.nodes[node].content.is_empty();
        (!fs.est_anonyme(node), fs.nodes[node].creux != 0, !direct && doit_grossir(&fs, node, length))
    };
    if grossir && partage::grossit(node).is_none() {
        return Err(Refus::Place);
    }
    if nomme && creux && length == 0 {
        // Vide, un fichier nomme reprend la forme ordinaire. Ses pages encore
        // projetees se relisent a zero.
        partage::efface_creux_apres(node, 0);
        let mut fs = ramfs::fs();
        fs.nodes[node].creux = 0;
        partage::abandonne(node);
        fs.touche(node);
        return Ok(());
    }
    let mut fs = ramfs::fs();
    match fs.retaille_creux(node, length) {
        Some(Ok(ancienne)) => {
            drop(fs);
            if length < ancienne {
                partage::efface_creux_apres(node, length);
            }
            return Ok(());
        }
        Some(Err(())) => return Err(Refus::TropGrand),
        None => {}
    }
    if length > ramfs::MAX_FILE_SIZE {
        return Err(Refus::TropGrand);
    }
    let content = &mut fs.nodes[node].content;
    content.truncate(length);
    if !agrandit(content, length) {
        return Err(Refus::Place);
    }
    fs.touche(node); // BOUCHAUD_MTIME_STABLE_V1
    Ok(())
}

/// Ecrit `count` octets dans `node`, a `offset`, que l'appelant tient. `prend`
/// rend les octets a une position donnee, ou `None` si l'adresse est mauvaise.
pub fn ecrit(node: usize, offset: usize, count: usize, prend: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Result<usize, Refus> {
    if !atelier::rend_modifiable(node) {
        return Err(Refus::Systeme);
    }
    // BOUCHAUD_MEMFD_CREUX_ATOMIQUE_V1 : le mode creux se juge SOUS le
    // verrou des ecritures creuses. Juge avant, il pouvait changer
    // entre le test et la prise (troncature a zero, puis ecriture
    // ordinaire) : l'ecriture creuse en retard aurait alors republie
    // une taille logique qui masque les octets ecrits entre-temps.
    // Un petit fichier nomme ne prend pas ce verrou global.
    let Some(fin) = offset.checked_add(count) else { return Err(Refus::TropGrand) };
    let voulu = {
        let fs = ramfs::fs();
        fs.est_anonyme(node) || fs.nodes[node].creux != 0 || doit_grossir(&fs, node, fin)
    };
    let ecriture = if voulu { Some(ECRITURES_CREUX.lock()) } else { None };
    // Rejuge sous le verrou : un autre ecrivain a pu s'en charger.
    let grossir = ecriture.is_some() && fin <= ramfs::MAX_CREUX && doit_grossir(&ramfs::fs(), node, fin);
    if grossir && partage::grossit(node).is_none() {
        return Err(Refus::Place);
    }
    if ecriture.is_some() && partage::est_creux(node) {
        let _ecriture = ecriture;
        let mut ecrits = 0usize;
        while ecrits < count {
            let n = (count - ecrits).min(TRANCHE_COPIE);
            let r = prend(ecrits, n).ok_or(Refus::Adresse).and_then(|data| ecrit_creux(node, offset.saturating_add(ecrits), &data));
            match r {
                Ok(n) if n > 0 => ecrits += n,
                _ if ecrits > 0 => break,
                autre => return autre,
            }
        }
        return Ok(ecrits);
    }
    // Garde jusqu'au bout pour un memfd : rendu ici, un `ftruncate`
    // pouvait le rendre creux avant l'ecriture ordinaire, dont les
    // octets seraient alors invisibles.
    let _ecriture = ecriture;
    let data = prend(0, count).ok_or(Refus::Adresse)?;
    // Meme discipline que `write` : la table des descripteurs est deja
    // rendue ; tout se fait sous une seule prise de `fs()`.
    let mut fs = ramfs::fs();
    if fs.nodes[node].creux != 0 {
        // Devenu gros pendant la copie : reprendre par l'autre chemin.
        drop(fs);
        drop(_ecriture);
        return ecrit(node, offset, count, prend);
    }
    let content = &mut fs.nodes[node].content;
    let end = offset.saturating_add(data.len());
    if end > ramfs::MAX_FILE_SIZE {
        return Err(Refus::TropGrand);
    }
    if !agrandit(content, end) {
        return Err(Refus::Place);
    }
    content[offset..end].copy_from_slice(&data);
    fs.touche(node); // BOUCHAUD_MTIME_STABLE_V1
    drop(fs);
    partage::coherence_apres_ecriture(node, offset, &data);
    Ok(data.len())
}

/// Le contenu et le nom de ce nœud sont sur le disque au retour, s'il vit sous
/// une racine durable. `Disque` : la barriere a echoue.
pub fn synchronise(idx: usize) -> Result<(), Refus> {
    let refus = |e| if e == super::durabilite::Echec::Plein { Refus::Place } else { Refus::Disque };
    // Le grand volume d'abord : il porte aussi le profil du navigateur, sous `/persist`.
    if atelier::sous_racine(idx) {
        partage::coherence_avant_lecture(idx);
        atelier::synchronise().map(drop).map_err(refus)
    } else if persistance::sous_racine(idx) {
        partage::coherence_avant_lecture(idx);
        persistance::synchronise().map(drop).map_err(refus)
    } else if super::cle_usb::sous_racine(idx) {
        partage::coherence_avant_lecture(idx);
        if super::cle_usb::synchronise(idx) { Ok(()) } else { Err(Refus::Disque) }
    } else {
        Ok(())
    }
}
