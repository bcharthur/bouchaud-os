// V14 clustered publication for immutable read-only file mappings.
//
// One hardware #PF remains the authority. After its page is validated and
// published, we opportunistically map a small number of following clean pages.
// Every candidate is revalidated under Mm after its frame has been acquired,
// so mmap/munmap/mprotect can race without publishing stale PTEs.

const FAULT_CLUSTER_MAX_PAGES: u64 = 16;
static FAULT_CLUSTER_ATTEMPTS: AtomicU64 = AtomicU64::new(0);
static FAULT_CLUSTER_MAPPED: AtomicU64 = AtomicU64::new(0);
static FAULT_CLUSTER_CACHE_MISS: AtomicU64 = AtomicU64::new(0);
static FAULT_CLUSTER_ALREADY: AtomicU64 = AtomicU64::new(0);
static FAULT_CLUSTER_ABORTS: AtomicU64 = AtomicU64::new(0);
static FAULT_CLUSTER_MAX_BATCH: AtomicU64 = AtomicU64::new(0);
static FAULT_CLUSTER_MM_LOCKS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
struct FaultClusterCandidate {
    page: u64,
    key: crate::kernel::clean_page_cache::Key,
    token: MappingToken,
    drapeaux: u64,
}

fn fault_cluster_candidates(
    regions: &crate::kernel::vma::Carte,
    current_page: u64,
) -> Vec<FaultClusterCandidate> {
    let page_size = crate::kernel::vmm::PAGE_SIZE;
    let Some(current) = crate::kernel::vma::trouve(regions, current_page) else {
        return Vec::new();
    };
    if current.drapeaux & crate::kernel::vmm::PTE_USER == 0
        || current.drapeaux & crate::kernel::vmm::PTE_WRITE != 0
    {
        return Vec::new();
    }
    let (node, mapping_start, file_offset, file_size) = match current.backing {
        PromesseBacking::File { node, mapping_start, file_offset, file_size } =>
            (node, mapping_start, file_offset, file_size),
        _ => return Vec::new(),
    };
    if !crate::fs::backing::is_disk_backed(node) { return Vec::new(); }
    let Some(generation) = crate::fs::backing::generation(node) else {
        return Vec::new();
    };
    let data_end = mapping_start.saturating_add(file_size);
    let effective_id = current.id;
    let mut out = Vec::with_capacity(FAULT_CLUSTER_MAX_PAGES as usize);

    for index in 1..=FAULT_CLUSTER_MAX_PAGES {
        let Some(next) = current_page.checked_add(page_size.saturating_mul(index)) else { break; };
        let Some(next_end) = next.checked_add(page_size) else { break; };
        if next < mapping_start || next_end > data_end { break; }
        let Some(region) = crate::kernel::vma::trouve(regions, next) else { break; };
        if region.id != effective_id
            || region.drapeaux & crate::kernel::vmm::PTE_USER == 0
            || region.drapeaux & crate::kernel::vmm::PTE_WRITE != 0
        {
            break;
        }
        let unique = regions.recouvrantes(next, next_end).filter(|candidate| {
            matches!(candidate.backing, PromesseBacking::File { .. })
        }).count() == 1;
        if !unique { break; }
        match region.backing {
            PromesseBacking::File {
                node: region_node,
                mapping_start: region_start,
                file_offset: region_offset,
                ..
            } if region_node == node
                && region_start == mapping_start
                && region_offset == file_offset => {}
            _ => break,
        }
        let offset = file_offset.saturating_add(next.saturating_sub(mapping_start));
        if offset % page_size != 0 { break; }
        let Some(token) = mapping_token(regions, next) else { break; };
        out.push(FaultClusterCandidate {
            page: next,
            key: crate::kernel::clean_page_cache::Key { node, offset, generation },
            token,
            drapeaux: region.drapeaux,
        });
    }
    out
}

