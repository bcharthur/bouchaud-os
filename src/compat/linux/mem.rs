//! Memoire du processus : `brk`, `mmap`, `munmap`, `mprotect`, `mremap`.
//!
//! L'allocateur de musl (`mallocng`) demande sa memoire par `mmap` anonyme et
//! par `brk` ; un `ld.so` mappe les segments d'une bibliotheque partagee par
//! `mmap` de fichier puis ajuste les droits par `mprotect`. Les deux chemins
//! sont donc necessaires avant meme d'esperer lancer un binaire dynamique.
//!
//! Deux traitements pour un `mmap` de fichier, selon le mode demande :
//!
//! - `MAP_PRIVATE` : copie du contenu dans des pages appartenant au processus.
//!   C'est le cas de `ld.so` chargeant une bibliotheque ;
//! - `MAP_SHARED` : les pages viennent d'un **cache global** indexe par
//!   (fichier, numero de page). Deux processus qui mappent le meme fichier
//!   pointent alors sur les memes frames physiques, et `msync` repercute les
//!   ecritures dans le contenu du fichier. Sans ce cache, `MAP_SHARED` serait
//!   un mensonge : chacun travaillerait sur sa copie. Le cache et son cycle de
//!   vie vivent dans [`crate::kernel::partage`] ; ce module ne fait qu'y
//!   puiser et lui declarer les mappages qu'il cree.
//!
//! `/dev/fb0` suit une troisieme voie : ses pages sont celles de la memoire
//! video, empruntees telles quelles.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::kernel::abi::errno;
use crate::kernel::fd::FdKind;
use crate::kernel::partage;
use crate::kernel::task;
use crate::kernel::vma::{self, Backing, Vma};
use crate::kernel::vmm::{self, PAGE_SIZE};

static CLEAN_WRITE_REJECTS: AtomicU64 = AtomicU64::new(0);

// C22 isolated forensic probe: the failing KVM trials have an extra 132-KiB
// anonymous VMA at this address. Observe the syscall that creates or releases
// it; do NOT infer allocator ownership from the VMA address alone.
// Diagnostic branch only; the 6x6 verdict and RSS limit are untouched.
const C22_SUSPECT_VMA_START: u64 = 0x4000_0be1_b000;
const C22_SUSPECT_VMA_END: u64 = 0x4000_0be3_c000;
static C22_VMA_TRACE_EVENTS: AtomicU64 = AtomicU64::new(0);

fn c22_trace_vma_syscall(
    pid: u32,
    operation: &str,
    address: u64,
    length: u64,
    prot: u32,
    flags_or_advice: u32,
    result: i64,
) {
    if pid != 20 {
        return;
    }
    let overlaps_suspect = address < C22_SUSPECT_VMA_END
        && address.saturating_add(length) > C22_SUSPECT_VMA_START;
    // Record all successful brk changes for PID 20, including sub-page
    // extensions. A brk call may precede the 132-KiB VMA by many smaller
    // increments; filtering exclusively on 33 pages loses that history.
    let brk_change = operation == "brk_grow" || operation == "brk_shrink";
    if !brk_change && length != 33 * PAGE_SIZE && !overlaps_suspect {
        return;
    }
    // Bounded serial traffic: instrumentation must not itself create a
    // multi-second console backlog or perturb the scheduler under test.
    let seq = C22_VMA_TRACE_EVENTS.fetch_add(1, Ordering::Relaxed);
    if seq >= 64 {
        if seq == 64 {
            crate::serial_println!("[C22:MMAP] truncated=1 limit=64");
        }
        return;
    }
    let tid = task::try_current().map(|thread| thread.tid).unwrap_or(0);
    crate::serial_println!(
        "[C22:MMAP] seq={} t_ns={} pid={} tid={} op={} addr={:#x} len={} size_kio={} prot={:#x} flags_or_advice={:#x} result={}",
        seq,
        crate::kernel::timer::monotonic_ns(),
        pid,
        tid,
        operation,
        address,
        length,
        length / 1024,
        prot,
        flags_or_advice,
        result,
    );
}

fn execute_process_invalidation(
    _process: &Arc<task::Process>,
    invalidation: vmm::TlbInvalidation,
) {
    invalidation.execute();
}

/// BOUCHAUD_PROJECTION_NEUTRE_V1 : la mecanique est dans `kernel::projection`.
fn finish_mapping_replacement(
    process: &Arc<task::Process>,
    retirement: Option<vmm::UnmapRetirement>,
    shared_nodes: &[usize],
    clean_pages: &[crate::kernel::clean_page_cache::Key],
) {
    crate::kernel::projection::finit_remplacement(process, retirement, shared_nodes, clean_pages);
}

pub const PROT_NONE: u32 = 0;
pub const PROT_READ: u32 = 1;
pub const PROT_WRITE: u32 = 2;
pub const PROT_EXEC: u32 = 4;

pub const MAP_SHARED: u32 = 0x01;
pub const MAP_PRIVATE: u32 = 0x02;
pub const MAP_FIXED: u32 = 0x10;
pub const MAP_ANONYMOUS: u32 = 0x20;
pub const MAP_NORESERVE: u32 = 0x4000;
pub const MAP_POPULATE: u32 = 0x8000;
pub const MAP_FIXED_NOREPLACE: u32 = 0x100000;

