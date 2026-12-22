//! SMP-safe lifetime and page coordination for file-backed `MAP_SHARED`.
//!
//! The registry lock protects only node lookup and reference counters. Page
//! allocation, backing reads, writeback, and frame release always happen after
//! that lock has been dropped.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::kernel::sync::{SpinLock, WaitQueue};
use crate::kernel::vmm::{self, PAGE_SIZE};

#[derive(Clone, Copy)]
enum SharedPageState {
    Loading,
    Present(u64),
    Failed,
}

struct SharedPage {
    numero: u64,
    state: SpinLock<SharedPageState>,
    waiters: WaitQueue,
    pins: AtomicUsize,
}

fn pin_page(page: &SharedPage) {
    page.pins.fetch_update(Ordering::AcqRel, Ordering::Acquire, |pins| {
        pins.checked_add(1)
    }).expect("shared cache: transient pin overflow");
}

struct SharedPagePin {
    node: usize,
    page: Arc<SharedPage>,
}

impl Drop for SharedPagePin {
    fn drop(&mut self) {
        let previous = self.page.pins.fetch_sub(1, Ordering::AcqRel);
        assert!(previous != 0, "shared cache: transient pin underflow");
        if previous == 1 {
            evince_si_orphelin(self.node);
        }
    }
}

/// A frame may only be observed while this lease pins its SharedPage. The
/// node's durable mapping/open reference must be established before dropping
/// the lease after `map_foreign`.
pub struct SharedPageLease {
    pin: SharedPagePin,
    frame: u64,
}

impl SharedPageLease {
    pub fn frame(&self) -> u64 { self.frame }
}

struct Partagee {
    ouverts: usize,
    mappages: usize,
    /// Par numero de page : une faute retrouve sa page en O(log n) sous le
    /// verrou global, et non par un parcours de toutes les pages du noeud.
    pages: BTreeMap<u64, Arc<SharedPage>>,
    evicting: bool,
    lifecycle: Arc<WaitQueue>,
}

/// Par noeud. Le registre d'une Trigkey avec RustRover ouvert tient plus de
/// mille noeuds et quatre-vingt mille pages (`shared_cache_nodes=1171
/// shared_cache_pages=86395`, journal physique du 16 decembre) : un parcours
/// lineaire a chaque ouverture, fermeture ou faute, sous ce verrou unique,
/// faisait tourner tous les coeurs sur lui.
static CACHE: SpinLock<BTreeMap<usize, Partagee>> = SpinLock::new(BTreeMap::new());

fn entree_locked(cache: &mut BTreeMap<usize, Partagee>, node: usize) -> &mut Partagee {
    cache.entry(node).or_insert_with(|| Partagee {
        ouverts: 0,
        mappages: 0,
        pages: BTreeMap::new(),
        evicting: false,
        lifecycle: Arc::new(WaitQueue::new()),
    })
}

pub fn ouvre(node: usize) {
    loop {
        let wait = {
            let mut cache = CACHE.lock();
            let entry = entree_locked(&mut cache, node);
            if entry.evicting {
                Some((Arc::clone(&entry.lifecycle), entry.lifecycle.ticket()))
            } else {
                entry.ouverts += 1;
                None
            }
        };
        match wait { Some((queue, ticket)) => queue.wait_noyau(ticket), None => return }
    }
}

pub fn ferme(node: usize) {
    {
        let mut cache = CACHE.lock();
        let entry = cache.get_mut(&node)
            .expect("shared cache: close of unknown node");
        assert!(entry.ouverts != 0, "shared cache: descriptor ref underflow");
        entry.ouverts -= 1;
    }
    evince_si_orphelin(node);
}

/// Un nœud tenu le temps d'une operation, sans descripteur.
pub struct Reference(usize);

pub fn reference(node: usize) -> Reference {
    ouvre(node);
    Reference(node)
}

impl Drop for Reference {
    fn drop(&mut self) {
        ferme(self.0);
    }
}

