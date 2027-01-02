//! Gestion memoire de haut niveau.
//!
//! - Tas statique (voir `kernel::heap`).
//! - Acces a la memoire physique (offset fourni par le bootloader via la
//!   feature `map_physical_memory`) et petit allocateur de frames DMA pour les
//!   pilotes (e1000). A terme : frames physiques generiques + pagination.

use crate::boot::{BootInfo, MemoryRegion, MemoryRegionKind};
use crate::kernel::arene_dma::AreneDma;
use crate::kernel::heap;
use x86_64::instructions::interrupts;

static mut PHYS_OFFSET: u64 = 0;
static mut USER_START: u64 = 0;
static mut USER_END: u64 = 0;
/// La carte memoire du chargeur, gardee pour `est_ram_connue`.
static mut REGIONS: &[MemoryRegion] = &[];

// BOUCHAUD_C3_ARENE_DMA_V1
//
// L'arene etait trois `static mut` et un pointeur qui monte. Elle ne rendait
// RIEN -- un anneau reseau reinitialise perdait sa memoire jusqu'au
// redemarrage -- et c'etait une COURSE : deux pilotes s'initialisant en
// parallele pouvaient recevoir la meme adresse physique et se marcher dessus
// dans un tampon que le materiel lit.
//
// `memory::arene_dma` porte maintenant la frontiere ET une liste de regions
// rendues, fusionnante et bornee, sous son propre verrou.
static ARENE: AreneDma = AreneDma::neuve();

/// Reserve en fin de la plus grande region pour l'arene DMA (pilotes).
const DMA_RESERVE: u64 = 32 * 1024 * 1024;

// BOUCHAUD_DMA32_V1
//
// L'ARENE DMA N'EST PAS FORCEMENT SOUS 4 GIO.
//
// Elle est taillee en haut de la PLUS GRANDE region RAM. Avec 8 Gio donnes a
// QEMU (i440fx : ~3 Gio sous 4 Gio, 5 Gio au-dessus), cette region est
// au-dessus de 4 Gio, et toute l'arene aussi (base 0x23e005000). Les
// peripheriques 64 bits (NVMe, xHCI, e1000, RTL8168) s'en moquent ; le
// bus-master IDE, lui, n'a que des adresses de 32 bits (PRDT et tampons) :
// la lecture DMA de l'ATA se desactivait (« adresses-hors-contraintes ») sur
// le smoke Ladybird (#371, -m 8192) et nulle part ailleurs, puisque tous les
// autres lanceurs donnent 4 Gio.
//
// Une reserve dediee, prise en haut de la plus haute region ENTIEREMENT sous
// 4 Gio, sert `alloc_dma32`. Quand l'arene principale est elle-meme sous
// 4 Gio, `alloc_dma32` la sert directement et la reserve n'existe pas.
// Aucune adresse n'est codee en dur : la reserve suit la carte memoire.
const DMA32_RESERVE: u64 = 1024 * 1024;
const QUATRE_GIO: u64 = 0x1_0000_0000;
static ARENE_32: AreneDma = AreneDma::neuve();
static DMA32_PAR_PRINCIPALE: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Reserve pour les frames physiques distribuees aux processus utilisateur
/// (tables de pages, segments ELF, piles, `mmap`). Prelevee sur la plus grande
/// region, juste avant l'arene DMA : sans elle, le tas noyau avalerait toute la
/// RAM et `vmm::alloc_frame` n'aurait plus rien a donner au ring 3.
///
/// 512 Mio : une pile graphique statique (Qt + son moteur de rendu) mappe
/// facilement 100 a 200 Mio entre son image, ses tampons de dessin et le tas de
/// ses threads. On ne les prend que si la RAM le permet (cf. `init`).
const USER_RESERVE_DEFAULT: u64 = 512 * 1024 * 1024;
/// Repli lorsque la machine est trop juste pour la reserve complete.
const USER_RESERVE_MIN: u64 = 192 * 1024 * 1024;
/// Plafond de la reserve prelevee sur la plus grande region.
/// Les autres regions `Usable` sont de toute facon ajoutees au VMM ensuite.
const USER_RESERVE_MAX: u64 = 4 * 1024 * 1024 * 1024;