/// Demandes refusees parce qu'elles violaient W^X.
///
/// Un compteur, et pas seulement un refus : une machine qui en accumule dit
/// qu'un programme du systeme demande une page inscriptible et executable, et
/// c'est une chose qu'on veut SAVOIR, pas seulement empecher.
static WX_REFUSES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Combien de demandes ont ete refusees pour violation de W^X.
pub fn wx_refuses() -> u64 {
    WX_REFUSES.load(core::sync::atomic::Ordering::Relaxed)
}

/// Traduit `PROT_*` en drapeaux de table de pages.
///
/// Rend `None` quand la demande viole W^X : une page a la fois inscriptible et
/// executable est exactement ce dont une injection de code a besoin, et rien
/// de plus. La sequence « ecrire, puis rendre executable » reste possible ;
/// c'est la COEXISTENCE des deux droits qui est refusee.
///
/// Le refus est explicite, et pas une correction silencieuse : retirer
/// discretement l'execution rendrait une page qui n'est pas celle qu'on a
/// demandee, et l'appelant s'en apercevrait par une faute loin de la cause.
pub fn prot_to_flags_verifie(prot: u32) -> Option<u64> {
    if crate::kernel::security::wx::prot_viole_wx(prot, PROT_WRITE, PROT_EXEC) {
        WX_REFUSES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        crate::serial_println!(
            "BOUCHAUD_WX_REFUSE prot={:#x} raison=inscriptible-et-executable",
            prot
        );
        return None;
    }
    Some(prot_to_flags(prot))
}

/// BOUCHAUD_JIT_RWX_V1 : la meme barriere, avec la SEULE exception admise.
///
/// Une demande inscriptible ET executable n'est acceptee que si les trois
/// conditions tiennent ensemble : la memoire est anonyme et privee (aucun
/// fichier, aucun autre processus ne la voit), et le processus porte
/// `JIT_RWX` -- que seul un lanceur Java installe par root recoit
/// (`policy::accorde_jit_rwx`). Tout le reste passe par
/// [`prot_to_flags_verifie`], qui refuse.
///
/// La premiere barriere (`security::memory`) applique la meme regle ; les
/// deux sont independantes, et il faut les deux pour qu'une page RWX existe.
pub fn prot_to_flags_verifie_jit(prot: u32, anonyme_prive: bool, capacite_jit_rwx: bool) -> Option<u64> {
    if crate::kernel::security::wx::exception_jit_rwx(
        prot,
        PROT_WRITE,
        PROT_EXEC,
        anonyme_prive,
        anonyme_prive,
        capacite_jit_rwx,
    ) {
        WX_JIT_ACCORDES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        return Some(prot_to_flags(prot));
    }
    prot_to_flags_verifie(prot)
}

/// Pages RWX accordees au titre de `JIT_RWX` : un compteur qui ne bouge que
/// pour un lanceur Java de confiance.
pub static WX_JIT_ACCORDES: AtomicU64 = AtomicU64::new(0);

/// Le processus courant porte-t-il `JIT_RWX` ? Lu AVANT tout verrou `mm` :
/// la politique prend les verrous de metadonnees et du registre.
fn capacite_jit_rwx_courante(prot: u32) -> bool {
    crate::kernel::security::wx::prot_viole_wx(prot, PROT_WRITE, PROT_EXEC)
        && crate::kernel::security::policy::current()
            .capabilities
            .contains(crate::kernel::security::capability::Capabilities::JIT_RWX)
}

/// Toute la plage `[addr, fin)` est-elle decrite par des VMA anonymes ?
fn plage_anonyme_privee(promesses: &[Vma], addr: u64, fin: u64) -> bool {
    let mut morceaux = alloc::vec::Vec::new();
    for vma in promesses {
        if vma.debut >= fin || vma.fin <= addr {
            continue;
        }
        if !matches!(vma.backing, Backing::Zero) {
            return false;
        }
        morceaux.push((vma.debut.max(addr), vma.fin.min(fin)));
    }
    crate::kernel::security::wx::plage_couverte(&mut morceaux, addr, fin)
}

/// Traduit `PROT_*` en drapeaux de table de pages, sans controle W^X.
///
/// Reserve aux appelants qui composent eux-memes une demande dont ils
/// savent qu'elle ne porte pas les deux droits -- `PROT_READ | PROT_WRITE`
/// pour une pile, par exemple. Tout ce qui vient de l'utilisateur passe par
/// [`prot_to_flags_verifie`].
pub fn prot_to_flags(prot: u32) -> u64 {
    if prot == PROT_NONE {
        return vmm::PTE_PRESENT | vmm::PTE_NO_EXEC;
    }

    let mut flags = vmm::PTE_PRESENT | vmm::PTE_USER;
    if prot & PROT_WRITE != 0 {
        flags |= vmm::PTE_WRITE;
    }
    if prot & PROT_EXEC == 0 {
        flags |= vmm::PTE_NO_EXEC;
    }
    flags
}