pub fn mappe(node: usize) {
    loop {
        let wait = {
            let mut cache = CACHE.lock();
            let entry = entree_locked(&mut cache, node);
            if entry.evicting {
                Some((Arc::clone(&entry.lifecycle), entry.lifecycle.ticket()))
            } else {
                entry.mappages += 1;
                None
            }
        };
        match wait { Some((queue, ticket)) => queue.wait_noyau(ticket), None => return }
    }
}

/// Duplique une reference deja detenue par le Mm parent en cours de fork.
pub fn retient_mappage(node: usize) -> bool {
    let mut cache = CACHE.lock();
    let Some(entry) = cache.get_mut(&node) else {
        return false;
    };
    if entry.evicting || entry.mappages == 0 {
        return false;
    }
    let Some(mappages) = entry.mappages.checked_add(1) else { return false; };
    entry.mappages = mappages;
    true
}

pub fn demappe(node: usize) {
    {
        let mut cache = CACHE.lock();
        let entry = cache.get_mut(&node)
            .expect("shared cache: unmap of unknown node");
        assert!(entry.mappages != 0, "shared cache: mapping ref underflow");
        entry.mappages -= 1;
    }
    evince_si_orphelin(node);
}

/// Return the unique physical frame for `(node, numero)`.
///
/// A registry miss publishes `Loading` before allocation and I/O. Contenders
/// clone the stable page object, drop every spin lock, and sleep on its queue.
pub fn page(node: usize, numero: u64) -> Option<SharedPageLease> {
    let (page, loader) = loop {
        let result = {
            let mut cache = CACHE.lock();
            let entry = entree_locked(&mut cache, node);
            if entry.evicting {
                Err((Arc::clone(&entry.lifecycle), entry.lifecycle.ticket()))
            } else if let Some(page) = entry.pages.get(&numero) {
                pin_page(page);
                Ok((Arc::clone(page), false))
            } else {
                let page = Arc::new(SharedPage {
                    numero,
                    state: SpinLock::new(SharedPageState::Loading),
                    waiters: WaitQueue::new(),
                    pins: AtomicUsize::new(1),
                });
                entry.pages.insert(numero, Arc::clone(&page));
                Ok((page, true))
            }
        };
        match result {
            Ok(result) => break result,
            Err((queue, ticket)) => queue.wait_noyau(ticket),
        }
    };
    let pin = SharedPagePin { node, page: Arc::clone(&page) };

    if loader {
        let result = vmm::alloc_frame().and_then(|frame| {
            let debut = (numero * PAGE_SIZE) as usize;
            let dst = crate::kernel::memory::phys_to_virt(frame);
            let bytes = unsafe {
                core::slice::from_raw_parts_mut(dst, PAGE_SIZE as usize)
            };
            // alloc_frame() zeroes the complete page. A tail page therefore
            // has explicit zero-fill semantics, but a short read before EOF is
            // an I/O failure and must never be published as Present.
            // Une page neuve d'un `memfd` creux est un trou : des zeros, sans
            // lecture (elle reviendrait chercher cette meme page).
            let logical = if est_creux(node) { 0 } else { crate::fs::backing::logical_len(node) };
            let expected = logical.saturating_sub(debut).min(PAGE_SIZE as usize);
            let got = crate::fs::backing::read_at(node, debut, &mut bytes[..expected]);
            if got == expected {
                Some(frame)
            } else {
                vmm::free_frame(frame);
                None
            }
        });
        *page.state.lock() = match result {
            Some(frame) => SharedPageState::Present(frame),
            None => SharedPageState::Failed,
        };
        page.waiters.wake_all();
        // The last mapping/descriptor may have disappeared while this loader
        // was outside CACHE doing I/O. Re-run orphan collection now; otherwise
        // no later lifecycle event is guaranteed to reclaim the frame.
        evince_si_orphelin(node);
        return result.map(|frame| SharedPageLease { pin, frame });
    }

    loop {
        let ticket = page.waiters.ticket();
        let state = page.state.lock();
        match *state {
            SharedPageState::Present(frame) => return Some(SharedPageLease { pin, frame }),
            SharedPageState::Failed => return None,
            SharedPageState::Loading => {
                drop(state);
                page.waiters.wait_noyau(ticket);
            }
        }
    }
}