/// Initialise l'acces memoire physique, etend le tas sur la plus grande region
/// de RAM libre, et reserve une arene DMA. La memoire physique est entierement
/// mappee a `PHYS_OFFSET` (feature `map_physical_memory` du bootloader).
// BOUCHAUD_RAMDISK_GZIP_V1 -- la plage physique du ramdisk decompresse.
//
// Le ramdisk du LAB complet (Ladybird) est compresse : ~245 Mio en clair, dont
// un executable de 183 Mio qui doit rester CONTIGU (l'index du ramdisk pointe
// dans l'archive). Le tas ne sert pas plus de 128 Mio d'un tenant. Comme
// `memblock` pour un initrd, on preleve donc, AVANT de donner la memoire aux
// allocateurs, une plage contigue de la taille annoncee par l'en-tete, en haut
// de la plus grande region utilisable hors tas et hors reserve DMA32. Elle
// n'est rendue a personne : le systeme de fichiers racine y vit.
static RESERVE_RAMDISK_DEBUT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static RESERVE_RAMDISK_OCTETS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static RESERVE_RAMDISK_PRISE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[cfg(volume_rr)]
static VOLUME_RR: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

#[cfg(volume_rr)]
pub fn prends_volume_rr() -> Option<*mut u8> {
    let debut = VOLUME_RR.swap(0, core::sync::atomic::Ordering::AcqRel);
    if debut == 0 { return None; }
    // `volume_rr::RESERVE` octets retires avant switch_arena, remis une fois.
    Some(phys_to_virt(debut))
}

fn taille_ramdisk_clair(boot: &BootInfo) -> u64 {
    let Some(r) = boot.ramdisk else { return 0 };
    if r.address == 0 || r.byte_len < 18 {
        return 0;
    }
    // SAFETY: plage projetee par le chargeur (BootInfo), lue avant toute
    // modification des tables.
    let brut = unsafe { core::slice::from_raw_parts(r.address as *const u8, r.byte_len) };
    match crate::fs::tar::ramdisk_taille_annoncee(brut) {
        Some(n) => ((n as u64) + 0xFFF) & !0xFFF,
        None => 0,
    }
}

/// La plage reservee, UNE fois, si elle couvre `octets`.
pub fn prends_reserve_ramdisk(octets: usize) -> Option<&'static mut [u8]> {
    use core::sync::atomic::Ordering;
    let len = RESERVE_RAMDISK_OCTETS.load(Ordering::Acquire);
    if len == 0 || (octets as u64) > len || RESERVE_RAMDISK_PRISE.swap(true, Ordering::AcqRel) {
        return None;
    }
    let debut = RESERVE_RAMDISK_DEBUT.load(Ordering::Acquire);
    // SAFETY: la plage a ete retiree de tous les allocateurs par `init`, est
    // couverte par la projection directe, et n'est remise qu'une fois.
    Some(unsafe { core::slice::from_raw_parts_mut(phys_to_virt(debut), octets) })
}