fn fault_cluster_after_clean(
    processus: &Arc<Process>,
    fault_pml4: u64,
    regions: &crate::kernel::vma::Carte,
    current_page: u64,
) {
    let candidates = fault_cluster_candidates(regions, current_page);
    if candidates.is_empty() { return; }

    // Phase 1, sans Mm : prendre toutes les references du cache. Sur le run
    // Ladybird elles sont deja chaudes grace au readahead (cache_miss=0).
    // L'ancienne boucle reprenait pourtant Mm une fois PAR page, jusqu'a seize
    // fois, et mettait les autres threads du renderer en rotation.
    let mut ready = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        FAULT_CLUSTER_ATTEMPTS.fetch_add(1, Ordering::Relaxed);
        let Some(frame) = crate::kernel::clean_page_cache::acquire(candidate.key) else {
            FAULT_CLUSTER_CACHE_MISS.fetch_add(1, Ordering::Relaxed);
            break;
        };
        ready.push((candidate, frame));
    }
    if ready.is_empty() { return; }

    // Phase 2 : une seule transaction Mm publie toute la grappe. Chaque token
    // reste revalide individuellement ; mmap/munmap/mprotect peuvent donc
    // toujours invalider proprement le reste de la grappe.
    let mut mapped_batch = 0u64;
    let mut releases = Vec::with_capacity(ready.len());
    let mut aborted = false;
    FAULT_CLUSTER_MM_LOCKS.fetch_add(1, Ordering::Relaxed);
    {
        let mut mm = processus.mm.lock();
        for (candidate, frame) in ready {
            if aborted {
                releases.push(candidate.key);
                continue;
            }
            if mm.space.pml4() != fault_pml4
                || mapping_token(&mm.promesses, candidate.page).as_ref() != Some(&candidate.token)
            {
                aborted = true;
                releases.push(candidate.key);
            } else if mm.space.translate(candidate.page).is_some() {
                FAULT_CLUSTER_ALREADY.fetch_add(1, Ordering::Relaxed);
                releases.push(candidate.key);
            } else if mm.space.map_foreign_accounted(
                candidate.page,
                frame,
                candidate.drapeaux,
                crate::kernel::vmm::ResidentKind::FilePrivate,
            ) {
                mm.clean_pages.push(CleanPageMapping { virt: candidate.page, key: candidate.key });
                FAULT_CLUSTER_MAPPED.fetch_add(1, Ordering::Relaxed);
                mapped_batch += 1;
            } else {
                aborted = true;
                releases.push(candidate.key);
            }
        }
    }
    // Ne jamais prendre le cache de pages sous Mm : on rend les references
    // non publiees apres la transaction.
    for key in releases {
        crate::kernel::clean_page_cache::release(key);
    }
    if aborted { FAULT_CLUSTER_ABORTS.fetch_add(1, Ordering::Relaxed); }
    FAULT_CLUSTER_MAX_BATCH.fetch_max(mapped_batch, Ordering::Relaxed);
}

pub fn fault_cluster_stats() -> (u64, u64, u64, u64, u64, u64, u64) {
    (
        FAULT_CLUSTER_ATTEMPTS.load(Ordering::Relaxed),
        FAULT_CLUSTER_MAPPED.load(Ordering::Relaxed),
        FAULT_CLUSTER_CACHE_MISS.load(Ordering::Relaxed),
        FAULT_CLUSTER_ALREADY.load(Ordering::Relaxed),
        FAULT_CLUSTER_ABORTS.load(Ordering::Relaxed),
        FAULT_CLUSTER_MAX_BATCH.load(Ordering::Relaxed),
        FAULT_CLUSTER_MM_LOCKS.load(Ordering::Relaxed),
    )
}