fn present_pages(node: usize) -> Vec<(u64, u64)> {
    present_pages_dans(node, 0, u64::MAX)
}

/// Les pages presentes dont le numero est dans `[debut, fin)`. Une ecriture de
/// quelques octets ne parcourt que les pages qu'elle touche.
fn present_pages_dans(node: usize, debut: u64, fin: u64) -> Vec<(u64, u64)> {
    if debut >= fin {
        return Vec::new();
    }
    loop {
        let snapshot = {
            let cache = CACHE.lock();
            let Some(entry) = cache.get(&node) else {
                return Vec::new();
            };
            if entry.evicting {
                Err((Arc::clone(&entry.lifecycle), entry.lifecycle.ticket()))
            } else {
                Ok(entry.pages.range(debut..fin).map(|(_, page)| Arc::clone(page)).collect::<Vec<_>>())
            }
        };
        match snapshot {
            Ok(pages) => return pages.iter().filter_map(|page| {
                let state = page.state.lock();
                match *state {
                    SharedPageState::Present(frame) => Some((page.numero, frame)),
                    _ => None,
                }
            }).collect(),
            Err((queue, ticket)) => queue.wait_noyau(ticket),
        }
    }
}

fn writeback_pages(node: usize, pages: &[(u64, u64)]) {
    if crate::fs::backing::is_disk_backed(node) || pages.is_empty() {
        return;
    }
    // Le contenu du RAMFS est modifie sous `fs()` (RankedSpinLock) : c'est
    // ce verrou, et non le gros verrou, qui ordonne cette recopie avec toute
    // lecture ou ecriture concurrente du fichier.
    let mut fs = crate::fs::ramfs::fs();
    let durable = fs.racine_durable(node).is_some();
    let mut modifie = false;
    for &(numero, frame) in pages {
        let debut = (numero * PAGE_SIZE) as usize;
        if debut >= fs.nodes[node].content.len() {
            continue;
        }
        let fin = core::cmp::min(fs.nodes[node].content.len(), debut + PAGE_SIZE as usize);
        let source = crate::kernel::memory::phys_to_virt(frame);
        let cible = &mut fs.nodes[node].content[debut..fin];
        if durable {
            // Le volume Atelier identifie les contenus par version. Ne la
            // changer que si des octets differents ont ete recopies. Comparer
            // et publier la meme copie, meme si le processus continue a ecrire.
            let mut tampon = [0u8; 256];
            for (i, dst) in cible.chunks_mut(tampon.len()).enumerate() {
                unsafe {
                    core::ptr::copy_nonoverlapping(source.add(i * tampon.len()), tampon.as_mut_ptr(), dst.len());
                }
                let src = &tampon[..dst.len()];
                if src != dst {
                    dst.copy_from_slice(src);
                    modifie = true;
                }
            }
        } else {
            unsafe { core::ptr::copy_nonoverlapping(source, cible.as_mut_ptr(), cible.len()); }
        }
    }
    if modifie { fs.touche(node); }
}

pub fn writeback(node: usize) {
    // Pin the node with a descriptor-style lifecycle reference so eviction
    // cannot free a frame after present_pages() snapshots it but before the
    // physical copy completes.
    ouvre(node);
    let pages = present_pages(node);
    writeback_pages(node, &pages);
    ferme(node);
}

pub fn writeback_tout() {
    let nodes: Vec<usize> = CACHE.lock().keys().copied().collect();
    for node in nodes {
        writeback(node);
    }
}