pub fn init(boot: &'static BootInfo) {
    if !boot.memory_regions_complete {
        panic!("memory: carte memoire de boot tronquee, refus de continuer");
    }

    let physical_memory_offset = boot
        .physical_memory_offset
        .expect("memory: aucun mapping de memoire physique fourni par le chargeur");

    unsafe {
        PHYS_OFFSET = physical_memory_offset;
        REGIONS = boot.memory_regions;
    }

    // Choisit la plus grande region RAM libre (>= 1 MiB).
    let mut best_start = 0u64;
    let mut best_len = 0u64;
    for region in boot.memory_regions.iter() {
        if region.kind == MemoryRegionKind::Usable {
            let start = region.start;
            let end = region.start.saturating_add(region.len);
            if end > start && start >= 0x100000 && (end - start) > best_len {
                best_len = end - start;
                best_start = start;
            }
        }
    }

    // LAB uniquement. Retirer les cases du volume en haut de la region principale
    // AVANT tout partage entre les allocateurs. Au moins 4 Gio restent
    // disponibles. La boucle des regions secondaires exclut best_start.
    #[cfg(volume_rr)]
    {
        let reserve = crate::fs::volume_rr::RESERVE as u64;
        if best_len >= reserve + (4u64 << 30) {
            best_len = (best_len - reserve) & !4095;
            VOLUME_RR.store(best_start + best_len, core::sync::atomic::Ordering::Release);
        }
    }
    // Decoupe de la plus grande region :
    //   [debut .. u) -> tas noyau
    //   [u .. d)     -> frames physiques utilisateur (vmm)
    //   [d .. fin)   -> arene DMA (pilotes)
    // On exige une region assez grande, sinon on garde le tas bootstrap statique.
    let heap_start = (best_start + 0xFFF) & !0xFFF;
    let region_end = best_start + best_len;
    // Le tas noyau garde au moins la moitie de la region : le moteur de rendu
    // maison en depend autant que le ring 3 depend de ses frames.
    // Dimensionnement dynamique : avec 8+ Gio donnes a QEMU, ne pas rester
    // artificiellement bloque a la reserve historique de 512 Mio. On conserve
    // toutefois au moins la moitie de la plus grande region pour le tas noyau,
    // dont le rendu CPU Ladybird depend encore fortement.
    let max_user_while_preserving_heap =
        (best_len / 2).saturating_sub(DMA_RESERVE);
    let user_reserve = if max_user_while_preserving_heap >= USER_RESERVE_DEFAULT {
        max_user_while_preserving_heap.min(USER_RESERVE_MAX)
    } else {
        // Sur 128 Mio la moitie du tas ne laissait rien : dix frames en decembre 2026,
        // puis zero des que le noyau grossit, et le premier programme fait paniquer.
        USER_RESERVE_MIN.min(max_user_while_preserving_heap).max(best_len / 8)
    };
    if best_len > DMA_RESERVE + user_reserve + 16 * 1024 * 1024 {
        let dma_start = (region_end - DMA_RESERVE) & !0xFFF;
        let user_start = (dma_start - user_reserve) & !0xFFF;
        let heap_size = (user_start - heap_start) as usize;
        unsafe {
            // Bascule le tas sur la grande arene physique (avant toute
            // allocation persistante : seul le bootstrap statique a servi).
            heap::switch_arena(phys_to_virt(heap_start), heap_size);
            USER_START = user_start;
            USER_END = dma_start;
        }
        configure_dma(dma_start, region_end);
    } else if best_len > DMA_RESERVE + 16 * 1024 * 1024 {
        let dma_start = (region_end - DMA_RESERVE) & !0xFFF;
        let heap_size = (dma_start - heap_start) as usize;
        unsafe {
            heap::switch_arena(phys_to_virt(heap_start), heap_size);
        }
        configure_dma(dma_start, region_end);
    } else {
        // Region trop petite : DMA seule, tas bootstrap conserve.
        configure_dma(heap_start, region_end);
    }
    crate::kernel::dmesg::log("memory: acces physique + tas etendu + arene DMA prets");

    // Reserve DMA 32 bits (voir BOUCHAUD_DMA32_V1). `reserve32` est la plage
    // retiree de sa region avant que celle-ci n'alimente les frames.
    let mut reserve32: Option<(u64, u64)> = None;
    if region_end <= QUATRE_GIO {
        DMA32_PAR_PRINCIPALE.store(true, core::sync::atomic::Ordering::Release);
        crate::kernel::dmesg::log_fmt(format_args!(
            "DMA32 source=arene-principale fin={:#x}", region_end
        ));
    } else {
        let mut meilleure: Option<(u64, u64)> = None;
        for region in boot.memory_regions.iter() {
            if region.kind != MemoryRegionKind::Usable || region.start == best_start {
                continue;
            }
            let debut = region.start.max(0x100000);
            let fin = region.start.saturating_add(region.len).min(QUATRE_GIO) & !0xFFF;
            if fin <= debut || fin - debut < DMA32_RESERVE + 16 * 1024 * 1024 {
                continue;
            }
            if meilleure.map_or(true, |(_, f)| fin > f) {
                meilleure = Some((debut, fin));
            }
        }
        match meilleure {
            Some((_, fin)) => {
                let debut = (fin - DMA32_RESERVE) & !0xFFF;
                ARENE_32.configure(debut, fin);
                reserve32 = Some((debut, fin));
                crate::kernel::dmesg::log_fmt(format_args!(
                    "DMA32 source=reserve debut={:#x} fin={:#x}", debut, fin
                ));
            }
            None => crate::kernel::dmesg::log(
                "DMA32 source=aucune -- aucune region sous 4 Gio assez grande",
            ),
        }
    }

    // Alimente l'allocateur de frames : l'arene utilisateur reservee ci-dessus,
    // plus toutes les autres regions RAM utilisables laissees de cote.
    unsafe {
        if USER_END > USER_START {
            crate::kernel::vmm::add_region(USER_START, USER_END);
        }
    }
    let besoin_ramdisk = taille_ramdisk_clair(boot);
    let mut region_ramdisk: Option<u64> = None;
    if besoin_ramdisk != 0 {
        let mut plus_grande = 0u64;
        for region in boot.memory_regions.iter() {
            let (start, end) = (region.start, region.start.saturating_add(region.len));
            let chevauche32 = reserve32.is_some_and(|(d, f)| d < end && f > start);
            if region.kind == MemoryRegionKind::Usable && start != best_start && start >= 0x100000
                && !chevauche32 && end - start >= besoin_ramdisk + 64 * 1024 * 1024
                && end - start > plus_grande
            {
                plus_grande = end - start;
                region_ramdisk = Some(start);
            }
        }
        if region_ramdisk.is_none() {
            crate::kernel::dmesg::log_fmt(format_args!(
                "RAMDISK_RESERVE aucune region pour {} octets", besoin_ramdisk
            ));
        }
    }
    for region in boot.memory_regions.iter() {
        if region.kind != MemoryRegionKind::Usable {
            continue;
        }
        let start = region.start;
        let end = region.start.saturating_add(region.len);
        // La grande region est deja repartie (tas / user / DMA).
        if start == best_start {
            continue;
        }
        if start >= 0x100000 && end > start && region_ramdisk == Some(start) {
            let debut = (end - besoin_ramdisk) & !0xFFF;
            crate::kernel::vmm::add_region(start, debut);
            RESERVE_RAMDISK_DEBUT.store(debut, core::sync::atomic::Ordering::Release);
            RESERVE_RAMDISK_OCTETS.store(end - debut, core::sync::atomic::Ordering::Release);
            crate::kernel::dmesg::log_fmt(format_args!(
                "RAMDISK_RESERVE debut={:#x} octets={}", debut, end - debut
            ));
            continue;
        }
        if start >= 0x100000 && end > start {
            match reserve32 {
                // La reserve 32 bits est retiree de sa region : elle ne doit
                // jamais devenir des frames utilisateur.
                Some((r_debut, r_fin)) if r_debut >= start && r_fin <= end => {
                    if r_debut > start {
                        crate::kernel::vmm::add_region(start, r_debut);
                    }
                    if end > r_fin {
                        crate::kernel::vmm::add_region(r_fin, end);
                    }
                }
                _ => crate::kernel::vmm::add_region(start, end),
            }
        }
    }
    // Toutes les regions sont declarees : les magasins de frames par CPU
    // peuvent s'ouvrir (le bitmap ne sera plus jamais redimensionne).
    crate::kernel::vmm::active_magasins_frames();
}