// V16 - clustered anonymous demand paging.
//
// Le run SMP4 montre que le cluster fichier plafonne rapidement alors que le
// nombre total de faults continue de monter par dizaines de milliers : le gros
// volume restant est l'allocation Zero (heap/arenas/stacks). On ne pre-peuple
// PAS un VMA entier. La fenetre ne s'ouvre qu'apres une vraie sequence de faults
// et reste bornee. Apres une longue sequence confirmee elle peut atteindre 32
// pages (128 KiB), mais la pression memoire la rabat immediatement a 8 ou 2.
const ZERO_CLUSTER_CPUS: usize = 64;
// P19 PERF AB: default 32 pages on hardware; QEMU TCG opt-in: 8.
// Prefaulting holds the MM lock while touching zeroed pages; this is
// an EXPERIMENT, not a confirmed performance fix. Compare before/after.
#[cfg(feature = "p19-tcg-low-latency")]
const ZERO_CLUSTER_MAX_PAGES: u64 = 8;
#[cfg(not(feature = "p19-tcg-low-latency"))]
const ZERO_CLUSTER_MAX_PAGES: u64 = 32;
/// Par CPU, la suite de fautes en cours : espace, page attendue, longueur.
struct SuiteDeFautes {
    pml4: AtomicU64,
    attendue: AtomicU64,
    longueur: AtomicU64,
}
type SuitesParCpu = [SuiteDeFautes; ZERO_CLUSTER_CPUS];
const SUITES_VIDES: SuitesParCpu = [const { SuiteDeFautes {
    pml4: AtomicU64::new(u64::MAX),
    attendue: AtomicU64::new(u64::MAX),
    longueur: AtomicU64::new(0),
} }; ZERO_CLUSTER_CPUS];
static ZERO_SUITES: SuitesParCpu = SUITES_VIDES;
static PARTAGE_SUITES: SuitesParCpu = SUITES_VIDES;
static ZERO_CLUSTER_FAULTS: AtomicU64 = AtomicU64::new(0);
static ZERO_CLUSTER_TRIGGERED: AtomicU64 = AtomicU64::new(0);
static ZERO_CLUSTER_MAPPED: AtomicU64 = AtomicU64::new(0);
static ZERO_CLUSTER_ALREADY: AtomicU64 = AtomicU64::new(0);
static ZERO_CLUSTER_ABORTS: AtomicU64 = AtomicU64::new(0);
static ZERO_CLUSTER_MAX_BATCH: AtomicU64 = AtomicU64::new(0);

#[inline]
fn cluster_window(suites: &SuitesParCpu, fault_pml4: u64, page: u64) -> u64 {
    let cpu = crate::arch::x86_64::usermode::cpu_index().min(ZERO_CLUSTER_CPUS - 1);
    let suite = &suites[cpu];
    let sequential = suite.pml4.load(Ordering::Relaxed) == fault_pml4
        && suite.attendue.load(Ordering::Relaxed) == page;
    let run = if sequential {
        suite.longueur.fetch_add(1, Ordering::Relaxed) + 1
    } else {
        suite.longueur.store(1, Ordering::Relaxed);
        1
    };
    suite.pml4.store(fault_pml4, Ordering::Relaxed);
    let adaptive: u64 = if run < 2 { 0 }
        else if run < 4 { 2 }
        else if run < 8 { 4 }
        else if run < 16 { 8 }
        else if run < 32 { 16 }
        else { 32 };
    let pressure_cap = match crate::kernel::memory_pressure::level() {
        crate::kernel::memory_pressure::Level::Normal => ZERO_CLUSTER_MAX_PAGES,
        crate::kernel::memory_pressure::Level::Low => 8,
        crate::kernel::memory_pressure::Level::Critical => 2,
    };
    let window = adaptive.min(pressure_cap);
    let step = crate::kernel::vmm::PAGE_SIZE;
    suite.attendue.store(
        page.saturating_add(step.saturating_mul(window.saturating_add(1))),
        Ordering::Relaxed,
    );
    window
}

fn zero_cluster_window(fault_pml4: u64, page: u64) -> u64 {
    ZERO_CLUSTER_FAULTS.fetch_add(1, Ordering::Relaxed);
    cluster_window(&ZERO_SUITES, fault_pml4, page)
}