fn evince_si_orphelin(node: usize) {
    let (lifecycle, pages) = {
        let mut cache = CACHE.lock();
        let Some(entry) = cache.get_mut(&node) else {
            return;
        };
        if entry.evicting || entry.ouverts != 0 || entry.mappages != 0 {
            return;
        }
        if entry.pages.values().any(|page| page.pins.load(Ordering::Acquire) != 0) {
            return;
        }
        // A caller still materialising a page will retry eviction when its
        // descriptor/mapping reference is eventually released.
        if entry.pages.values().any(|page| {
            matches!(*page.state.lock(), SharedPageState::Loading)
        }) {
            return;
        }
        entry.evicting = true;
        let lifecycle = Arc::clone(&entry.lifecycle);
        let pages = core::mem::take(&mut entry.pages);
        (lifecycle, pages)
    };

    let anonyme = {
        crate::fs::ramfs::fs().est_anonyme(node)
    };
    let pages: Vec<(u64, u64)> = pages
        .values()
        .filter_map(|page| match *page.state.lock() {
            SharedPageState::Present(frame) => Some((page.numero, frame)),
            _ => None,
        })
        .collect();
    if !anonyme {
        writeback_pages(node, &pages);
    }
    for (_, frame) in pages {
        vmm::free_frame(frame);
    }
    // Le nom a pu disparaitre pendant la recopie : `libere_noeud` a vu cette
    // entree et nous a laisse le nœud (BOUCHAUD_SUPPRIME_OUVERT_V1). On rejuge
    // donc sous `fs()`, qui ordonne les deux.
    //
    // Retire l'ancienne generation avant que RAMFS puisse recycler son index.
    // L'ordre RAMFS -> CACHE ne couvre ni writeback, ni liberation de frames,
    // ni reveil. Les chemins CACHE qui touchent RAMFS le relachent d'abord.
    let mut fs = crate::fs::ramfs::fs();
    {
        let mut cache = CACHE.lock();
        if cache.get(&node).is_some_and(|entry| Arc::ptr_eq(&entry.lifecycle, &lifecycle)) {
            debug_assert!(cache[&node].evicting);
            cache.remove(&node);
        }
    }
    fs.libere_anonyme(node);
    drop(fs);
    lifecycle.wake_all();
}

pub fn statistiques() -> (usize, usize) {
    let cache = CACHE.lock();
    (cache.len(), cache.values().map(|entry| entry.pages.len()).sum())
}

/// (nodes, pages, nodes without durable refs that await a loader/pin).
pub fn lifetime_stats() -> (usize, usize, usize) {
    let cache = CACHE.lock();
    let pages = cache.values().map(|entry| entry.pages.len()).sum();
    let orphans = cache.values().filter(|entry| {
        entry.ouverts == 0 && entry.mappages == 0 && !entry.evicting
    }).count();
    (cache.len(), pages, orphans)
}

pub fn etat(node: usize) -> Option<(usize, usize, usize)> {
    CACHE
        .lock()
        .get(&node)
        .map(|entry| (entry.ouverts, entry.mappages, entry.pages.len()))
}

// BOUCHAUD_MEMFD_CREUX_V1 -- un `memfd` creux n'a pas de contenu RAMFS : ses
// pages vivent ICI et nulle part ailleurs, jusqu'a la disparition du nœud.
// L'appelant tient un descripteur ou une projection : le nœud n'est donc
// jamais en cours d'eviction pendant ces copies.

pub fn est_creux(node: usize) -> bool {
    crate::fs::ramfs::fs().nodes[node].creux != 0
}

/// Copie `[decalage, decalage + sortie.len())` ; un trou se lit a zero.
pub fn lit_creux(node: usize, decalage: usize, sortie: &mut [u8]) {
    sortie.fill(0);
    if sortie.is_empty() {
        return;
    }
    ouvre(node);
    let fin = decalage + sortie.len();
    let (premiere, derniere) = (decalage as u64 / PAGE_SIZE, (fin as u64).div_ceil(PAGE_SIZE));
    for (numero, frame) in present_pages_dans(node, premiere, derniere) {
        let debut_page = (numero * PAGE_SIZE) as usize;
        let a = debut_page.max(decalage);
        let b = (debut_page + PAGE_SIZE as usize).min(fin);
        unsafe {
            core::ptr::copy_nonoverlapping(
                crate::kernel::memory::phys_to_virt(frame).add(a - debut_page),
                sortie[a - decalage..b - decalage].as_mut_ptr(),
                b - a,
            );
        }
    }
    ferme(node);
}