/// Offset de la memoire physique mappee (virtuel = offset + physique).
pub fn phys_offset() -> u64 {
    unsafe { PHYS_OFFSET }
}

/// Pointeur virtuel pour acceder a une adresse physique donnee.
pub fn phys_to_virt(phys: u64) -> *mut u8 {
    (unsafe { PHYS_OFFSET } + phys) as *mut u8
}

/// Registres d'un peripherique a `[phys, phys + octets)` : les rend
/// accessibles et rend le pointeur `phys_offset + phys`.
///
/// A employer a la place de `phys_to_virt` pour toute BAR PCI : la fenetre
/// physique du chargeur ne couvre que la RAM et les 4 premiers Gio
/// (BOUCHAUD_MMIO_HORS_FENETRE_V1, voir `vmm::mappe_mmio`).
pub fn mappe_mmio(phys: u64, octets: u64) -> Result<*mut u8, &'static str> {
    crate::kernel::vmm::mappe_mmio(phys, octets).map(|virt| virt as *mut u8)
}

/// `[phys, phys + len)` tient-il ENTIER dans une region RAM de la carte de boot ?
///
/// Pour une sonde qui veut lire une adresse physique qu'elle n'a pas allouee
/// (BOUCHAUD_RTL8168_HORS_ANNEAU_V1). Fail-closed : une plage absente de la
/// carte, a cheval sur deux regions ou dans une region MMIO est refusee --
/// lire un trou du bus ou un registre n'est pas une observation.
pub fn est_ram_connue(phys: u64, len: u64) -> bool {
    let Some(fin) = phys.checked_add(len) else { return false };
    let regions = unsafe { *core::ptr::addr_of!(REGIONS) };
    regions.iter().any(|r| {
        r.kind != MemoryRegionKind::Mmio
            && r.start <= phys
            && fin <= r.start.saturating_add(r.len)
    })
}

/// `[phys, phys + len)` touche-t-il la memoire que le noyau distribue ? Une
/// longueur qui deborde compte pour oui.
pub fn est_distribuable(phys: u64, len: u64) -> bool {
    let Some(fin) = phys.checked_add(len) else { return true };
    let regions = unsafe { *core::ptr::addr_of!(REGIONS) };
    regions.iter().any(|r| r.kind == MemoryRegionKind::Usable && r.start < fin && phys < r.start.saturating_add(r.len))
}