/// `brk` : deplace la fin du tas du processus.
///
/// `brk(0)` renvoie la valeur courante ; toute autre valeur tente de l'ajuster
/// et renvoie la valeur effective (Linux ne renvoie jamais d'erreur ici, la
/// libc compare simplement le retour a sa demande).
pub fn sys_brk(addr: u64) -> i64 {
    let process = task::current_process();
    let mut retirement = None;
    let (result, old_brk) = {
        let mut borrowed = process.mm.lock();
        if addr == 0 || addr < borrowed.brk_start {
            return borrowed.brk as i64;
        }

        let current = borrowed.brk;
        if croise_gem(&borrowed.promesses, addr.min(current), addr.max(current)) {
            return current as i64;
        }
        if addr > current {
            let start = (current + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
            let Some(end) = addr.checked_add(PAGE_SIZE - 1).map(|fin| fin & !(PAGE_SIZE - 1)) else {
                return current as i64;
            };
            if end > start {
                let growth = end - start;
                // BOUCHAUD_PLAGE_UTILISATEUR_V1 : comme Linux, le tas s'arrete
                // a la premiere region qui le suit et ne sort jamais de
                // l'espace utilisateur.
                if !plage_user_valide(start, growth)
                    || vma::chevauche(&borrowed.promesses, start, end)
                    || !borrowed.tient_sous_limite(growth) {
                    return current as i64;
                }
                vma::remplace(
                    &mut borrowed.promesses,
                    Vma {
                        id: vma::nouvelle_identite(),
                        debut: start,
                        fin: end,
                        drapeaux: prot_to_flags(PROT_READ | PROT_WRITE),
                        backing: Backing::Zero,
                    },
                );
            }
        } else if addr < current {
            let start = (addr + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
            let end = (current + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
            if end > start {
                vma::retire(&mut borrowed.promesses, start, end);
                retirement = Some((
                    borrowed.space.prepare_unmap(start, end - start),
                    borrowed.space.pml4(), start, end - start,
                ));
            }
        }
        borrowed.brk = addr;
        (addr as i64, current)
    };

    if let Some((retirement, pml4, start, len)) = retirement {
        task::retire_fault_range(pml4, start, len);
        execute_process_invalidation(&process, retirement.invalidation());
        process.mm.lock().space.finish_unmap(retirement);
    }
    // A growing brk can create an anonymous VMA without invoking mmap.
    // Trace only the aligned changed range, outside the MM lock. The same
    // 132-KiB/overlap filter and bounded serial budget apply.
    let new_brk = result as u64;
    if new_brk != old_brk {
        let (low, high, operation) = if new_brk > old_brk {
            (old_brk, new_brk, "brk_grow")
        } else {
            (new_brk, old_brk, "brk_shrink")
        };
        let start = low.saturating_add(PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
        let end = high.saturating_add(PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
        if end > start {
            c22_trace_vma_syscall(process.pid, operation, start, end - start, 0, 0, result);
        }
    }
    result
}


fn plage_user_valide(base: u64, length: u64) -> bool {
    vmm::is_user_range(base, length)
}

fn choisit_base_mmap(
    process: &mut task::MmState,
    addr: u64,
    length: u64,
    flags: u32,
) -> Result<u64, i64> {
    let fixed = flags & (MAP_FIXED | MAP_FIXED_NOREPLACE) != 0;

    if fixed {
        if addr == 0 || addr & (PAGE_SIZE - 1) != 0 {
            return Err(-errno::EINVAL);
        }
        let fin = addr.checked_add(length).ok_or(-errno::ENOMEM)?;
        if !plage_user_valide(addr, length) {
            return Err(-errno::ENOMEM);
        }
        if flags & MAP_FIXED_NOREPLACE != 0
            && vma::chevauche(&process.promesses, addr, fin)
        {
            return Err(-errno::EEXIST);
        }
        return Ok(addr);
    }

    if addr != 0 {
        let hint = addr & !(PAGE_SIZE - 1);
        if plage_user_valide(hint, length) {
            let fin = hint + length;
            if !vma::chevauche(&process.promesses, hint, fin) {
                return Ok(hint);
            }
        }
    }

    crate::kernel::projection::trouve_base(process, length).ok_or(-errno::ENOMEM)
}

fn installe_vma(
    process: &mut task::MmState,
    base: u64,
    length: u64,
    drapeaux: u64,
    backing: Backing,
    fixed: bool,
) -> crate::kernel::projection::Remplaces {
    crate::kernel::projection::installe_vma(process, base, length, drapeaux, backing, fixed)
}

fn croise_gem(promesses: &vma::Carte, debut: u64, fin: u64) -> bool {
    promesses.recouvrantes(debut, fin).any(|vma| {
        vma.chevauche(debut, fin) && matches!(vma.backing, Backing::GemGpu { .. })
    })
}

/// `mmap`.
pub fn sys_mmap(
    addr: u64,
    length: u64,
    prot: u32,
    flags: u32,
    fd: i32,
    offset: u64,
    // Un nœud anonyme deja cree (`shmat`), au lieu d'un neuf.
    noeud: Option<usize>,
) -> i64 {
    if length == 0
        || prot & !(PROT_READ | PROT_WRITE | PROT_EXEC) != 0
    {
        return -errno::EINVAL;
    }

    let map_type = flags & (MAP_SHARED | MAP_PRIVATE);
    if map_type != MAP_SHARED && map_type != MAP_PRIVATE {
        return -errno::EINVAL;
    }

    let length = match length.checked_add(PAGE_SIZE - 1) {
        Some(value) => value & !(PAGE_SIZE - 1),
        None => return -errno::ENOMEM,
    };

    if flags & MAP_ANONYMOUS == 0 && offset & (PAGE_SIZE - 1) != 0 {
        return -errno::EINVAL;
    }

    let process_rc = task::current_process();
    let fd_kind = process_rc.files.lock().get(fd).map(|desc| desc.kind.clone());
    let gpu: Option<(u64, vmm::BailGpu, u64)> = match &fd_kind {
        Some(FdKind::GpuAmd(client)) if flags & MAP_ANONYMOUS == 0 => {
            if map_type != MAP_SHARED || prot & PROT_EXEC != 0 { return -errno::EACCES; }
            match super::amdgpu::projette(client, offset, length) {
                // Ecriture combinee : la memoire de la carte se remplit surtout.
                Ok((depuis, bail, en_cache)) => Some((depuis, bail, if en_cache { 0 } else { vmm::PTE_PAT_PETITE_PAGE })),
                Err(e) => return e,
            }
        }
        #[cfg(feature = "banc-gpu-venus")]
        Some(FdKind::GpuRender(session)) if flags & MAP_ANONYMOUS == 0 => {
            if map_type != MAP_SHARED || prot & PROT_EXEC != 0 { return -errno::EACCES; }
            match crate::drivers::virtio_gpu::mappe_gem_venus(session, offset, length) {
                Ok((phys, bail)) => Some((phys, bail, vmm::PTE_NO_CACHE | vmm::PTE_WRITE_THROUGH)),
                Err(e) => return super::virtgpu::erreur(e),
            }
        }
        _ => None,
    };
    let ecran = process_rc.metadata.lock().ecran;
    // BOUCHAUD_MAP_SHARED_ANONYME_V1 : `MAP_SHARED|MAP_ANONYMOUS` retombait
    // sur `Backing::Zero`, c'est-a-dire une memoire PRIVEE : apres `fork`, le
    // fils et le pere ne se voyaient plus (cow-probe, epreuve `partage`, sur
    // l'image d'avant : le fils ecrit 42, le pere lit 1). C'est un nœud
    // anonyme -- un `memfd` sans descripteur -- projete en `SharedFile` : les
    // deux processus designent les memes frames du cache partage, et le nœud
    // disparait avec sa derniere projection (`partage::demappe`). Cree AVANT
    // le verrou `Mm` : l'arborescence ne se prend pas sous lui.
    let anonyme_partage = if let Some(node) = noeud {
        partage::mappe(node);
        Some(node)
    } else if flags & MAP_ANONYMOUS != 0 && map_type == MAP_SHARED {
        let node = match crate::fs::ramfs::fs().cree_anonyme("anon-partage") {
            Ok(node) => node,
            Err(_) => return -errno::ENOMEM,
        };
        partage::mappe(node);
        Some(node)
    } else {
        None
    };
    let rend_anonyme = |node: Option<usize>| {
        if let Some(node) = node {
            partage::demappe(node);
        }
    };
    let capacite_jit_rwx = capacite_jit_rwx_courante(prot);
    let mut process = process_rc.mm.lock();
    let base = match choisit_base_mmap(&mut process, addr, length, flags) {
        Ok(base) => base,
        Err(error) => {
            drop(process);
            rend_anonyme(anonyme_partage);
            return error;
        }
    };
    let fixed = flags & MAP_FIXED != 0;

    let anonyme_prive = flags & MAP_ANONYMOUS != 0 && map_type == MAP_PRIVATE;
    let Some(drapeaux) = prot_to_flags_verifie_jit(prot, anonyme_prive, capacite_jit_rwx) else {
        drop(process);
        rend_anonyme(anonyme_partage);
        return -errno::EACCES;
    };

    if let Some((phys_base, bail, genre)) = gpu {
        if !fixed && !process.tient_sous_limite(length) { return -errno::ENOMEM; }
        let bail_id = vma::nouvelle_identite();
        let (retirement, partages, pages) = installe_vma(
            &mut process, base, length, drapeaux | genre,
            Backing::GemGpu { bail_id, phys_base, mapping_start: base }, fixed,
        );
        process.space.retient_bail_gpu(bail_id, base, base + length, bail);
        let pml4 = process.space.pml4();
        drop(process);
        if fixed { task::retire_fault_range(pml4, base, length); }
        finish_mapping_replacement(&process_rc, retirement, &partages, &pages);
        return base as i64;
    }

    if flags & MAP_ANONYMOUS == 0 && fd >= 0 {
        if let Some(FdKind::Framebuffer) = &fd_kind {
                if let Some(ecran) = ecran {
                    partage::mappe(ecran.node);
                    let (retirement, liberes, clean_liberes) = installe_vma(
                        &mut process,
                        base,
                        length,
                        drapeaux,
                        Backing::SharedFile {
                            node: ecran.node,
                            mapping_start: base,
                            file_offset: offset,
                            file_size: length,
                        },
                        fixed,
                    );
                    process.partages.push(task::Partage {
                        base,
                        length,
                        node: ecran.node,
                    });
                    let populate =
                        flags & MAP_POPULATE != 0 && prot != PROT_NONE;
                    let pml4 = process.space.pml4();
                    drop(process);
                    if fixed { task::retire_fault_range(pml4, base, length); }
                    finish_mapping_replacement(&process_rc, retirement, &liberes, &clean_liberes);
                    if populate {
                        let mut page = base;
                        while page < base + length {
                            if task::peuple_a_la_demande(page, false) != task::FaultOutcome::Resolved {
                                return -errno::ENOMEM;
                            }
                            page += PAGE_SIZE;
                        }
                    }
                    return base as i64;
                }

                let phys = match crate::drivers::gfx::lfb_phys() {
                    Some(phys) => phys,
                    None => return -errno::ENODEV,
                };
                let (retirement, liberes, clean_liberes) = installe_vma(
                    &mut process,
                    base,
                    length,
                    drapeaux | vmm::PTE_WRITE_THROUGH,
                    Backing::Framebuffer {
                        phys_base: phys,
                        mapping_start: base,
                        phys_offset: offset,
                    },
                    fixed,
                );
                let pml4 = process.space.pml4();
                drop(process);
                if fixed { task::retire_fault_range(pml4, base, length); }
                finish_mapping_replacement(&process_rc, retirement, &liberes, &clean_liberes);
                return base as i64;
        }
    }

    let mut new_shared_node = None;
    let backing = if let Some(node) = anonyme_partage {
        new_shared_node = Some(node);
        Backing::SharedFile {
            node,
            mapping_start: base,
            file_offset: 0,
            file_size: length,
        }
    } else if flags & MAP_ANONYMOUS != 0 {
        Backing::Zero
    } else {
        let node = match fd_kind {
            Some(FdKind::File(node)) => node,
            Some(_) => return -errno::ENODEV,
            None => return -errno::EBADF,
        };

        let total = crate::fs::backing::logical_len(node) as u64;
        let file_size = total.saturating_sub(offset).min(length);
        if flags & MAP_SHARED != 0 {
            if prot & PROT_WRITE != 0 && crate::fs::backing::is_disk_backed(node) {
                return -errno::EACCES;
            }
            partage::mappe(node);
            // `mprotect` peut l'ouvrir en ecriture plus tard.
            partage::note_projection_modifiable(node);
            new_shared_node = Some(node);
            Backing::SharedFile {
                node,
                mapping_start: base,
                file_offset: offset,
                file_size,
            }
        } else {
            // Les pages d'une projection privee se lisent a la premiere faute :
            // le fichier doit donc lui survivre (BOUCHAUD_SUPPRIME_OUVERT_V1).
            // Un fichier du disque systeme ne se supprime pas.
            if !crate::fs::backing::est_systeme(node) {
                partage::mappe(node);
                new_shared_node = Some(node);
            }
            Backing::File {
                node,
                mapping_start: base,
                file_offset: offset,
                file_size,
            }
        }
    };

    if !fixed && !process.tient_sous_limite(length) {
        drop(process);
        if let Some(node) = new_shared_node {
            partage::demappe(node);
        }
        return -errno::ENOMEM;
    }

    let (retirement, liberes, clean_liberes) = installe_vma(
        &mut process,
        base,
        length,
        drapeaux,
        backing,
        fixed,
    );
    if let Some(node) = new_shared_node {
        process.partages.push(task::Partage { base, length, node });
    }

    let populate = flags & MAP_POPULATE != 0 && prot != PROT_NONE;
    let pml4 = process.space.pml4();
    drop(process);
    if fixed { task::retire_fault_range(pml4, base, length); }
    finish_mapping_replacement(&process_rc, retirement, &liberes, &clean_liberes);

    if populate {
        let mut page = base;
        while page < base + length {
            if task::peuple_a_la_demande(page, false) != task::FaultOutcome::Resolved {
                return -errno::ENOMEM;
            }
            page += PAGE_SIZE;
        }
    }

    c22_trace_vma_syscall(process_rc.pid, "mmap", base, length, prot, flags, base as i64);
    base as i64
}

/// Projette un nœud anonyme deja cree (`shmat`) ; `remplace` : `SHM_REMAP`.
pub(super) fn projette_noeud(node: usize, addr: u64, length: u64, ecriture: bool, remplace: bool) -> i64 {
    let prot = PROT_READ | if ecriture { PROT_WRITE } else { 0 };
    let place = match (addr, remplace) {
        (0, _) => 0,
        (_, true) => MAP_FIXED,
        (_, false) => MAP_FIXED_NOREPLACE,
    };
    let base = sys_mmap(addr, length, prot, MAP_SHARED | MAP_ANONYMOUS | place, -1, 0, Some(node));
    if base == -errno::EEXIST { -errno::EINVAL } else { base }
}

/// `munmap`.
///
/// Deux choses a defaire, pas une : les entrees de table de pages, et la
/// reference que la plage detenait sur le cache partage. Oublier la seconde
/// etait exactement la fuite corrigee ici.
pub fn sys_munmap(addr: u64, length: u64) -> i64 {
    if length == 0 || addr & (PAGE_SIZE - 1) != 0 {
        return -errno::EINVAL;
    }

    let length = match length.checked_add(PAGE_SIZE - 1) {
        Some(value) => value & !(PAGE_SIZE - 1),
        None => return -errno::EINVAL,
    };
    // BOUCHAUD_PLAGE_UTILISATEUR_V1 : sans cette garde, un programme retirait
    // les pages du NOYAU, dont les tables sont partagees par tous les espaces.
    if !plage_user_valide(addr, length) {
        return -errno::EINVAL;
    }

    // V14: the VM/caches have their own domains; avoid a TASKS/BKL lookup.
    let process = super::processus_courant();
    // BOUCHAUD_PROJECTION_NEUTRE_V1 : meme sequence (invalidation, frames,
    // regions natives, cache partage), partagee avec `bo_shm_unmap`.
    crate::kernel::projection::demappe(&process, addr, length);
    c22_trace_vma_syscall(process.pid, "munmap", addr, length, 0, 0, 0);
    0
}

/// `mprotect`.
pub fn sys_mprotect(addr: u64, length: u64, prot: u32) -> i64 {
    if length == 0 {
        return 0;
    }
    if addr & (PAGE_SIZE - 1) != 0
        || prot & !(PROT_READ | PROT_WRITE | PROT_EXEC) != 0
    {
        return -errno::EINVAL;
    }

    let length = match length.checked_add(PAGE_SIZE - 1) {
        Some(value) => value & !(PAGE_SIZE - 1),
        None => return -errno::ENOMEM,
    };
    let fin = match addr.checked_add(length) {
        Some(fin) => fin,
        None => return -errno::ENOMEM,
    };

    if !plage_user_valide(addr, length) {
        return -errno::ENOMEM;
    }

    // W^X, avant toute modification. `mprotect` est la voie la plus directe :
    // une page deja ecrite qu'on rendrait executable SANS retirer l'ecriture
    // donne le meme resultat qu'un `mmap` inscriptible et executable, en une
    // etape de moins.
    //
    // L'exception JIT_RWX exige une plage ENTIEREMENT anonyme : elle se lit
    // sous le verrou `mm` qui couvre aussi la modification, pour qu'un autre
    // fil ne puisse pas remplacer la plage entre le controle et l'effet.
    let capacite_jit_rwx = capacite_jit_rwx_courante(prot);
    let process_rc = task::current_process();
    let mut process = process_rc.mm.lock();
    let anonyme_prive = capacite_jit_rwx && plage_anonyme_privee(&process.promesses, addr, fin);
    let Some(_) = prot_to_flags_verifie_jit(prot, anonyme_prive, capacite_jit_rwx) else {
        return -errno::EACCES;
    };

    if prot & PROT_EXEC != 0 && croise_gem(&process.promesses, addr, fin) {
        return -errno::EACCES;
    }

    // Clean cache frames are deliberately shared without COW. Never make one
    // writable in place: that would grant one process writes into every other
    // address space mapping the same ELF page.
    //
    // BOUCHAUD_PAGE_PROPRE_PRIVATISEE_V1 : une page de DONNEES est retiree plus
    // bas ; l'acces suivant en fait une copie privee, comme sous Linux. Une
    // page de CODE ne devient jamais inscriptible.
    let propres = if prot & PROT_WRITE != 0 {
        process.plages_propres(addr, length)
    } else {
        alloc::vec::Vec::new()
    };
    let code = |debut: u64, fin: u64| process.promesses.recouvrantes(debut, fin)
        .any(|vma| vma.drapeaux & vmm::PTE_PRESENT != 0 && vma.drapeaux & vmm::PTE_NO_EXEC == 0);
    if propres.iter().any(|&(debut, fin)| code(debut, fin)) {
        let count = CLEAN_WRITE_REJECTS.fetch_add(1, Ordering::Relaxed) + 1;
        crate::kernel::dmesg::log_fmt(format_args!(
            "[MM-CLEAN-WRITE-REJECT] pid={} addr={:#x} len={} count={}",
            process_rc.pid, addr, length, count,
        ));
        return -errno::EACCES;
    }
    if prot & PROT_WRITE != 0 && process.promesses.recouvrantes(addr, fin).any(|vma| {
        vma.debut < fin && vma.fin > addr && matches!(vma.backing,
            Backing::SharedFile { node, .. } if crate::fs::backing::is_disk_backed(node))
    }) {
        return -errno::EACCES;
    }
    // BOUCHAUD_VDSO_V1 : vvar et vDSO sont communs a TOUS les processus.
    // Les rendre inscriptibles ici donnerait a un processus le code d'horloge
    // de tous les autres.
    if process.promesses.recouvrantes(addr, fin).any(|vma| {
        vma.debut < fin && vma.fin > addr
            && matches!(vma.backing, Backing::Vdso { mapping_start, .. }
                if prot & PROT_WRITE != 0
                    || (prot & PROT_EXEC != 0 && mapping_start == crate::kernel::vdso::adresse_vvar()))
    }) {
        return -errno::EACCES;
    }

    if !vma::protege(
        &mut process.promesses,
        addr,
        fin,
        prot_to_flags(prot),
    ) {
        // Compatibilite transitoire : certaines piles creees eager n'ont pas
        // encore de VMA explicite, mais leurs pages sont bien residentes.
        let mut page = addr;
        let mut resident = true;
        while page < fin {
            if process.space.translate(page).is_none() {
                resident = false;
                break;
            }
            page += PAGE_SIZE;
        }
        if !resident {
            return -errno::ENOMEM;
        }
        vma::remplace(
            &mut process.promesses,
            Vma {
                id: vma::nouvelle_identite(),
                debut: addr,
                fin,
                drapeaux: prot_to_flags(prot),
                backing: Backing::Zero,
            },
        );
    }

    let retirees: alloc::vec::Vec<_> = propres.into_iter().map(|(debut, fin)| {
        (process.retire_clean_pages(debut, fin - debut), process.space.prepare_unmap(debut, fin - debut))
    }).collect();
    let invalidation = process
        .space
        .prepare_protect(addr, length, prot_to_flags(prot));
    let pml4 = process.space.pml4();
    drop(process);
    task::retire_fault_range(pml4, addr, length);
    if let Some(invalidation) = invalidation {
        execute_process_invalidation(&process_rc, invalidation);
    }
    // Le cache ne reprend ses pages qu'apres l'invalidation de tous les coeurs.
    for (cles, retirement) in retirees {
        finish_mapping_replacement(&process_rc, Some(retirement), &[], &cles);
    }
    // A VMA may be split by mprotect without a new mmap. Keep this
    // diagnostic on the successful path, after releasing the MM lock.
    c22_trace_vma_syscall(process_rc.pid, "mprotect", addr, length, prot, 0, 0);
    0
}

/// `mremap` : agrandissement par nouvelle allocation + recopie.
pub fn sys_mremap(
    old_addr: u64,
    old_size: u64,
    new_size: u64,
    flags: u32,
) -> i64 {
    const MREMAP_MAYMOVE: u32 = 1;
    // MREMAP_FIXED et MREMAP_DONTUNMAP ne sont pas fournis. Les ignorer rendait
    // un succes SANS deplacer : l'appelant demappait ensuite son propre code.
    if old_size == 0 || new_size == 0 || flags & !MREMAP_MAYMOVE != 0 {
        return -errno::EINVAL;
    }
    // Au-dela, les arrondis et les sommes plus bas debordent.
    if [old_addr, old_size, new_size].iter().any(|&v| v >= 1 << 47) {
        return -errno::ENOMEM;
    }
    // Linux : l'ancienne zone doit etre entierement mappee, sinon EFAULT. La libc
    // musl sonde ainsi la pile page par page (pthread_getattr_np) et s'arrete a la
    // premiere erreur : reussir sur une zone vide la faisait deborder de la pile.
    {
        let fin = old_addr.saturating_add((old_size + PAGE_SIZE - 1) & !(PAGE_SIZE - 1));
        let process = super::processus_courant();
        let borrowed = process.mm.lock();
        if old_addr & (PAGE_SIZE - 1) != 0 {
            return -errno::EINVAL;
        }
        if !vma::couvre(&borrowed.promesses, old_addr, fin) {
            return -errno::EFAULT;
        }
    }

    if new_size <= old_size {
        if old_size > new_size {
            let start =
                (old_addr + new_size + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
            let end =
                (old_addr + old_size + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
            if end > start {
                let result = sys_munmap(start, end - start);
                if result < 0 {
                    return result;
                }
            }
        }
        return old_addr as i64;
    }

    if croise_gem(&task::current_process().mm.lock().promesses, old_addr, old_addr.saturating_add(old_size)) {
        return -errno::EINVAL;
    }

    // Comme Linux : on essaie d'abord d'agrandir SUR PLACE (l'espace qui suit est
    // libre) ; sans MREMAP_MAYMOVE, l'echec est ENOMEM. Ignorer ce drapeau faisait
    // DEPLACER une page de pile que la libc (musl, pthread_getattr_np) sondait.
    if old_addr & (PAGE_SIZE - 1) == 0 {
        let ancienne_fin = old_addr + ((old_size + PAGE_SIZE - 1) & !(PAGE_SIZE - 1));
        let nouvelle_fin = old_addr + ((new_size + PAGE_SIZE - 1) & !(PAGE_SIZE - 1));
        if nouvelle_fin > ancienne_fin {
            let ajout = sys_mmap(
                ancienne_fin,
                nouvelle_fin - ancienne_fin,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE | MAP_FIXED_NOREPLACE,
                -1,
                0, None,
            );
            if ajout >= 0 {
                return old_addr as i64;
            }
        }
    }
    if flags & MREMAP_MAYMOVE == 0 {
        return -errno::ENOMEM;
    }

    let new_addr = sys_mmap(
        0,
        new_size,
        PROT_READ | PROT_WRITE,
        MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE,
        -1,
        0,
        None,
    );
    if new_addr < 0 {
        return new_addr;
    }

    const CHUNK: usize = 64 * 1024;
    let mut copied = 0u64;
    while copied < old_size {
        let wanted =
            core::cmp::min(CHUNK as u64, old_size - copied) as usize;
        let data = match super::user_read(old_addr.wrapping_add(copied), wanted) {
            Some(data) => data,
            None => {
                let _ = sys_munmap(new_addr as u64, new_size);
                return -errno::EFAULT;
            }
        };
        if !super::user_write((new_addr as u64).wrapping_add(copied), &data) {
            let _ = sys_munmap(new_addr as u64, new_size);
            return -errno::EFAULT;
        }
        copied += wanted as u64;
    }

    let result = sys_munmap(old_addr, old_size);
    if result < 0 {
        let _ = sys_munmap(new_addr as u64, new_size);
        return result;
    }
    new_addr
}


/// `madvise`.
///
/// DONTNEED/FREE abandonnent les frames residentes et conservent la VMA.
pub fn sys_madvise(addr: u64, length: u64, advice: i32) -> i64 {
    const MADV_NORMAL: i32 = 0;
    const MADV_RANDOM: i32 = 1;
    const MADV_SEQUENTIAL: i32 = 2;
    const MADV_WILLNEED: i32 = 3;
    const MADV_DONTNEED: i32 = 4;
    const MADV_FREE: i32 = 8;
    const MADV_DONTFORK: i32 = 10;
    const MADV_DOFORK: i32 = 11;
    const MADV_HUGEPAGE: i32 = 14;
    const MADV_NOHUGEPAGE: i32 = 15;

    if length == 0 {
        return 0;
    }
    if addr & (PAGE_SIZE - 1) != 0 {
        return -errno::EINVAL;
    }

    let length = match length.checked_add(PAGE_SIZE - 1) {
        Some(value) => value & !(PAGE_SIZE - 1),
        None => return -errno::EINVAL,
    };
    let fin = match addr.checked_add(length) {
        Some(fin) => fin,
        None => return -errno::EINVAL,
    };

    // V14: madvise no longer owns the outer BKL. Mm and clean-page cache
    // serialise their own state; the shootdown helper already tolerates depth 0.
    let process = super::processus_courant();
    // BOUCHAUD_P2_VM_PHASE_V1 : les quatre etapes n'ont pas le meme profil, et
    // une tenue de plusieurs secondes se rattache a l'une d'elles. Voir
    // `task::vm_phase_set`.
    task::vm_phase_set(task::VM_VALIDATION, length / PAGE_SIZE);
    let retirement = {
        let mut borrowed = process.mm.lock();
        if !vma::couvre(&borrowed.promesses, addr, fin) {
            task::vm_phase_set(task::VM_HORS, 0);
            return -errno::ENOMEM;
        }
        match advice {
            // La VMA reste : le prochain accès rematérialise la page.
            MADV_DONTNEED | MADV_FREE => {
                let clean = borrowed.retire_clean_pages(addr, length);
                let pml4 = borrowed.space.pml4();
                task::vm_phase_set(task::VM_PREPARATION, length / PAGE_SIZE);
                Some((borrowed.space.prepare_unmap(addr, length), clean, pml4))
            }
            MADV_NORMAL
            | MADV_RANDOM
            | MADV_SEQUENTIAL
            | MADV_WILLNEED
            | MADV_DONTFORK
            | MADV_DOFORK
            | MADV_HUGEPAGE
            | MADV_NOHUGEPAGE => None,
            _ => {
                task::vm_phase_set(task::VM_HORS, 0);
                return -errno::EINVAL;
            }
        }
    };
    if let Some((retirement, clean, pml4)) = retirement {
        // Cancel a loader for this range before it can republish a PTE after
        // DONTNEED. No Mm guard crosses FaultRegistry or the TLB ACK wait.
        task::retire_fault_range(pml4, addr, length);
        task::vm_phase_set(task::VM_SHOOTDOWN, length / PAGE_SIZE);
        execute_process_invalidation(&process, retirement.invalidation());
        task::vm_phase_set(task::VM_FINITION, retirement.frames_a_rendre() as u64);
        process.mm.lock().space.finish_unmap(retirement);
        // The remote CPUs have acknowledged removal before the cache mapping
        // references are returned, so no stale TLB can access a reclaimed frame.
        task::vm_phase_set(task::VM_PAGES_PROPRES, clean.len() as u64);
        for key in clean {
            crate::kernel::clean_page_cache::release(key);
        }
    }
    task::vm_phase_set(task::VM_HORS, 0);
    c22_trace_vma_syscall(process.pid, "madvise", addr, length, 0, advice as u32, 0);
    0
}

/// Synchronise les fichiers partages qui intersectent la plage, y compris
/// quand plusieurs mappings adjacents appartiennent a des fichiers differents.
pub fn sys_msync(addr: u64, length: u64, flags: u32) -> i64 {
    const ASYNC: u32 = 1;
    const INVALIDATE: u32 = 2;
    const SYNC: u32 = 4;
    if addr & (PAGE_SIZE - 1) != 0 || flags & !(ASYNC | INVALIDATE | SYNC) != 0
        || flags & (ASYNC | SYNC) == (ASYNC | SYNC)
    {
        return -errno::EINVAL;
    }
    if length == 0 { return 0; }
    let Some(fin) = addr.checked_add(length) else { return -errno::ENOMEM };
    let mut noeuds = alloc::vec::Vec::new();
    let couvert = {
        let process = task::current_process();
        let mm = process.mm.lock();
        for p in &mm.partages {
            if p.base < fin && addr < p.base.saturating_add(p.length) && !noeuds.contains(&p.node) {
                // Prendre la reference avant qu'un munmap concurrent ne retire
                // la derniere carte. Ne jamais copier sous le verrou du mm.
                partage::ouvre(p.node);
                noeuds.push(p.node);
            }
        }
        vma::couvre(&mm.promesses, addr, fin)
    };
    let (mut persist, mut atelier) = (false, false);
    for node in noeuds {
        let durable = crate::fs::ramfs::fs().racine_durable(node);
        // MS_ASYNC ne fait pas attendre, et une lecture par descripteur voit
        // deja la projection (`coherence_avant_lecture`) : hors d'un volume
        // durable, rien a recopier. Xvfb l'appelle sur ses 8 Mio d'ecran a
        // chaque tour de boucle, et y passait 99 % d'un coeur.
        if flags & ASYNC == 0 || durable.is_some() {
            partage::writeback(node);
        }
        if flags & SYNC != 0 {
            use crate::fs::ramfs::Durable;
            match durable {
                Some(Durable::Persist) => persist = true,
                Some(Durable::Atelier) => atelier = true,
                None => {}
            }
        }
        partage::ferme(node);
    }
    // Une transaction par volume, une fois tous les verrous relaches.
    let erreur_persist = persist && crate::fs::persistance::synchronise().is_err();
    let erreur_atelier = atelier && crate::fs::atelier::synchronise().is_err();
    if erreur_persist || erreur_atelier { return -errno::EIO; }
    if couvert { 0 } else { -errno::ENOMEM }
}
