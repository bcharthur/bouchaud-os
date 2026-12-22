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
    /// BOUCHAUD_GROS_FICHIERS_V1 : les pages SONT le contenu d'un fichier
    /// nomme. Elles restent sans descripteur ni projection, jusqu'a `abandonne`.
    garde: bool,
    /// Une projection partagee modifiable a existe depuis la derniere recopie :
    /// le contenu a pu changer sans appel systeme.
    projete: bool,
    /// Empreinte du contenu a la derniere recopie.
    empreinte: u64,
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
        garde: false,
        projete: false,
        empreinte: 0,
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

/// Une projection partagee et modifiable de `node` vient d'etre prise.
pub fn note_projection_modifiable(node: usize) {
    if let Some(entry) = CACHE.lock().get_mut(&node) {
        entry.projete = true;
    }
}

pub fn demappe(node: usize) {
    let derniere = {
        let mut cache = CACHE.lock();
        let entry = cache.get_mut(&node)
            .expect("shared cache: unmap of unknown node");
        assert!(entry.mappages != 0, "shared cache: mapping ref underflow");
        let derniere = entry.mappages == 1 && entry.garde && entry.projete;
        // La derniere projection d'un gros fichier : son contenu a pu changer.
        // La tenir jusqu'apres le releve.
        if derniere { entry.ouverts += 1; }
        entry.mappages -= 1;
        derniere
    };
    if derniere {
        releve_projection(node);
        ferme(node);
        return;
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

/// Un gros fichier projete n'a pas d'autre copie a mettre a jour : seule sa
/// version doit dire au volume Atelier qu'il a change. L'appelant tient `node`.
fn releve_projection(node: usize) {
    {
        let mut cache = CACHE.lock();
        let Some(entry) = cache.get_mut(&node).filter(|e| e.garde && e.projete) else { return };
        // Encore projete : la prochaine recopie devra regarder de nouveau.
        entry.projete = entry.mappages != 0;
    }
    if crate::fs::ramfs::fs().racine_durable(node).is_none() {
        return;
    }
    let mut empreinte = 0xcbf2_9ce4_8422_2325u64;
    for (numero, frame) in present_pages(node) {
        let mots = crate::kernel::memory::phys_to_virt(frame) as *const u64;
        empreinte = (empreinte ^ numero).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for i in 0..PAGE_SIZE as usize / 8 {
            // Volatile : un processus peut ecrire dans la page projetee.
            empreinte = (empreinte.rotate_left(5) ^ unsafe { core::ptr::read_volatile(mots.add(i)) })
                .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    let change = {
        let mut cache = CACHE.lock();
        cache.get_mut(&node).is_some_and(|e| core::mem::replace(&mut e.empreinte, empreinte) != empreinte)
    };
    if change {
        crate::fs::ramfs::fs().touche(node);
    }
}

pub fn writeback(node: usize) {
    // Pin the node with a descriptor-style lifecycle reference so eviction
    // cannot free a frame after present_pages() snapshots it but before the
    // physical copy completes.
    ouvre(node);
    if est_creux(node) {
        releve_projection(node);
    } else {
        let pages = present_pages(node);
        writeback_pages(node, &pages);
    }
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
        if entry.evicting || entry.garde || entry.ouverts != 0 || entry.mappages != 0 {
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
        entry.ouverts == 0 && entry.mappages == 0 && !entry.evicting && !entry.garde
    }).count();
    (cache.len(), pages, orphans)
}

pub fn etat(node: usize) -> Option<(usize, usize, usize)> {
    CACHE
        .lock()
        .get(&node)
        .map(|entry| (entry.ouverts, entry.mappages, entry.pages.len()))
}

// BOUCHAUD_GROS_FICHIERS_V1 -- un fichier nomme de plus de `ramfs::SEUIL_GROS`
// quitte le tas : ses pages deviennent son contenu, comme pour un `memfd` creux.

/// Des pages remplies a l'avance, pas encore a un fichier.
pub struct PagesNeuves(Vec<u64>);

impl PagesNeuves {
    pub fn alloue(octets: usize) -> Option<Self> {
        let n = octets.div_ceil(PAGE_SIZE as usize);
        let mut v = Self(Vec::new());
        v.0.try_reserve_exact(n).ok()?;
        for _ in 0..n {
            v.0.push(vmm::alloc_frame()?);
        }
        Some(v)
    }
    /// `decalage` est un multiple de la page.
    pub fn remplit(&mut self, decalage: usize, octets: &[u8]) {
        debug_assert!(decalage % PAGE_SIZE as usize == 0);
        for (page, c) in self.0[decalage / PAGE_SIZE as usize..].iter().zip(octets.chunks(PAGE_SIZE as usize)) {
            unsafe { core::ptr::copy_nonoverlapping(c.as_ptr(), crate::kernel::memory::phys_to_virt(*page), c.len()) };
        }
    }
    fn couvre(&self) -> usize { self.0.len() * PAGE_SIZE as usize }
}

impl Drop for PagesNeuves {
    fn drop(&mut self) {
        for &frame in &self.0 {
            vmm::free_frame(frame);
        }
    }
}

/// Donne `pages` (deja remplies) a un fichier nomme, `fs` tenu : lecteurs et
/// ecrivains voient l'ancienne forme ou la nouvelle, jamais un melange. Une page
/// deja projetee reste la sienne. Faux : une page se charge en ce moment meme.
/// Ce qui reste dans `pages` est a rendre hors du verrou.
pub fn adopte(fs: &mut crate::fs::ramfs::FileSystem, node: usize, pages: &mut PagesNeuves, taille: usize) -> bool {
    let nomme = !fs.est_anonyme(node);
    {
        let mut cache = CACHE.lock();
        let entry = entree_locked(&mut cache, node);
        if entry.evicting || entry.pages.values().any(|p| !matches!(*p.state.lock(), SharedPageState::Present(_))) {
            return false;
        }
        let projete = entry.mappages != 0;
        for (numero, frame) in pages.0.iter_mut().enumerate() {
            let numero = numero as u64;
            if let Some(page) = entry.pages.get(&numero) {
                if let (false, SharedPageState::Present(ancienne)) = (projete, *page.state.lock()) {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            crate::kernel::memory::phys_to_virt(*frame),
                            crate::kernel::memory::phys_to_virt(ancienne),
                            PAGE_SIZE as usize,
                        );
                    }
                }
                continue;
            }
            entry.pages.insert(numero, Arc::new(SharedPage {
                numero,
                state: SpinLock::new(SharedPageState::Present(core::mem::replace(frame, u64::MAX))),
                waiters: WaitQueue::new(),
                pins: AtomicUsize::new(0),
            }));
        }
        entry.garde = nomme;
    }
    pages.0.retain(|&f| f != u64::MAX);
    fs.nodes[node].creux = taille;
    true
}

/// Fait passer `node` a la forme en pages. Rend la taille qu'il avait a cet
/// instant (zero compris : sa taille logique vaut alors 1, l'appelant ecrit
/// aussitot). L'appelant tient `node` et le verrou des ecritures creuses.
pub fn grossit(node: usize) -> Option<usize> {
    for _ in 0..200 {
        let vue = { crate::fs::ramfs::fs().nodes[node].content.len() };
        // Une marge : un ajout concurrent ne doit pas tout faire recommencer.
        let mut pages = PagesNeuves::alloue(vue + 64 * PAGE_SIZE as usize)?;
        let ancien = {
            let mut fs = crate::fs::ramfs::fs();
            let taille = fs.nodes[node].content.len();
            if taille > pages.couvre() {
                continue;
            }
            let contenu = core::mem::take(&mut fs.nodes[node].content);
            pages.remplit(0, &contenu);
            if adopte(&mut fs, node, &mut pages, taille.max(1)) {
                Some((taille, contenu))
            } else {
                fs.nodes[node].content = contenu;
                None
            }
        };
        // Le bloc du tas se rend hors verrou.
        if let Some((taille, _contenu)) = ancien {
            return Some(taille);
        }
        crate::kernel::task::sleep_ticks(1);
    }
    None
}

/// `fs` tenu : le contenu n'est plus aux pages (suppression, troncature a zero).
/// Elles partiront avec la derniere reference, ou a `balaie`.
pub fn abandonne(node: usize) {
    if let Some(entry) = CACHE.lock().get_mut(&node) {
        entry.garde = false;
        ABANDONNES.lock().push(node);
    }
}
static ABANDONNES: SpinLock<Vec<usize>> = SpinLock::new(Vec::new());

/// Rend les pages des fichiers supprimes que plus rien ne tient. A appeler sans
/// verrou, apres une suppression.
pub fn balaie() {
    let noeuds = {
        let mut a = ABANDONNES.lock();
        if a.is_empty() { return; }
        core::mem::take(&mut *a)
    };
    for node in noeuds {
        evince_si_orphelin(node);
    }
}

/// Copie le debut d'un gros fichier NOMME sans rien attendre, `fs` tenu : ses
/// pages ne peuvent alors pas etre abandonnees.
pub fn lit_garde(node: usize, sortie: &mut [u8]) {
    const LOT: usize = 64;
    for (lot, morceau) in sortie.chunks_mut(LOT * PAGE_SIZE as usize).enumerate() {
        let mut frames = [None; LOT];
        if let Some(entry) = CACHE.lock().get(&node) {
            let premiere = (lot * LOT) as u64;
            for (numero, page) in entry.pages.range(premiere..premiere + LOT as u64) {
                if let SharedPageState::Present(f) = *page.state.lock() {
                    frames[(numero - premiere) as usize] = Some(f);
                }
            }
        }
        for (dst, frame) in morceau.chunks_mut(PAGE_SIZE as usize).zip(frames) {
            match frame {
                Some(f) => unsafe {
                    core::ptr::copy_nonoverlapping(crate::kernel::memory::phys_to_virt(f), dst.as_mut_ptr(), dst.len())
                },
                None => dst.fill(0),
            }
        }
    }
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