/// Choisit l'allocateur DMA : le compagnon, ou l'arene s'il ne peut pas.
///
/// UN SEUL des deux est configure. Les avoir tous les deux sur la meme memoire
/// donnerait deux allocateurs qui distribuent les memes pages -- exactement le
/// defaut qu'aucun des deux ne peut detecter, puisque chacun croit etre seul.
///
/// L'arene reste le repli parce qu'un allocateur eprouve vaut mieux que pas
/// d'allocateur : une region trop petite pour porter le bitmap du compagnon
/// doit encore pouvoir servir du DMA.
fn configure_dma(debut: u64, fin: u64) {
    if crate::kernel::dma_compagnon::configure(debut, fin) {
        return;
    }
    crate::kernel::dmesg::log("memory: compagnon DMA refuse, repli sur l'arene");
    ARENE.configure(debut, fin);
}

/// Alloue un bloc DMA (aligne page, mis a zero). Renvoie (adresse physique,
/// pointeur virtuel). `None` si l'arene est epuisee.
// ---------------------------------------------------------------------------
// BARRIERES DMA
// ---------------------------------------------------------------------------
//
// # Pourquoi une API, et pas un `compiler_fence` disperse
//
// Le pilote RTL8168 rendait ses descripteurs ainsi :
//
// ```text
// buf_addr ; opts2 = 0 ; compiler_fence(Release) ; opts1 = OWN | EOR | taille
// ```
//
// `compiler_fence` n'est PAS une barriere DMA : il interdit au compilateur de
// reordonner, et rien de plus. Il ne dit rien au processeur, ni au pont PCIe.
// Le nom seul entretenait la confusion, et une regle qu'on ne peut pas nommer
// ne se verifie pas.
//
// # Ce que le contrat x86_64 garantit VRAIMENT
//
// Sur x86_64, le modele memoire est TSO : deux ecritures normales en memoire
// cacheable ne sont jamais reordonnees entre elles telles que les voit un
// observateur coherent, et le DMA PCIe est coherent avec les caches (les
// transactions sont snoopees). Pour l'ordre « tampon d'abord, propriete
// ensuite », `compiler_fence` SUFFIT donc a la correction -- a condition que
// les deux ecritures soient des ecritures memoire ordinaires.
//
// Ce n'est plus vrai des que la memoire est write-combining, ou que l'on
// melange une ecriture MMIO a la sequence : le write-combining n'ordonne
// rien, et c'est exactement ce que ces fonctions rendent explicite.
//
// Elles portent donc le contrat, meme quand elles compilent en presque rien :
// le jour ou un anneau sera pose en memoire write-combining, ou le portage
// visera une architecture faiblement ordonnee, l'endroit a corriger sera
// celui-ci, et non trente `compiler_fence` disperses.

/// Barriere d'ECRITURE avant de ceder un tampon au materiel.
///
/// Garantit que tout ce qui a ete ecrit avant est visible du peripherique
/// avant ce qui est ecrit apres -- typiquement l'adresse et la longueur avant
/// le bit de propriete.
#[inline(always)]
pub fn dma_wmb() {
    // `sfence` ordonne aussi les ecritures write-combining, que le modele TSO
    // ne couvre pas. Son cout est negligeable devant une transaction PCIe.
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::Release);
    unsafe { core::arch::asm!("sfence", options(nostack, preserves_flags)) };
}

/// Barriere de LECTURE avant d'exploiter un tampon rendu par le materiel.
///
/// Garantit que la lecture du bit de propriete precede celle du contenu : on
/// ne lit pas un tampon dont on n'a pas encore constate qu'il nous appartient.
#[inline(always)]
pub fn dma_rmb() {
    unsafe { core::arch::asm!("lfence", options(nostack, preserves_flags)) };
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::Acquire);
}

pub fn alloc_dma(size: usize) -> Option<(u64, *mut u8)> {
    // Interruptions masquees : l'arene est atteignable depuis l'initialisation
    // d'un pilote comme depuis un gestionnaire, et son verrou est un verrou
    // tournant simple.
    let base = if crate::kernel::dma_compagnon::configure_ok() {
        interrupts::without_interrupts(|| crate::kernel::dma_compagnon::alloue(size))?
    } else {
        interrupts::without_interrupts(|| ARENE.alloue(size))?
    };
    let virt = phys_to_virt(base);
    // La remise a zero reste HORS du verrou : elle peut porter sur plusieurs
    // centaines de kilooctets, et la tenir sous le verrou de l'arene
    // serialiserait l'initialisation de tous les pilotes derriere le plus gros
    // tampon.
    unsafe { core::ptr::write_bytes(virt, 0, size) };
    Some((base, virt))
}

