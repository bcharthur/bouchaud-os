//! Adaptateur bootloader_api 0.11 -> contrat de boot Bouchaud.
//!
//! Ce producteur est utilisé par le chemin UEFI. Il garde toute dépendance à
//! `bootloader_api` hors du coeur du noyau.

use bootloader_api::info::{
    MemoryRegionKind as ApiMemoryRegionKind,
    PixelFormat as ApiPixelFormat,
};
use bootloader_api::BootInfo as ApiBootInfo;

use crate::arch::api::Architecture;

use super::{
    BootInfo, FirmwareKind, FramebufferInfo, FramebufferPixelFormat,
    MemoryRegion, MemoryRegionKind, PlatformKind, RamdiskInfo,
};

const MAX_MEMORY_REGIONS: usize = 512;

const EMPTY_REGION: MemoryRegion = MemoryRegion {
    start: 0,
    len: 0,
    kind: MemoryRegionKind::Reserved,
};

static mut MEMORY_REGIONS: [MemoryRegion; MAX_MEMORY_REGIONS] =
    [EMPTY_REGION; MAX_MEMORY_REGIONS];

static mut NORMALIZED_BOOT_INFO: BootInfo = BootInfo {
    architecture: Architecture::X86_64,
    platform: PlatformKind::Pc,
    firmware: FirmwareKind::Uefi,
    memory_regions: &[],
    memory_regions_complete: false,
    framebuffer: None,
    ramdisk: None,
    physical_memory_offset: None,
    rsdp_address: None,
    device_tree: None,
};

fn framebuffer_info(api: &mut ApiBootInfo) -> Option<FramebufferInfo> {
    let framebuffer = api.framebuffer.as_mut()?;
    let info = framebuffer.info();

    if info.byte_len == 0
        || info.width == 0
        || info.height == 0
        || info.stride < info.width
        || info.bytes_per_pixel == 0
    {
        return None;
    }

    let width = u32::try_from(info.width).ok()?;
    let height = u32::try_from(info.height).ok()?;
    let stride = u32::try_from(info.stride).ok()?;
    let bytes_per_pixel = u8::try_from(info.bytes_per_pixel).ok()?;

    let pixel_format = match info.pixel_format {
        ApiPixelFormat::Rgb => FramebufferPixelFormat::Rgb,
        ApiPixelFormat::Bgr => FramebufferPixelFormat::Bgr,
        ApiPixelFormat::U8 => FramebufferPixelFormat::U8,
        _ => FramebufferPixelFormat::Unknown,
    };

    // `buffer_mut` retourne la vue VIRTUELLE réellement mappée par
    // bootloader_api. On ne suppose donc jamais que BAR0 du GPU est un LFB.
    let buffer = framebuffer.buffer_mut();
    if buffer.len() < info.byte_len {
        return None;
    }

    Some(FramebufferInfo {
        address: buffer.as_mut_ptr() as u64,
        byte_len: info.byte_len,
        width,
        height,
        stride,
        bytes_per_pixel,
        pixel_format,
    })
}

// BOUCHAUD_DEMARRAGE_SANS_ECRAN_V1
//
// Une machine sans moniteur peut ne publier aucun GOP. Le noyau et le bureau
// supposent un framebuffer : on leur en donne un en memoire, que personne ne
// regarde, plutot que de paniquer ou de multiplier les cas particuliers.
const LARGEUR_VIRTUELLE: usize = 1024;
const HAUTEUR_VIRTUELLE: usize = 768;
const OCTETS_VIRTUELS: usize = LARGEUR_VIRTUELLE * HAUTEUR_VIRTUELLE * 4;

#[repr(C, align(4096))]
struct EcranVirtuel([u8; OCTETS_VIRTUELS]);

static mut ECRAN_VIRTUEL: EcranVirtuel = EcranVirtuel([0; OCTETS_VIRTUELS]);

fn ecran_virtuel() -> FramebufferInfo {
    FramebufferInfo {
        address: unsafe { core::ptr::addr_of_mut!(ECRAN_VIRTUEL) } as u64,
        byte_len: OCTETS_VIRTUELS,
        width: LARGEUR_VIRTUELLE as u32,
        height: HAUTEUR_VIRTUELLE as u32,
        stride: LARGEUR_VIRTUELLE as u32,
        bytes_per_pixel: 4,
        pixel_format: FramebufferPixelFormat::Bgr,
    }
}