/// Ecrit `donnees` a `decalage`, en allouant les pages absentes. Rend le
/// nombre d'octets ecrits : moins que demande si la memoire manque.
pub fn ecrit_creux(node: usize, decalage: usize, donnees: &[u8]) -> usize {
    let mut ecrits = 0;
    while ecrits < donnees.len() {
        let position = decalage + ecrits;
        let dans_la_page = position % PAGE_SIZE as usize;
        let n = (PAGE_SIZE as usize - dans_la_page).min(donnees.len() - ecrits);
        let Some(bail) = page(node, position as u64 / PAGE_SIZE) else { break };
        unsafe {
            core::ptr::copy_nonoverlapping(
                donnees[ecrits..].as_ptr(),
                crate::kernel::memory::phys_to_virt(bail.frame()).add(dans_la_page),
                n,
            );
        }
        ecrits += n;
    }
    ecrits
}

/// Reduction : ce qui depasse `taille` doit se relire a zero si le fichier
/// est agrandi de nouveau.
pub fn efface_creux_apres(node: usize, taille: usize) {
    ouvre(node);
    for (numero, frame) in present_pages_dans(node, taille as u64 / PAGE_SIZE, u64::MAX) {
        let debut = taille.saturating_sub((numero * PAGE_SIZE) as usize);
        unsafe {
            core::ptr::write_bytes(
                crate::kernel::memory::phys_to_virt(frame).add(debut), 0, PAGE_SIZE as usize - debut);
        }
    }
    ferme(node);
}

// BOUCHAUD_MAP_SHARED_COHERENCE_ES_V1 -- `read`/`pread` et `write`/`pwrite`
// voient la meme memoire qu'un `mmap(MAP_SHARED)` du meme fichier.
//
// Les pages d'une projection partagee vivent ici (frames par noeud) ; le
// contenu RAMFS (`content`) n'en recevait une copie qu'a `msync` ou a
// l'eviction -- et JAMAIS pour un `memfd` anonyme. Un processus qui remplit
// un memfd par sa projection puis le passe a un fils qui le lit par `pread`
// (LibWasm -> cranelift-compiler) lisait des zeros : « out of bounds read ».
// POSIX exige la coherence ; Linux l'a par construction (un seul page cache).
//
// Sans projection (aucune page presente), ces deux fonctions ne font rien.

/// Avant une lecture par descripteur : recopie les pages projetees presentes
/// dans le contenu du noeud.
pub fn coherence_avant_lecture(node: usize) {
    if etat(node).is_none() || est_creux(node) {
        return;
    }
    // Meme copie et meme suivi de version que msync. Une lecture entre
    // l'ecriture mappee et msync ne doit pas masquer la modification.
    writeback(node);
}

/// Apres une ecriture par descripteur de `donnees` a `decalage` : reporte les
/// octets dans les pages deja projetees (les autres seront chargees depuis le
/// contenu a leur premiere faute).
pub fn coherence_apres_ecriture(node: usize, decalage: usize, donnees: &[u8]) {
    if donnees.is_empty() || etat(node).is_none() {
        return;
    }
    ouvre(node);
    let fin = decalage + donnees.len();
    let premiere = (decalage as u64) / PAGE_SIZE;
    let derniere = (fin as u64).div_ceil(PAGE_SIZE);
    for (numero, frame) in present_pages_dans(node, premiere, derniere) {
        let debut_page = (numero * PAGE_SIZE) as usize;
        let fin_page = debut_page + PAGE_SIZE as usize;
        let a = core::cmp::max(debut_page, decalage);
        let b = core::cmp::min(fin_page, fin);
        if a >= b {
            continue;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(
                donnees[a - decalage..b - decalage].as_ptr(),
                crate::kernel::memory::phys_to_virt(frame).add(a - debut_page),
                b - a,
            );
        }
    }
    ferme(node);
}
