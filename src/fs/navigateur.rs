//! BOUCHAUD_PROFIL_CHIFFRE_V1 : ce que le navigateur retient de la personne --
//! cookies, sites, historique, favoris -- vit dans le grand volume des qu'il est
//! chiffre.
//!
//! Son chemin ne change pas : `/persist/ladybird` et `/persist/ladybird-chrome`,
//! que connaissent le navigateur et les regles d'acces. Seul change le disque qui
//! les porte : la transaction du grand volume les ecrit sous [`DANS_LE_VOLUME`],
//! le montage les remet a leur place, et `/persist` cesse de les ecrire.
//!
//! La presence de [`DANS_LE_VOLUME`] dans la table commise fait foi : elle ecarte
//! toute copie que `/persist` porterait encore apres une coupure.

use core::sync::atomic::{AtomicU8, Ordering::{AcqRel, Acquire, Release}};
use super::ramfs::{FileSystem, NodeKind};

pub const NOMS: [&str; 2] = ["ladybird", "ladybird-chrome"];
/// Ce nom n'existe que dans la table du volume, jamais dans le dossier personnel.
pub const DANS_LE_VOLUME: &str = crate::kernel::security::chemins::PROFIL_CHIFFRE;

const DANS_PERSIST: u8 = 0;
/// Le grand volume les ecrit ; `/persist` les garde jusqu'a ce que ce soit commis.
const LES_DEUX: u8 = 1;
const VOLUME: u8 = 2;
static OU: AtomicU8 = AtomicU8::new(DANS_PERSIST);

/// Le grand volume ecrit-il le profil ?
pub fn au_volume() -> bool { OU.load(Acquire) != DANS_PERSIST }
/// `/persist` l'ignore-t-il ?
pub fn quitte_persist() -> bool { OU.load(Acquire) == VOLUME }

pub fn commence() { let _ = OU.compare_exchange(DANS_PERSIST, LES_DEUX, AcqRel, Acquire); }
/// Le volume n'a pas pu l'ecrire : `/persist` le porte encore, il en repond.
pub fn renonce() { let _ = OU.compare_exchange(LES_DEUX, DANS_PERSIST, AcqRel, Acquire); }
pub fn installe() { OU.store(VOLUME, Release); }

/// `/persist` porte-t-il un profil que le volume n'a pas ?
pub fn en_clair() -> bool {
    let fs = super::ramfs::fs();
    !quitte_persist() && fs.resolve("/persist", 0).is_some_and(|p| NOMS.iter().any(|n| fs.find_child(p, n).is_some()))
}

/// Les dossiers du profil, et leur nom.
pub fn dossiers(fs: &FileSystem) -> impl Iterator<Item = (usize, &'static str)> + '_ {
    let persist = fs.resolve("/persist", 0);
    NOMS.into_iter().filter_map(move |n| fs.find_child(persist?, n).map(|i| (i, n))).filter(|d| fs.nodes[d.0].kind == NodeKind::Dir)
}

/// Le montage a trouve le profil dans le volume : ce que `/persist` en a restaure
/// est perime. Rend le dossier ou le remettre.
pub fn reprend(fs: &mut FileSystem) -> Option<usize> {
    let persist = fs.resolve("/persist", 0)?;
    installe();
    for nom in NOMS {
        let Some(arbre) = fs.find_child(persist, nom).and_then(|i| fs.arbre(i).ok()) else { continue };
        for &n in arbre.iter().rev() { fs.libere_noeud(n); }
    }
    Some(persist)
}