/// Alloue un bloc DMA dont TOUTES les adresses sont sous 4 Gio (aligne page,
/// mis a zero), pour un peripherique aux adresses de 32 bits. Voir
/// BOUCHAUD_DMA32_V1. `None` si aucune source 32 bits n'existe ou si elle est
/// epuisee ; le pilote retombe alors sur son chemin sans DMA.
pub fn alloc_dma32(size: usize) -> Option<(u64, *mut u8)> {
    if DMA32_PAR_PRINCIPALE.load(core::sync::atomic::Ordering::Acquire) {
        let (base, virt) = alloc_dma(size)?;
        if base + size as u64 > QUATRE_GIO {
            free_dma(base, size);
            return None;
        }
        return Some((base, virt));
    }
    if !ARENE_32.configuree() {
        return None;
    }
    let base = interrupts::without_interrupts(|| ARENE_32.alloue(size))?;
    let virt = phys_to_virt(base);
    unsafe { core::ptr::write_bytes(virt, 0, size) };
    Some((base, virt))
}

/// Rend un bloc obtenu par [`alloc_dma32`].
pub fn free_dma32(base: u64, size: usize) {
    if DMA32_PAR_PRINCIPALE.load(core::sync::atomic::Ordering::Acquire) {
        free_dma(base, size);
    } else {
        interrupts::without_interrupts(|| ARENE_32.libere(base, size));
    }
}

/// Rend un bloc DMA a l'arene.
///
/// `base` et `size` doivent etre ceux rendus par [`alloc_dma`]. Rendre une
/// region hors arene est compte (`debordements`) et ignore : l'ajouter a la
/// liste corromprait les allocations suivantes.
pub fn free_dma(base: u64, size: usize) {
    if crate::kernel::dma_compagnon::configure_ok() {
        interrupts::without_interrupts(|| crate::kernel::dma_compagnon::libere(base, size));
    } else {
        interrupts::without_interrupts(|| ARENE.libere(base, size));
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DmaStats {
    pub used: u64,
    pub free: u64,
    pub total: u64,
    pub allocations: u64,
    pub failures: u64,
}

pub fn dma_stats() -> DmaStats {
    let etat = dma_etat();
    DmaStats {
        used: etat.utilise,
        free: etat.libre,
        total: etat.total,
        allocations: etat.allocations,
        failures: etat.echecs,
    }
}

/// L'etat complet de l'arene, pour le releve periodique.
pub fn dma_etat() -> crate::kernel::arene_dma::EtatDma {
    if crate::kernel::dma_compagnon::configure_ok() {
        crate::kernel::dma_compagnon::etat()
    } else {
        ARENE.etat()
    }
}

pub fn log_dma_stats() {
    let e = dma_etat();
    crate::serial_println!(
        "[MEM-NG-DMA] total={} utilise={} rendu={} regions={} pic={} allocations={} liberations={} reutilisations={} fusions={} debordements={} echecs={}",
        e.total, e.utilise, e.rendu, e.regions, e.pic, e.allocations,
        e.liberations, e.reutilisations, e.fusions, e.debordements, e.echecs
    );
}

/// Octets de tas utilises.
pub fn used() -> usize { heap::stats().0 }
/// Octets de tas libres.
pub fn free() -> usize { heap::stats().1 }
/// Taille totale du tas.
pub fn total() -> usize { heap::stats().2 }

/// Affiche un resume memoire (commande `free`).
pub fn print_info() {
    let (u, f, t) = heap::stats();
    crate::println!("Memoire (tas noyau):");
    crate::println!("  total : {} o", t);
    crate::println!("  utilise: {} o", u);
    crate::println!("  libre : {} o", f);
    crate::println!("offset physique: {:#x}", phys_offset());
    let (fu, ff, ft) = crate::kernel::vmm::frame_stats();
    crate::println!("Frames physiques (pages utilisateur 4 KiB):");
    crate::println!("  total : {} ({} MiB)", ft, ft * 4096 / (1024 * 1024));
    crate::println!("  utilisees: {}", fu);
    crate::println!("  libres: {}", ff);
}