fn fault_cluster_after_zero(
    processus: &Arc<Process>,
    fault_pml4: u64,
    current_page: u64,
    effective_id: u64,
    expected_flags: u64,
) {
    let window = zero_cluster_window(fault_pml4, current_page).min(ZERO_CLUSTER_MAX_PAGES);
    if window == 0 { return; }
    ZERO_CLUSTER_TRIGGERED.fetch_add(1, Ordering::Relaxed);
    let step = crate::kernel::vmm::PAGE_SIZE;
    let mut mapped_batch = 0u64;
    let mut mm = processus.mm.lock();
    if mm.space.pml4() != fault_pml4 { ZERO_CLUSTER_ABORTS.fetch_add(1, Ordering::Relaxed); return; }
    for n in 1..=window {
        let next = current_page.saturating_add(step.saturating_mul(n));
        // Extraire les metadonnees du VMA dans un petit scope : on ne garde
        // jamais une reference dans `mm.promesses` pendant qu'on emprunte
        // `mm.space` mutablement (important pour le borrow-checker du Guard).
        let candidate_flags = match crate::kernel::vma::trouve(&mm.promesses, next) {
            Some(region)
                if region.id == effective_id
                    && region.drapeaux == expected_flags
                    && matches!(region.backing, PromesseBacking::Zero) => region.drapeaux,
            _ => break,
        };
        if mm.space.translate(next).is_some() {
            ZERO_CLUSTER_ALREADY.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if !mm.space.map_alloc_accounted(
            next,
            step,
            candidate_flags,
            crate::kernel::vmm::ResidentKind::Anonymous,
        ) {
            ZERO_CLUSTER_ABORTS.fetch_add(1, Ordering::Relaxed);
            break;
        }
        // Ceci n'est PAS une faute materielle supplementaire : la page a ete
        // anticipee. `FAULTS_ZERO` reste donc le compteur des #PF Zero reels.
        ZERO_CLUSTER_MAPPED.fetch_add(1, Ordering::Relaxed);
        mapped_batch += 1;
    }
    ZERO_CLUSTER_MAX_BATCH.fetch_max(mapped_batch, Ordering::Relaxed);
}

pub fn zero_fault_cluster_stats() -> (u64, u64, u64, u64, u64, u64) {
    (
        ZERO_CLUSTER_FAULTS.load(Ordering::Relaxed),
        ZERO_CLUSTER_TRIGGERED.load(Ordering::Relaxed),
        ZERO_CLUSTER_MAPPED.load(Ordering::Relaxed),
        ZERO_CLUSTER_ALREADY.load(Ordering::Relaxed),
        ZERO_CLUSTER_ABORTS.load(Ordering::Relaxed),
        ZERO_CLUSTER_MAX_BATCH.load(Ordering::Relaxed),
    )
}

/// BOUCHAUD_GRAPPE_PARTAGEE_V1 : la suite d'une projection partagee.
///
/// Une image decodee, une surface de fenetre : des megaoctets de `memfd` lus
/// ou remplis dans l'ordre. Une faute par page de 4 Kio coutait 61 000 fautes
/// au decodeur d'images pour seize photos (Trigkey, 2026-12-25).
///
/// Meme contrat que la grappe anonyme : opportuniste, ouverte par une vraie
/// suite de fautes, bornee, et chaque page est revalidee sous Mm. Les frames
/// se prennent AVANT Mm (le cache partage peut dormir) et leurs baux se
/// rendent APRES.
fn fault_cluster_after_shared(
    processus: &Arc<Process>,
    fault_pml4: u64,
    current_page: u64,
    region: &crate::kernel::vma::Vma,
) {
    let PromesseBacking::SharedFile { node, mapping_start, file_offset, .. } = region.backing else {
        return;
    };
    let window = cluster_window(&PARTAGE_SUITES, fault_pml4, current_page);
    if window == 0 { return; }
    let step = crate::kernel::vmm::PAGE_SIZE;
    // Jamais au-dela de la fin du fichier : anticiper n'invente pas de page.
    let taille = crate::fs::backing::logical_len(node) as u64;
    let mut pretes = Vec::with_capacity(window as usize);
    for n in 1..=window {
        let next = current_page.saturating_add(step.saturating_mul(n));
        let source = file_offset.saturating_add(next.saturating_sub(mapping_start));
        if next.saturating_add(step) > region.fin || source.saturating_add(step) > taille { break; }
        let Some(bail) = crate::kernel::partage::page(node, source / step) else { break; };
        pretes.push((next, bail));
    }
    if pretes.is_empty() { return; }
    let mut mm = processus.mm.lock();
    if mm.space.pml4() != fault_pml4 { return; }
    for (next, bail) in &pretes {
        // La meme projection, avec les memes droits, sinon on s'arrete : un
        // munmap ou un mprotect est passe entre-temps.
        let inchangee = crate::kernel::vma::trouve(&mm.promesses, *next).is_some_and(|vue| {
            vue.id == region.id && vue.drapeaux == region.drapeaux && vue.backing == region.backing
        });
        if !inchangee { break; }
        if mm.space.translate(*next).is_some() { continue; }
        if !mm.space.map_foreign_accounted(
            *next,
            bail.frame(),
            region.drapeaux,
            crate::kernel::vmm::ResidentKind::Shared,
        ) {
            break;
        }
    }
}