/// Le firmware n'a donne aucun ecran : l'affichage part dans la memoire.
pub fn sans_ecran() -> bool {
    SANS_ECRAN.load(core::sync::atomic::Ordering::Relaxed)
}

static SANS_ECRAN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn ramdisk_info(api: &ApiBootInfo) -> Option<RamdiskInfo> {
    let address = api.ramdisk_addr.as_ref().copied()?;
    let byte_len = usize::try_from(api.ramdisk_len).ok()?;
    if address == 0 || byte_len == 0 {
        return None;
    }
    // bootloader_api mappe le ramdisk selon mappings.ramdisk_memory puis place
    // cette adresse VIRTUELLE dans BootInfo::ramdisk_addr.
    Some(RamdiskInfo { address, byte_len })
}

/// BOUCHAUD_BOOT_HANDOFF_V1 + BOUCHAUD_PASSAGE_TYPE_STANDARD_V1 : la page que
/// le chargeur A/B a laissee, en memoire EfiACPIReclaimMemory. Ces regions
/// (tables ACPI du firmware, quelques centaines de Kio) sont parcourues page a
/// page, UNE fois, tant que la correspondance physique du chargeur est
/// garantie ; un seul enregistrement valide est accepte, puis efface (il ne
/// doit pas survivre a un redemarrage a chaud). Deux ou plus : aucun
/// (fail-closed, aucun commit de sante sur un passage ambigu).
fn cherche_passage(api: &ApiBootInfo) {
    use bouchaud_update_core::passage::{self, Trouve};
    let Some(decalage) = api.physical_memory_offset.as_ref().copied() else { return };
    let pages = api.memory_regions.iter()
        .filter(|r| r.kind == ApiMemoryRegionKind::UnknownUefi(passage::TYPE_MEMOIRE) && r.end > r.start)
        .flat_map(|r| (r.start..r.end).step_by(passage::PAGE as usize))
        .map(|a| (a, unsafe { core::slice::from_raw_parts((decalage + a) as *const u8, passage::OCTETS) }));
    match passage::unique(pages) {
        Trouve::Un(_, adresse) => {
            let page = unsafe { core::slice::from_raw_parts_mut((decalage + adresse) as *mut u8, passage::OCTETS) };
            crate::kernel::update::note_passage_brut(page);
            page.fill(0);
        }
        Trouve::Plusieurs(n) => crate::kernel::update::note_passage_ambigu(n),
        Trouve::Aucun => {}
    }
}

/// Convertit le BootInfo UEFI en contrat Bouchaud avant d'entrer dans le
/// noyau générique.
pub fn from_bootloader_api(api: &'static mut ApiBootInfo) -> &'static BootInfo {
    let mut count = 0usize;
    let mut complete = true;
    cherche_passage(api);

    for region in api.memory_regions.iter() {
        if region.end <= region.start {
            continue;
        }

        if count == MAX_MEMORY_REGIONS {
            complete = false;
            break;
        }

        let kind = match region.kind {
            ApiMemoryRegionKind::Usable => MemoryRegionKind::Usable,
            _ => MemoryRegionKind::Reserved,
        };

        unsafe {
            MEMORY_REGIONS[count] = MemoryRegion {
                start: region.start,
                len: region.end - region.start,
                kind,
            };
        }
        count += 1;
    }

    let physical_memory_offset = api.physical_memory_offset.as_ref().copied();
    let rsdp_address = api.rsdp_addr.as_ref().copied();
    let ramdisk = ramdisk_info(api);
    let framebuffer = framebuffer_info(api).or_else(|| {
        SANS_ECRAN.store(true, core::sync::atomic::Ordering::Relaxed);
        Some(ecran_virtuel())
    });

    unsafe {
        let regions = core::slice::from_raw_parts(
            core::ptr::addr_of!(MEMORY_REGIONS) as *const MemoryRegion,
            count,
        );

        NORMALIZED_BOOT_INFO = BootInfo {
            architecture: Architecture::X86_64,
            platform: PlatformKind::Pc,
            firmware: FirmwareKind::Uefi,
            memory_regions: regions,
            memory_regions_complete: complete,
            framebuffer,
            ramdisk,
            physical_memory_offset,
            rsdp_address,
            device_tree: None,
        };

        &*core::ptr::addr_of!(NORMALIZED_BOOT_INFO)
    }
}
