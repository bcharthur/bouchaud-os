//! BOUCHAUD_INOTIFY_V1 -- surveillance de fichiers : instances, emission, reveil.
//!
//! Le coeur (montres, file bornee, codage) est `inotify_core`, teste sur hote.
//! Ici : le registre des instances vivantes, l'emission depuis le RAMFS et le
//! reveil des lecteurs.
//!
//! # Verrous
//!
//! L'emission se fait SOUS le verrou VFS (`ramfs::fs()`), au moment ou le noeud
//! change. Les verrous d'ici sont des FEUILLES : on ne prend jamais le VFS en
//! les tenant, et `inotify_add_watch` pose sa montre sous le VFS (meme ordre :
//! VFS puis instance), si bien qu'un noeud supprime puis recycle ne reste
//! jamais surveille. Reveiller un lecteur (`notifie_cle`) prend d'autres
//! verrous : cela ne se fait PAS sous le VFS. Un fil noyau, lance a la premiere
//! instance, reveille les lecteurs dans les 20 ms.
//!
//! Sans instance, chaque point d'emission coute une lecture atomique.

use super::inotify_core::*;
use super::ramfs::{FileSystem, NodeKind};
use crate::kernel::sync::SpinLock;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

/// Instances ouvertes par processus : borne la memoire noyau d'un programme
/// qui en ouvre sans fin (Linux : 128).
pub const INSTANCES_MAX: usize = 128;

pub struct Etat {
    pub instance: Instance,
    /// Des evenements sont arrives depuis le dernier reveil.
    reveil: bool,
}

impl Drop for Etat {
    fn drop(&mut self) {
        VIVANTES.fetch_sub(1, AcqRel);
    }
}

static VIVANTES: AtomicUsize = AtomicUsize::new(0);
static REGISTRE: SpinLock<Vec<Weak<SpinLock<Etat>>>> = SpinLock::new(Vec::new());
static COOKIE: AtomicU32 = AtomicU32::new(1);
static FIL_LANCE: AtomicBool = AtomicBool::new(false);

/// Au moins une instance existe : les points d'emission doivent travailler.
#[inline]
pub fn actif() -> bool {
    VIVANTES.load(Acquire) != 0
}

/// Une instance neuve, ou `None` si la limite est atteinte.
pub fn cree() -> Option<Arc<SpinLock<Etat>>> {
    if VIVANTES.load(Acquire) >= INSTANCES_MAX * 8 {
        return None;
    }
    let etat = Arc::new(SpinLock::new(Etat { instance: Instance::new(), reveil: false }));
    VIVANTES.fetch_add(1, AcqRel);
    {
        let mut registre = REGISTRE.lock();
        registre.retain(|w| w.strong_count() != 0);
        registre.push(Arc::downgrade(&etat));
    }
    if !FIL_LANCE.swap(true, AcqRel) {
        crate::kernel::task::spawn_noyau(fil_reveil, "inotify-reveil");
    }
    Some(etat)
}

fn pour_chaque(mut f: impl FnMut(&mut Etat)) {
    let instances: Vec<Arc<SpinLock<Etat>>> = REGISTRE.lock().iter().filter_map(Weak::upgrade).collect();
    for i in instances {
        let mut e = i.lock();
        f(&mut e);
        if e.instance.lisible() {
            e.reveil = true;
        }
    }
}

fn nom_de(fs: &FileSystem, idx: usize) -> Vec<u8> {
    fs.nodes[idx].name_str().as_bytes().to_vec()
}

fn valide(fs: &FileSystem, idx: usize) -> bool {
    idx != 0 && fs.nodes.get(idx).is_some_and(|n| n.used)
}

/// Le contenu ou les droits du noeud viennent de changer.
pub fn modifie(fs: &FileSystem, idx: usize, masque: u32) {
    if !valide(fs, idx) {
        return;
    }
    let (parent, nom, dossier) = (fs.nodes[idx].parent, nom_de(fs, idx), fs.nodes[idx].kind == NodeKind::Dir);
    pour_chaque(|e| {
        e.instance.notifie(idx, masque, 0, b"", dossier);
        e.instance.notifie(parent, masque, 0, &nom, dossier);
    });
}

/// `idx` vient d'etre cree sous son parent.
pub fn cree_noeud(fs: &FileSystem, idx: usize) {
    if !valide(fs, idx) {
        return;
    }
    let (parent, nom, dossier) = (fs.nodes[idx].parent, nom_de(fs, idx), fs.nodes[idx].kind == NodeKind::Dir);
    pour_chaque(|e| e.instance.notifie(parent, IN_CREATE, 0, &nom, dossier));
}

/// `idx` va etre supprime : a appeler AVANT de le detacher. Ses montres, dans
/// toutes les instances, disparaissent avec lui.
pub fn supprime(fs: &FileSystem, idx: usize) {
    if !valide(fs, idx) {
        return;
    }
    let (parent, nom, dossier) = (fs.nodes[idx].parent, nom_de(fs, idx), fs.nodes[idx].kind == NodeKind::Dir);
    pour_chaque(|e| {
        e.instance.notifie(parent, IN_DELETE, 0, &nom, dossier);
        e.instance.notifie(idx, IN_DELETE_SELF, 0, b"", dossier);
        e.instance.oublie_noeud(idx);
    });
}

/// `idx` passe de (`ancien_parent`, `ancien_nom`) a son emplacement actuel :
/// a appeler APRES le renommage. Le meme cookie relie les deux moities.
pub fn renomme(fs: &FileSystem, idx: usize, ancien_parent: usize, ancien_nom: &[u8]) {
    if !valide(fs, idx) {
        return;
    }
    let cookie = COOKIE.fetch_add(1, Relaxed);
    let (parent, nom, dossier) = (fs.nodes[idx].parent, nom_de(fs, idx), fs.nodes[idx].kind == NodeKind::Dir);
    pour_chaque(|e| {
        e.instance.notifie(ancien_parent, IN_MOVED_FROM, cookie, ancien_nom, dossier);
        e.instance.notifie(parent, IN_MOVED_TO, cookie, &nom, dossier);
        e.instance.notifie(idx, IN_MOVE_SELF, 0, b"", dossier);
    });
}

fn fil_reveil() -> ! {
    let tick = (crate::kernel::timer::TICKS_PER_SECOND / 50).max(1);
    loop {
        crate::kernel::task::sleep_ticks(tick);
        let mut cles = Vec::new();
        {
            let instances: Vec<Arc<SpinLock<Etat>>> = REGISTRE.lock().iter().filter_map(Weak::upgrade).collect();
            for i in instances {
                let mut e = i.lock();
                if core::mem::take(&mut e.reveil) {
                    drop(e);
                    cles.push(crate::kernel::fd::cle_de(&i));
                }
            }
        }
        for c in cles {
            crate::kernel::fd::notifie_cle(c);
        }
    }
}
