//! Pilote graphique HD truecolor via Bochs VBE / BGA (carte `-vga std` QEMU).
//!
//! On programme l'interface DISPI (ports 0x01CE/0x01CF) pour passer en
//! 1280x720x32, on recupere le framebuffer lineaire dans le BAR0 PCI de la carte
//! graphique et on le mappe via l'offset de memoire physique du bootloader. Un
//! double-buffer 32 bits en RAM evite le scintillement ; `present()` le copie
//! tel quel vers le framebuffer (format XRGB8888 little-endian).
//!
//! L'API publique (couleurs en index `u8`, `WIDTH/HEIGHT`, primitives) est
//! conservee : le reste du GUI fonctionne sans modification, mais en HD et en
//! vraies couleurs. `leave()` restaure le mode texte VGA 80x25 pour le shell.

use crate::gui::atelier::loupe;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use crate::arch::x86_64::ports::{inb, outb};
use crate::arch::x86_64::pci;
use crate::kernel::memory;

/// Resolution logique du bureau.
/// Le reference device Stage 2 utilise le mode GOP physiquement prouve 800x600.
/// Le chemin normal conserve 1280x720.
#[cfg(feature = "reference-desktop")]
pub const WIDTH: usize = 800;
#[cfg(feature = "reference-desktop")]
pub const HEIGHT: usize = 600;
#[cfg(not(feature = "reference-desktop"))]
pub const WIDTH: usize = 1280;
#[cfg(not(feature = "reference-desktop"))]
pub const HEIGHT: usize = 720;

/// Dimensions logiques ACTIVES du bureau.
///
/// Hors `reference-desktop`, elles gardent le mode BGA historique.
/// En Stage 2 UEFI, elles sont remplacees par la taille GOP validee AVANT
/// l'allocation du backbuffer et AVANT tout rendu. Le bureau travaille donc
/// directement dans le repere physique du firmware : aucun etirement global.
static CANVAS_WIDTH: AtomicUsize = AtomicUsize::new(WIDTH);
static CANVAS_HEIGHT: AtomicUsize = AtomicUsize::new(HEIGHT);

#[inline]
pub fn width() -> usize {
    CANVAS_WIDTH.load(Ordering::Acquire).max(1)
}

#[inline]
pub fn height() -> usize {
    CANVAS_HEIGHT.load(Ordering::Acquire).max(1)
}

#[inline]
fn set_canvas_size(width: usize, height: usize) {
    CANVAS_WIDTH.store(width.max(1), Ordering::Release);
    CANVAS_HEIGHT.store(height.max(1), Ordering::Release);
}

// Index de palette (API stable). Les valeurs RGB associees sont dans PALETTE.
pub const C_BLACK: u8 = 0;
pub const C_WHITE: u8 = 1;
pub const C_GRAY: u8 = 2;
pub const C_DKGRAY: u8 = 3;
pub const C_BLUE: u8 = 4;
pub const C_DKBLUE: u8 = 5;
pub const C_GREEN: u8 = 6;
pub const C_RED: u8 = 7;
pub const C_CYAN: u8 = 8;
pub const C_YELLOW: u8 = 9;
pub const C_DESKTOP: u8 = 10; // fond du bureau
pub const C_TITLE: u8 = 11;   // barre de titre

/// Palette index -> couleur XRGB8888 (truecolor 24 bits effectifs).
const PALETTE: [u32; 16] = [
    0x0000_0000, // 0 noir
    0x00F0_F0F0, // 1 blanc doux
    0x00B0_B0B0, // 2 gris
    0x0050_5058, // 3 gris fonce
    0x002D_7DD2, // 4 bleu
    0x0014_2138, // 5 bleu fonce
    0x0036_B37A, // 6 vert
    0x00E0_5A5A, // 7 rouge
    0x004F_C3D9, // 8 cyan
    0x00F2_C744, // 9 jaune
    0x001B_2A4A, // 10 fond bureau (bleu nuit)
    0x002C_4373, // 11 barre de titre
    0x0040_3010, // 12 (libre)
    0x000A_4030, // 13 (libre)
    0x0070_7078, // 14 (libre)
    0x0030_3038, // 15 (libre)
];

#[inline]
fn rgb(index: u8) -> u32 {
    PALETTE[(index as usize) & 0x0f]
}

static mut BACK: Option<Vec<u32>> = None;

// BOUCHAUD_GFX_TAMPON_DECALE_V1
//
// LE TAMPON ARRIERE NE DOIT PAS ETRE ALIGNE COMME LES CACHES QU'ON Y RECOPIE.
//
// Le compagnon du tas rend les grandes allocations dans des blocs de 4 Mio
// alignes : le tampon arriere (1280x720x4 = 3,5 Mio), le cache du fond d'ecran,
// toute image plein ecran tombent tous au MEME decalage modulo 4 Mio. Une copie
// ligne a ligne du cache du fond vers le tampon lit donc, a chaque instant, une
// page source et ecrit une page destination dont les adresses ne different que
// par un multiple de 4 Mio.
//
// Sous QEMU TCG, le TLB logiciel est a correspondance directe (index = numero
// de page modulo sa taille, une puissance de deux) : ces deux pages prennent la
// MEME entree, et chaque acces chasse l'autre. Mesure (`BOUCHAUD_PERF_TRAMES`,
// deplacement de fenetre) : 24 ns par pixel pour recopier le fond, contre 3 ns
// pour la meme copie depuis un tampon non aligne -- 6 a 9 ms par trame perdus.
// Sur le materiel, le meme alignement met source et destination dans les memes
// ensembles de cache et provoque le faux recouvrement « 4K aliasing » des
// chargements derriere les ecritures.
//
// Le tampon commence donc `DECALAGE_BACK` pixels apres le debut de son
// allocation : 37 pages et demie. Un nombre impair de pages, eloigne de 0 et de
// +-1 modulo toute puissance de deux a partir de 256 entrees : quelle que soit
// la taille que QEMU donne a son TLB, la page lue et la page ecrite d'une meme
// ligne ne partagent plus d'entree. La demi-page separe aussi les 12 bits bas.
// Cout : 150 Kio.
const DECALAGE_BACK: usize = (37 * 4096 + 2048) / 4;

/// Un tampon arriere de `n` pixels, decale (voir `DECALAGE_BACK`).
fn tampon_arriere(n: usize) -> Vec<u32> {
    vec![0u32; n + DECALAGE_BACK]
}
static mut LFB: *mut u32 = core::ptr::null_mut();
// BOUCHAUD_VIRTIO_GPU_TAMPONS_V1 (P10+.2b) : composer DIRECTEMENT dans la
// memoire DMA du scanout virtio-gpu, sans tampon arriere ni copie. Pris a
// `enter()` si le scanout virtio est monte ; `gpu-tampon copie|direct` pour
// l'A/B. ACTIVE par defaut depuis l'A/B KVM CONVAINCANT de 77e0e5de (run
// 38704459647, job gpu-tampon, 6/6 tours AB/BA : p50 plein ecran 428 -> 232,5
// us, bande 116 -> 110, tuile 72 -> 70 ; pixels TCG et KVM identiques au
// bureau BGA, 0 octet copie, 0 acces pendant un transfert). La CI rejoue l'A/B
// a chaque campagne : un KVM NON_CONVAINCANT rend le defaut a la copie. Le
// bureau n'y ecrit que si aucun transfert n'est en vol
// (`virtio_gpu::tampon_ecrivable`).
static TAMPON_DIRECT_VOULU: AtomicBool = AtomicBool::new(true);
static TAMPON_DIRECT: AtomicBool = AtomicBool::new(false);
/// Octets copies du tampon arriere vers l'ecran (BGA, ou virtio en copie).
static OCTETS_COPIES: AtomicU64 = AtomicU64::new(0);
/// Octets presentes sans copie (virtio en composition directe).
static OCTETS_DIRECTS: AtomicU64 = AtomicU64::new(0);
/// Acces au tampon du bureau alors que l'hote pouvait lire la memoire du
/// scanout (transfert en vol) : doit rester nul.
static ACCES_EN_TRANSFERT: AtomicU64 = AtomicU64::new(0);

// BOUCHAUD_VIRTIO_GPU_TRAME_V1 (P10+.3b) : une trame, une soumission. Entre
// `debut_trame` et `fin_trame`, `present_rect` (virtio seulement) copie comme
// avant mais DIFFERE les commandes ; `fin_trame` soumet le plan
// (`virtio_gpu_trame::planifie`) : quelques transferts, UN flush. Voulu par
// `gpu-trame on|off`. ACTIVE par defaut depuis l'A/B KVM CONVAINCANT de
// b6c99032 (run 38732049308, job gpu-tampon, 6/6 tours : 16 -> 5 commandes par
// trame, p50 474 -> 177,5 us, p95 550 -> 237,5 ; TCG CONVAINCANT ; pixels du
// bureau identiques a BGA 921 362/921 600). La CI rejoue l'A/B ; un KVM
// NON_CONVAINCANT la rend a `off`. Le verrou ne protege que la liste ; il
// n'est jamais tenu pendant une commande.
static TRAME_VOULUE: AtomicBool = AtomicBool::new(true);
const TRAME_REGIONS_MAX: usize = 32;
/// Le cout d'une commande, en pixels transferes (mesure KVM : ~20 us par
/// commande, ~0,4 ns par pixel).
const COUT_COMMANDE_PX: u64 = 32_768;
struct Trame {
    ouverte: bool,
    regions: [crate::drivers::virtio_gpu_tampons::Rect; TRAME_REGIONS_MAX],
    n: usize,
}
static TRAME: crate::kernel::sync::SpinLock<Trame> = crate::kernel::sync::SpinLock::new(Trame {
    ouverte: false,
    regions: [crate::drivers::virtio_gpu_tampons::Rect::vide(); TRAME_REGIONS_MAX],
    n: 0,
});
static TRAMES_FERMEES: AtomicU64 = AtomicU64::new(0);
static REGIONS_DIFFEREES: AtomicU64 = AtomicU64::new(0);

/// `gpu-trame on|off` : la politique ; rend la precedente.
pub fn veut_trame(oui: bool) -> bool {
    TRAME_VOULUE.swap(oui, Ordering::AcqRel)
}

/// Ouvre une trame (sans effet hors virtio ou si la politique est off).
pub fn debut_trame() {
    crate::drivers::dcn_echange::debut();
    if !TRAME_VOULUE.load(Ordering::Acquire) || !VIRTIO_SCANOUT.load(Ordering::Acquire) {
        return;
    }
    let mut trame = TRAME.lock();
    trame.ouverte = true;
    trame.n = 0;
}

/// Ferme la trame : soumet le plan de ses regions. Sans trame ouverte, rien.
pub fn fin_trame() {
    if crate::drivers::dcn_echange::actif() {
        let t = crate::kernel::timer::monotonic_ns();
        presente_echange(crate::drivers::encodage_gop::FormatGop::Bgr, &[]);
        NANOS_DANS_PRESENT.fetch_add(crate::kernel::timer::monotonic_ns().saturating_sub(t), Ordering::Relaxed);
        return;
    }
    let (plan, n) = {
        let mut trame = TRAME.lock();
        if !trame.ouverte {
            return;
        }
        trame.ouverte = false;
        let n = trame.n;
        (crate::drivers::virtio_gpu_trame::planifie(&trame.regions[..n], COUT_COMMANDE_PX), n)
    };
    TRAMES_FERMEES.fetch_add(1, Ordering::Relaxed);
    REGIONS_DIFFEREES.fetch_add(n as u64, Ordering::Relaxed);
    if plan.nb == 0 || !VIRTIO_SCANOUT.load(Ordering::Acquire) {
        return;
    }
    if !crate::drivers::virtio_gpu::presente_trame(&plan) && !crate::drivers::virtio_gpu::actif() {
        VIRTIO_SCANOUT.store(false, Ordering::Release);
        quitte_memoire_scanout();
        reprend_gop_apres_virtio();
    }
}

/// BOUCHAUD_GPU_COMPOSITION_V2 : ferme la trame en composant aussi les
/// fenetres `couches` par le GPU (voir `virtio_gpu::presente_trame_gpu`).
/// Rend `false` si le GPU n'a pas pu composer : le bureau doit alors TOUT
/// repeindre par le processeur (la memoire du scanout ne contient pas les
/// fenetres que le GPU posait).
pub fn fin_trame_gpu(couches: &[crate::drivers::virtio_gpu::CoucheGpu]) -> bool {
    if crate::drivers::dcn_echange::actif() {
        let t = crate::kernel::timer::monotonic_ns();
        let ok = presente_echange(crate::drivers::encodage_gop::FormatGop::Bgr, couches);
        NANOS_DANS_PRESENT.fetch_add(crate::kernel::timer::monotonic_ns().saturating_sub(t), Ordering::Relaxed);
        return ok;
    }
    let (plan, n) = {
        let mut trame = TRAME.lock();
        if !trame.ouverte {
            return false;
        }
        trame.ouverte = false;
        let n = trame.n;
        (crate::drivers::virtio_gpu_trame::planifie(&trame.regions[..n], COUT_COMMANDE_PX), n)
    };
    TRAMES_FERMEES.fetch_add(1, Ordering::Relaxed);
    REGIONS_DIFFEREES.fetch_add(n as u64, Ordering::Relaxed);
    if !VIRTIO_SCANOUT.load(Ordering::Acquire) {
        return false;
    }
    if crate::drivers::virtio_gpu::presente_trame_gpu(&plan, couches) {
        return true;
    }
    // Le bureau de cette trame part quand meme en 2D s'il a change.
    // Une trame avec des degats uniquement dans les fenetres peut perdre le
    // GPU elle aussi : elle doit quitter le scanout meme sans transfert 2D.
    let presente_2d = plan.nb > 0 && crate::drivers::virtio_gpu::presente_trame(&plan);
    if !presente_2d && !crate::drivers::virtio_gpu::actif() {
        VIRTIO_SCANOUT.store(false, Ordering::Release);
        quitte_memoire_scanout();
        reprend_gop_apres_virtio();
    }
    false
}

/// Une trame PEUT-elle s'ouvrir (politique `gpu-trame on` et scanout
/// virtio) ? Le compositeur GPU ne sert qu'une trame : sans elle, les regions
/// partent une a une, avant que le GPU ait pose les fenetres.
pub fn trame_possible() -> bool {
    composition_directe() || TRAME_VOULUE.load(Ordering::Acquire) && VIRTIO_SCANOUT.load(Ordering::Acquire)
}

/// BOUCHAUD_COMPOSITION_DIRECTE_V1 : le moteur de copie AMD pose-t-il les
/// fenetres a l'ecran sans passer par l'image du bureau ? Une vue distante, qui
/// lit cette image, la recoit de `composition::sert_la_vue`, a sa cadence.
pub fn composition_directe() -> bool {
    crate::drivers::dcn_echange::actif() && crate::drivers::amd::sdma::directe()
        && width() == 1920 && !loupe::active()
}

/// BOUCHAUD_LOUPE_V1 : ecrit l'image agrandie du bureau. Faux : loupe rangee, ou
/// ecran compose dans sa propre memoire (virtio), ou elle ne sait pas agir.
fn ecrit_loupe(ecrit: impl FnMut(usize, &[u32])) -> bool {
    if !loupe::active() || TAMPON_DIRECT.load(Ordering::Acquire) { return false; }
    let (l, h) = (width(), height());
    loupe::agrandit(back(), l, h, loupe::Vue::courante(l, h), ecrit);
    true
}

/// `(voulue, trames fermees, regions differees)`.
pub fn compteurs_trame() -> (bool, u64, u64) {
    (
        TRAME_VOULUE.load(Ordering::Acquire),
        TRAMES_FERMEES.load(Ordering::Relaxed),
        REGIONS_DIFFEREES.load(Ordering::Relaxed),
    )
}

/// Dans une trame ouverte, retient le rectangle (rend vrai) ; sinon faux --
/// l'appelant presente tout de suite.
fn differe_dans_la_trame(x: usize, y: usize, l: usize, h: usize) -> bool {
    if !VIRTIO_SCANOUT.load(Ordering::Acquire) {
        return false;
    }
    let mut trame = TRAME.lock();
    if !trame.ouverte {
        return false;
    }
    let r = crate::drivers::virtio_gpu_tampons::Rect { x: x as u32, y: y as u32, largeur: l as u32, hauteur: h as u32 };
    if trame.n < TRAME_REGIONS_MAX {
        let n = trame.n;
        trame.regions[n] = r;
        trame.n += 1;
    } else {
        // Liste pleine : le rectangle rejoint le dernier (couverture gardee).
        trame.regions[TRAME_REGIONS_MAX - 1] = trame.regions[TRAME_REGIONS_MAX - 1].union(r);
    }
    true
}
// BOUCHAUD_GFX_DRAPEAUX_ATOMIQUES_V1
//
// Ces trois drapeaux etaient des `static mut` ecrits par le bureau (sous le
// gros verrou) et lus par les appels systeme de `/dev/fb0` et de la console
// virtuelle (`ioctl`, `mmap`) -- qui ne le prennent plus. Lecture et ecriture
// concurrentes d'un `static mut` sont une course de donnees : ce sont
// maintenant des atomiques. Leur ordre mutuel ne porte aucun invariant ; le
// basculement complet reste serialise par `BASCULE`.
static HD_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Vrai pendant qu'un processus ring 3 possede logiquement la sortie video.
///
/// Le mode BGA reste actif : seul `present()` du bureau est suspendu. Le
/// client userland peut donc ecrire `/dev/fb0` sans transition par le VGA texte.
static USERLAND_OWNS_DISPLAY: AtomicBool = AtomicBool::new(false);
/// Adresse *physique* du framebuffer lineaire, memorisee pour pouvoir le
/// remapper dans un espace d'adressage utilisateur (`mmap` de `/dev/fb0`).
static LFB_PHYS: AtomicU64 = AtomicU64::new(0);

// BOUCHAUD_STAGE2_GOP_BACKEND
#[derive(Clone, Copy)]
struct FirmwareFramebuffer {
    address: u64,
    byte_len: usize,
    width: usize,
    height: usize,
    stride: usize,
    format: crate::boot::FramebufferPixelFormat,
}

static mut FIRMWARE_FB: Option<FirmwareFramebuffer> = None;
static FIRMWARE_PRESENT_OK: AtomicUsize = AtomicUsize::new(0);

pub fn install_firmware_framebuffer(info: crate::boot::FramebufferInfo) -> bool {
    // BOUCHAUD_STAGE2_RESPONSIVE_INPUT_V1
    // La taille physique vient du GOP UEFI, avant tout rendu GUI.
    // Le backend accepte aussi un ecran plus petit que le canvas logique :
    // la projection runtime sait agrandir OU reduire.
    if info.address == 0
        || info.bytes_per_pixel != 4
        || (info.width as usize) < 320
        || (info.height as usize) < 200
        || info.stride < info.width
    {
        return false;
    }
    if !matches!(
        info.pixel_format,
        crate::boot::FramebufferPixelFormat::Rgb
            | crate::boot::FramebufferPixelFormat::Bgr
    ) {
        return false;
    }
    let Some(required) = (info.stride as usize)
        .checked_mul(info.height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return false;
    };
    if required > info.byte_len {
        return false;
    }

    let native_width = info.width as usize;
    let native_height = info.height as usize;
    unsafe {
        FIRMWARE_FB = Some(FirmwareFramebuffer {
            address: info.address,
            byte_len: info.byte_len,
            width: native_width,
            height: native_height,
            stride: info.stride as usize,
            format: info.pixel_format,
        });
    }

    // Invariant Stage 2 final : le repere GUI EST le repere GOP.
    set_canvas_size(native_width, native_height);
    FIRMWARE_PRESENT_OK.store(0, Ordering::Release);

    // LE FRAMEBUFFER PASSE EN ECRITURE COMBINEE.
    //
    // Le micrologiciel decrit cette fenetre comme non cachable, et il a raison
    // pour des registres. Ce n'en est pas : l'ordre des pixels n'importe pas,
    // et personne ne relit un pixel. Sans cette bascule, chaque ecriture part
    // en transaction isolee -- 110 Mo/s mesures sur la machine de reference,
    // soit soixante-quinze millisecondes par trame plein ecran.
    //
    // Un echec n'est pas fatal : l'ecran reste lent, et le dit.
    match crate::kernel::vmm::passe_en_ecriture_combinee(info.address, info.byte_len as u64) {
        Ok(pages) => crate::serial_println!(
            "BOUCHAUD_GOP_ECRITURE_COMBINEE pages={} adresse={:#x} octets={} \
coeurs_pat={} pat={:#018x}",
            pages,
            info.address,
            info.byte_len,
            crate::arch::x86_64::pat::coeurs_configures(),
            // La valeur BRUTE : un compteur peut mentir par omission, seize
            // octets de MSR ne mentent pas.
            crate::arch::x86_64::pat::valeur_brute(),
        ),
        Err(raison) => crate::serial_println!(
            "BOUCHAUD_GOP_ECRITURE_COMBINEE_REFUSEE raison={} adresse={:#x} \
consequence=chaque-trame-plein-ecran-coute-son-debit-non-cache",
            raison,
            info.address,
        ),
    }
    true
}

fn firmware_fb() -> Option<FirmwareFramebuffer> {
    unsafe { FIRMWARE_FB }
}

/// (largeur, hauteur) du mode GOP, si le framebuffer du micrologiciel sert.
pub fn dimensions_gop() -> Option<(usize, usize)> {
    firmware_fb().map(|fb| (fb.width, fb.height))
}

/// Prepare le triple tampon du DCN si le GOP est celui qu'il sait relayer.
pub fn prepare_echange() -> bool {
    firmware_fb().is_some_and(|fb| fb.stride == 1920
        && matches!(fb.format, crate::boot::FramebufferPixelFormat::Bgr)
        && crate::drivers::dcn_echange::prepare(fb.address as usize))
}

fn firmware_backend_installed() -> bool {
    firmware_fb().is_some()
}

pub fn firmware_present_verified() -> bool {
    FIRMWARE_PRESENT_OK.load(Ordering::Acquire) == 1
}


/// Resolution PHYSIQUE du GOP firmware installe.
pub fn firmware_resolution() -> Option<(usize, usize)> {
    firmware_fb().map(|fb| (fb.width, fb.height))
}

/// Echelle du viewport en milli-unites, utile pour les diagnostics.
/// 1000 = 1.0x.
pub fn firmware_scale_milli() -> Option<(usize, usize)> {
    let fb = firmware_fb()?;
    Some((
        fb.width.saturating_mul(1000) / width().max(1),
        fb.height.saturating_mul(1000) / height().max(1),
    ))
}

fn firmware_pixel_offset(fb: FirmwareFramebuffer, x: usize, y: usize) -> Option<usize> {
    if x >= fb.width || y >= fb.height {
        return None;
    }
    let pixel = y.checked_mul(fb.stride)?.checked_add(x)?;
    let byte = pixel.checked_mul(4)?;
    (byte.checked_add(4)? <= fb.byte_len).then_some(byte)
}

fn firmware_write_pixel(fb: FirmwareFramebuffer, x: usize, y: usize, rgb: u32) -> bool {
    let Some(offset) = firmware_pixel_offset(fb, x, y) else { return false; };
    let r = ((rgb >> 16) & 0xff) as u8;
    let g = ((rgb >> 8) & 0xff) as u8;
    let b = (rgb & 0xff) as u8;
    let bytes = match fb.format {
        crate::boot::FramebufferPixelFormat::Rgb => [r, g, b, 0],
        crate::boot::FramebufferPixelFormat::Bgr => [b, g, r, 0],
        _ => return false,
    };
    let base = fb.address as *mut u8;
    unsafe {
        for (i, byte) in bytes.iter().enumerate() {
            core::ptr::write_volatile(base.add(offset + i), *byte);
        }
    }
    true
}

fn firmware_read_pixel(fb: FirmwareFramebuffer, x: usize, y: usize) -> Option<u32> {
    let offset = firmware_pixel_offset(fb, x, y)?;
    let base = fb.address as *const u8;
    let p0 = unsafe { core::ptr::read_volatile(base.add(offset)) };
    let p1 = unsafe { core::ptr::read_volatile(base.add(offset + 1)) };
    let p2 = unsafe { core::ptr::read_volatile(base.add(offset + 2)) };
    let (r, g, b) = match fb.format {
        crate::boot::FramebufferPixelFormat::Rgb => (p0, p1, p2),
        crate::boot::FramebufferPixelFormat::Bgr => (p2, p1, p0),
        _ => return None,
    };
    Some(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
}

fn present_firmware_rect(x: usize, y: usize, rect_width: usize, rect_height: usize) {
    let _blackbox_present = crate::kernel::blackbox::gfx_present(
        x, y, rect_width, rect_height,
    ); // BOUCHAUD_TRIGKEY_BLACKBOX_V1
    let Some(fb) = firmware_fb() else { return; };
    if userland_owns_display() {
        REFUS_USERLAND.fetch_add(1, Ordering::Relaxed);
        return;
    }

    let debut_copie = crate::kernel::timer::monotonic_ns();
    let canvas_width = width();
    let canvas_height = height();
    if fb.width != canvas_width || fb.height != canvas_height {
        FIRMWARE_PRESENT_OK.store(0, Ordering::Release);
        REFUS_LFB.fetch_add(1, Ordering::Relaxed);
        return;
    }

    let buf = back();
    if buf.len() < canvas_width.saturating_mul(canvas_height) {
        FIRMWARE_PRESENT_OK.store(0, Ordering::Release);
        REFUS_TAMPON.fetch_add(1, Ordering::Relaxed);
        return;
    }

    let x1 = x.saturating_add(rect_width).min(canvas_width);
    let y1 = y.saturating_add(rect_height).min(canvas_height);
    if x >= x1 || y >= y1 {
        REFUS_RECT_VIDE.fetch_add(1, Ordering::Relaxed);
        return;
    }

    let base = fb.address as *mut u32;
    let count = x1 - x;
    let rows = y1 - y;

    // BOUCHAUD_GOP_PRESENT_LIGNES_V1 : format et bornes decides UNE fois par
    // rectangle (avant : un appel d'encodage, une multiplication verifiee et
    // un test de bornes par pixel). Un refus n'ecrit desormais plus rien.
    use crate::drivers::encodage_gop::{encode_ligne, rectangle_dans_lfb, FormatGop};
    let format = match fb.format {
        crate::boot::FramebufferPixelFormat::Bgr => FormatGop::Bgr,
        crate::boot::FramebufferPixelFormat::Rgb => FormatGop::Rgb,
        _ => {
            FIRMWARE_PRESENT_OK.store(0, Ordering::Release);
            REFUS_LFB.fetch_add(1, Ordering::Relaxed);
            return;
        }
    };
    if fb.stride < canvas_width || !rectangle_dans_lfb(x1, y1, fb.stride, fb.byte_len) {
        FIRMWARE_PRESENT_OK.store(0, Ordering::Release);
        REFUS_LFB.fetch_add(1, Ordering::Relaxed);
        return;
    }
    // BOUCHAUD_DCN_ECHANGE_V1 : la trame ira dans une surface libre.
    if let Some(seule) = crate::drivers::dcn_echange::note((x as u32, y as u32, x1 as u32, y1 as u32)) {
        if seule {
            presente_echange(format, &[]);
        }
        note_copie_lfb(debut_copie, x, y, count, rows);
        return;
    }
    let agrandie = ecrit_loupe(|row, ligne| {
        // SAFETY : comme ci-dessous ; `present_rect` a demande tout l'ecran.
        unsafe { encode_ligne(format, ligne, base.add(row * fb.stride)); }
    });
    for row in if agrandie { y1..y1 } else { y..y1 } {
        let src_row = row * canvas_width;
        // SAFETY: `rectangle_dans_lfb` borne le dernier pixel ecrit ; le LFB
        // est aligne sur la page.
        unsafe {
            encode_ligne(format, &buf[src_row + x..src_row + x1], base.add(row * fb.stride + x));
        }
    }

    // LA BARRIERE, SANS LAQUELLE L'ECRITURE COMBINEE SE RETOURNE CONTRE NOUS.
    //
    // En ecriture combinee, les ecritures restent dans les tampons du
    // processeur et partent groupees, quand il le decide. C'est precisement ce
    // qui fait passer une trame plein ecran de soixante-quinze millisecondes a
    // quelques-unes -- et c'est aussi ce qui rend une trame invisible tant que
    // les tampons n'ont pas ete vides.
    //
    // `sfence` les vide. Il coute quelques dizaines de cycles, une fois par
    // presentation, contre huit megaoctets qu'il rend visibles.
    core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
    unsafe { core::arch::asm!("sfence", options(nomem, nostack, preserves_flags)) };

    // Le readback est un invariant d'initialisation, pas une taxe par damage.
    // Une fois un pixel CPU->GOP relu correctement, les presentations suivantes
    // gardent le chemin chaud sans lecture MMIO supplementaire.
    if !agrandie && FIRMWARE_PRESENT_OK.load(Ordering::Acquire) != 1 {
        let sample_x = x + count / 2;
        let sample_y = y + rows / 2;
        let expected = buf[sample_y * canvas_width + sample_x] & 0x00ff_ffff;
        let observed = firmware_read_pixel(fb, sample_x, sample_y);
        FIRMWARE_PRESENT_OK.store((observed == Some(expected)) as usize, Ordering::Release);
    }

    note_copie_lfb(debut_copie, x, y, count, rows);
}

fn note_copie_lfb(debut_copie: u64, x: usize, y: usize, count: usize, rows: usize) {
    NANOS_DANS_PRESENT.fetch_add(
        crate::kernel::timer::monotonic_ns().saturating_sub(debut_copie),
        Ordering::Relaxed,
    );
    PRESENTS_COPIES.fetch_add(1, Ordering::Relaxed);
    PIXELS_COPIES_LFB.fetch_add((count * rows) as u64, Ordering::Relaxed);
    DERNIER_PRESENT_RECT.store(empaquete_rect(x, y, count, rows), Ordering::Relaxed);
    DERNIER_PRESENT_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Relaxed);
    crate::drivers::gpu::note_present(count * rows * core::mem::size_of::<u32>());
}

/// Le bureau compose, s'il est au format et a la taille de l'ecran natif :
/// un moteur de copie peut alors le lire tel quel.
pub fn image_bureau() -> Option<(*const u32, usize)> {
    let buf = back();
    (width() == 1920 && buf.len() >= 1920 * 1080).then(|| (buf.as_ptr(), buf.len()))
}

/// Copie les zones en retard vers la surface libre, puis demande l'echange.
/// Le format et la geometrie sont ceux que `dcn_echange::prepare` a reconnus.
fn presente_echange(format: crate::drivers::encodage_gop::FormatGop,
    couches: &[crate::drivers::virtio_gpu::CoucheGpu]) -> bool {
    let largeur = width();
    let buf = back();
    if largeur != 1920 || buf.len() < 1920 * 1080 {
        return couches.is_empty() && crate::drivers::amd::bureau::zones().1 == 0;
    }
    crate::drivers::dcn_echange::fin(couches, |surface, z| {
        // SAFETY : comme ci-dessous.
        if ecrit_loupe(|y, ligne| if (z.1 as usize..z.3 as usize).contains(&y) {
            unsafe { crate::drivers::encodage_gop::encode_ligne(format, &ligne[z.0 as usize..z.2 as usize], surface.add(y * largeur + z.0 as usize)); }
        }) { return; }
        for y in z.1 as usize..z.3 as usize {
            // SAFETY : zones bornees a 1920 x 1080 par `present_firmware_rect` ;
            // surface de cette taille, alignee sur la page.
            unsafe {
                crate::drivers::encodage_gop::encode_ligne(format,
                    &buf[y * largeur + z.0 as usize..y * largeur + z.2 as usize],
                    surface.add(y * largeur + z.0 as usize));
            }
        }
    })
}

fn present_firmware_full() {
    present_firmware_rect(0, 0, width(), height());
}

// --- Interface DISPI (Bochs VBE Extensions / BGA) ---------------------------

const VBE_DISPI_INDEX: u16 = 0x01CE;
const VBE_DISPI_DATA: u16 = 0x01CF;

const DISPI_INDEX_ID: u16 = 0;
const DISPI_INDEX_XRES: u16 = 1;
const DISPI_INDEX_YRES: u16 = 2;
const DISPI_INDEX_BPP: u16 = 3;
const DISPI_INDEX_ENABLE: u16 = 4;
const DISPI_INDEX_VIRT_WIDTH: u16 = 6;
const DISPI_INDEX_X_OFFSET: u16 = 8;
const DISPI_INDEX_Y_OFFSET: u16 = 9;

const DISPI_DISABLED: u16 = 0x00;
const DISPI_ENABLED: u16 = 0x01;
const DISPI_LFB_ENABLED: u16 = 0x40;

unsafe fn outw(port: u16, value: u16) {
    core::arch::asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack, preserves_flags));
}
unsafe fn inw(port: u16) -> u16 {
    let value: u16;
    core::arch::asm!("in ax, dx", out("ax") value, in("dx") port, options(nomem, nostack, preserves_flags));
    value
}

fn dispi_write(index: u16, value: u16) {
    unsafe {
        outw(VBE_DISPI_INDEX, index);
        outw(VBE_DISPI_DATA, value);
    }
}
fn dispi_read(index: u16) -> u16 {
    unsafe {
        outw(VBE_DISPI_INDEX, index);
        inw(VBE_DISPI_DATA)
    }
}

// Programme la carte en mode lineaire 32 bits a la resolution voulue.
/// Resolution d'un banc de rendu, choisie a la construction
/// (`BOUCHAUD_BANC_ECRAN=1920x1080`). Absente de toute image livree.
fn ecran_de_banc() -> Option<(usize, usize)> {
    let (l, h) = option_env!("BOUCHAUD_BANC_ECRAN")?.split_once('x')?;
    Some((l.parse().ok()?, h.parse().ok()?))
}

fn bga_set_mode(w: u16, h: u16) {
    dispi_write(DISPI_INDEX_ENABLE, DISPI_DISABLED);
    dispi_write(DISPI_INDEX_XRES, w);
    dispi_write(DISPI_INDEX_YRES, h);
    dispi_write(DISPI_INDEX_BPP, 32);
    dispi_write(DISPI_INDEX_VIRT_WIDTH, w);
    dispi_write(DISPI_INDEX_X_OFFSET, 0);
    dispi_write(DISPI_INDEX_Y_OFFSET, 0);
    dispi_write(DISPI_INDEX_ENABLE, DISPI_ENABLED | DISPI_LFB_ENABLED);
}

// Localise le framebuffer lineaire (BAR0 de la carte graphique) et le mappe.
fn locate_lfb() -> Option<*mut u32> {
    let dev = pci::find_display()?;
    pci::enable_bus_master(&dev);
    let bar0 = pci::bar(&dev, 0);
    // BAR memoire : on masque les 4 bits de poids faible (drapeaux).
    let phys = (bar0 & 0xFFFF_FFF0) as u64;
    if phys == 0 { return None; }
    LFB_PHYS.store(phys, Ordering::Release);
    Some(memory::phys_to_virt(phys) as *mut u32)
}

/// Adresse physique du framebuffer lineaire, si la carte a ete localisee.
///
/// Utilisee par `/dev/fb0` : `mmap` mappe ces pages telles quelles dans
/// l'espace utilisateur, ce qui evite toute copie entre un serveur graphique
/// en ring 3 et l'ecran.
pub fn lfb_phys() -> Option<u64> {
    if firmware_backend_installed() {
        return None;
    }
    // BOUCHAUD_VIRTIO_GPU_2D_V1 : la memoire du scanout virtio n'est pas un
    // ecran. Un pixel n'y devient visible qu'apres TRANSFER_TO_HOST_2D +
    // RESOURCE_FLUSH, que seul le noyau emet. La ceder a un client ring 3
    // donnerait un ecran fige sans un mot : on refuse (mmap -> ENODEV).
    if VIRTIO_SCANOUT.load(Ordering::Acquire) {
        return None;
    }
    let phys = LFB_PHYS.load(Ordering::Acquire);
    if phys == 0 {
        // Le mode HD n'a pas encore ete active : on interroge le PCI.
        let dev = pci::find_display()?;
        let bar0 = pci::bar(&dev, 0);
        let phys = (bar0 & 0xFFFF_FFF0) as u64;
        if phys == 0 { return None; }
        LFB_PHYS.store(phys, Ordering::Release);
        return Some(phys);
    }
    Some(phys)
}

/// Debit MESURE vers le framebuffer, en mebioctets par seconde.
///
/// # Pourquoi ce chiffre est publie
///
/// C'est lui qui nomme le defaut, et il est le seul a le faire. Sur la machine
/// de reference il valait environ cent dix : huit megaoctets en soixante-quinze
/// millisecondes, pour une trame plein ecran. La memoire normale du meme
/// processeur en fait dix a vingt MILLE.
///
/// Un bureau qui ne redessine qu'un curseur ne montre rien de cette lenteur ;
/// elle devient brutale des qu'une fenetre est agrandie. Le chiffre, lui, la
/// dit tout le temps.
///
/// Ce qu'on attend : quelques milliers apres la bascule en ecriture combinee,
/// une centaine sans elle.
pub fn debit_framebuffer_mio_s() -> u64 {
    let octets = PIXELS_COPIES_LFB.load(Ordering::Relaxed)
        .saturating_mul(core::mem::size_of::<u32>() as u64);
    let ns = NANOS_DANS_PRESENT.load(Ordering::Relaxed);
    if ns == 0 {
        return 0;
    }
    // En u64 le produit saturait après seulement 18,4 Go de présentation.
    ((octets as u128 * 1_000_000_000) / ns as u128 / (1024 * 1024)) as u64
}

/// Nanosecondes passees DANS les copies vers le framebuffer.
static NANOS_DANS_PRESENT: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// Resolution courante du framebuffer (largeur, hauteur) en pixels.
pub fn resolution() -> (usize, usize) {
    (width(), height())
}

// --- Entree / sortie du mode graphique --------------------------------------

/// Le bureau graphique HD est-il actif ? Utilise par les commandes qui lisent
/// le clavier en direct (ex. REPL Python) : en mode graphique, le clavier est
/// pompe par le window manager, une lecture bloquante gelerait le bureau.
pub fn is_active() -> bool {
    HD_ACTIVE.load(Ordering::Acquire)
}

/// Le framebuffer physique est-il temporairement cede a un client ring 3 ?
pub fn userland_owns_display() -> bool {
    USERLAND_OWNS_DISPLAY.load(Ordering::Acquire)
}

/// Cede logiquement l'ecran au userland sans repasser par le mode VGA texte.
///
/// Le gestionnaire de fenetres conserve son backbuffer en RAM. Tant que le
/// handoff est actif, `present()` devient un no-op ; le client peut donc mapper
/// `/dev/fb0` et peindre le LFB sans etre ecrase par une trame du bureau.
pub fn handoff_to_userland() -> bool {
    if firmware_backend_installed() {
        return false;
    }
    if !is_active() {
        enter();
    }
    if !is_active() {
        crate::serial_println!("[gfx] handoff userland impossible : BGA inactif");
        return false;
    }
    if VIRTIO_SCANOUT.load(Ordering::Acquire) {
        // Meme raison que `lfb_phys` : un client ring 3 n'a aucun moyen de
        // presenter sur le scanout virtio-gpu 2D. Le bureau garde l'ecran.
        crate::serial_println!("[gfx] handoff userland refuse : scanout virtio-gpu 2D (aucune presentation depuis le ring 3)");
        return false;
    }
    USERLAND_OWNS_DISPLAY.store(true, Ordering::Release);
    crate::drivers::gpu::note_handoff(true);
    crate::serial_println!("[gfx] framebuffer cede au userland (BGA conserve)");
    true
}

/// Reprend la presentation du bureau apres la fin du client userland.
pub fn resume_from_userland() {
    if !is_active() {
        // Filet de securite : le plugin Qt ne devrait pas couper BGA car ses
        // KDSETMODE sont des no-op dans l'ABI, mais on sait se reconstruire si
        // un futur backend le fait.
        enter();
    }
    USERLAND_OWNS_DISPLAY.store(false, Ordering::Release);
    crate::drivers::gpu::note_handoff(false);
    crate::serial_println!("[gfx] framebuffer repris par le bureau");
}

// BOUCHAUD_AFFICHAGE_BASCULE_V1
//
// La bascule en mode graphique reecrit l'etat global du pilote (BACK, LFB,
// HD_ACTIVE...). Elle etait serialisee par le gros verrou de l'appel systeme
// `openat` ; elle l'est desormais par CE verrou, qui ne protege qu'elle. Deux
// ouvertures simultanees de /dev/fb ne basculent plus deux fois (double
// allocation du double-tampon, mode BGA reprogramme sous les pieds du premier).
static BASCULE: crate::kernel::sync::SleepMutex<()> = crate::kernel::sync::SleepMutex::new(());

/// Bascule en mode graphique SI ce n'est pas deja fait, test et bascule sous
/// le meme verrou.
pub fn entre_si_inactif() {
    let _bascule = BASCULE.lock();
    if !is_active() {
        enter_verrouille();
    }
}

/// Passe en mode graphique HD (1280x720x32) et alloue le double-buffer.
/// Si la carte BGA est absente, le double-buffer existe quand meme mais
/// `present()` est sans effet (le shell texte reste accessible via Echap).
pub fn enter() {
    let _bascule = BASCULE.lock();
    enter_verrouille();
}

fn enter_verrouille() {
    TAMPON_DIRECT.store(false, Ordering::Release);
    if firmware_backend_installed() {
        let canvas_width = width();
        let canvas_height = height();
        unsafe {
            BACK = Some(tampon_arriere(canvas_width * canvas_height));
            LFB = core::ptr::null_mut();
            LFB_PHYS.store(0, Ordering::Release);
            USERLAND_OWNS_DISPLAY.store(false, Ordering::Release);
            HD_ACTIVE.store(true, Ordering::Release);
        }
        // Le profil experimental conserve le GOP primaire en secours.
        // Le scanout VirtIO secondaire n'est choisi qu'apres preuve 3D.
        if cfg!(feature = "p10-virgl-experimental") && crate::drivers::virtio_gpu::composition_gpu_etalonnee() {
            if let Some((memoire, physique)) = crate::drivers::virtio_gpu::active_scanout(canvas_width, canvas_height) {
                unsafe { LFB = memoire; }
                LFB_PHYS.store(physique, Ordering::Release);
                VIRTIO_SCANOUT.store(true, Ordering::Release);
                crate::drivers::gpu::activate_virtio_2d(canvas_width, canvas_height, 32, physique);
                reset_clip();
                crate::serial_println!("[gfx] UEFI scanout=virtio GOP=secours");
                return;
            }
        }
        reset_clip();
        FIRMWARE_PRESENT_OK.store(0, Ordering::Release);
        crate::serial_println!(
            "[gfx] GOP firmware natif actif ({}x{}, no scaling, no PCI/BGA)",
            canvas_width,
            canvas_height
        );
        return;
    }

    let (largeur, hauteur) = ecran_de_banc().unwrap_or((WIDTH, HEIGHT));
    set_canvas_size(largeur, hauteur);
    let id = dispi_read(DISPI_INDEX_ID);
    let lfb = locate_lfb();
    unsafe {
        BACK = Some(tampon_arriere(width() * height()));
        USERLAND_OWNS_DISPLAY.store(false, Ordering::Release);
        match (id >= 0xB0C0 && id <= 0xB0C5, lfb) {
            (true, Some(p)) => {
                bga_set_mode(width() as u16, height() as u16);
                LFB = p;
                HD_ACTIVE.store(true, Ordering::Release);
                crate::drivers::gpu::activate_bga(width(), height(), 32, LFB_PHYS.load(Ordering::Acquire));
                crate::serial_println!("[gfx] BGA HD actif ({}x{}x32, id={:#x})", width(), height(), id);
            }
            _ => {
                // BOUCHAUD_VIRTIO_GPU_2D_V1 : sans BGA, le scanout 2D
                // virtio-gpu -- seulement si son autotest a reussi. Avec BGA,
                // rien ne change (politique_scanout : BGA d'abord).
                let choix = crate::drivers::politique_scanout::choisit(
                    false,
                    false,
                    crate::drivers::virtio_gpu::pret(),
                );
                let virtio = if choix == crate::drivers::politique_scanout::Scanout::Virtio2d {
                    crate::drivers::virtio_gpu::active_scanout(width(), height())
                } else {
                    None
                };
                match virtio {
                    Some((memoire, physique)) => {
                        LFB = memoire;
                        LFB_PHYS.store(physique, Ordering::Release);
                        let mode = crate::drivers::virtio_gpu_tampons::mode(
                            TAMPON_DIRECT_VOULU.load(Ordering::Acquire),
                            !memoire.is_null(),
                            if crate::drivers::virtio_gpu::tampon_ecrivable() {
                                crate::drivers::virtio_gpu_tampons::Etat::Composition
                            } else {
                                crate::drivers::virtio_gpu_tampons::Etat::Inconnu
                            },
                        );
                        if mode == crate::drivers::virtio_gpu_tampons::Mode::Direct {
                            // Le bureau compose dans la memoire du scanout :
                            // le tampon arriere (3,7 Mo) n'a plus d'objet.
                            BACK = None;
                            TAMPON_DIRECT.store(true, Ordering::Release);
                        }
                        VIRTIO_SCANOUT.store(true, Ordering::Release);
                        HD_ACTIVE.store(true, Ordering::Release);
                        crate::drivers::gpu::activate_virtio_2d(width(), height(), 32, physique);
                        crate::serial_println!(
                            "[gfx] BGA indisponible (id={:#x}) : scanout virtio-gpu 2D actif ({}x{}x32, aucune acceleration)",
                            id, width(), height()
                        );
                    }
                    None => {
                        LFB = core::ptr::null_mut();
                        VIRTIO_SCANOUT.store(false, Ordering::Release);
                        HD_ACTIVE.store(false, Ordering::Release);
                        crate::drivers::gpu::deactivate();
                        crate::serial_println!(
                            "[gfx] BGA indisponible (id={:#x}) : present() inactif (scanout={})",
                            id, choix.label()
                        );
                    }
                }
            }
        }
    }
    reset_clip();
}

/// Le bureau presente-t-il par le scanout virtio-gpu 2D (et non par BGA) ?
///
/// Vrai seulement apres `active_scanout` reussi, et tant que le peripherique
/// repond : `virtio_gpu::presente` le retire apres des echecs consecutifs.
static VIRTIO_SCANOUT: AtomicBool = AtomicBool::new(false);

/// Apres une copie dans la memoire du scanout virtio : transfert + flush du
/// rectangle. Sans effet avec BGA ou le GOP.
/// Vrai si le rectangle a ete transfere et affiche (ou si l'ecran n'est pas
/// virtio) ; faux si le peripherique a refuse le transfert ou le flush.
#[inline]
fn presente_virtio(x: usize, y: usize, largeur: usize, hauteur: usize) -> bool {
    if !VIRTIO_SCANOUT.load(Ordering::Acquire) {
        return true;
    }
    if crate::drivers::virtio_gpu::presente(x, y, largeur, hauteur) {
        return true;
    }
    if !crate::drivers::virtio_gpu::actif() {
        // Abandon : le peripherique ne repond plus. Le bureau continue de
        // composer, plus rien n'est presente -- et le journal l'a dit.
        VIRTIO_SCANOUT.store(false, Ordering::Release);
        quitte_memoire_scanout();
        reprend_gop_apres_virtio();
    }
    false
}

/// Restaure le mode texte 80x25 (mode 03h) pour rendre la main au shell, apres
/// avoir desactive BGA et recharge la police texte (detruite par le graphique).
pub fn leave() {
    if firmware_backend_installed() {
        if VIRTIO_SCANOUT.swap(false, Ordering::AcqRel) {
            crate::drivers::virtio_gpu::desactive_scanout();
            crate::drivers::gpu::deactivate();
            LFB_PHYS.store(0, Ordering::Release);
        }
        unsafe {
            BACK = None;
            LFB = core::ptr::null_mut();
            HD_ACTIVE.store(false, Ordering::Release);
            USERLAND_OWNS_DISPLAY.store(false, Ordering::Release);
        }
        FIRMWARE_PRESENT_OK.store(0, Ordering::Release);
        return;
    }

    dispi_write(DISPI_INDEX_ENABLE, DISPI_DISABLED);
    const CRTC_03H: [u8; 25] = [
        0x5F, 0x4F, 0x50, 0x82, 0x55, 0x81, 0xBF, 0x1F, 0x00, 0x4F, 0x0D, 0x0E, 0x00,
        0x00, 0x00, 0x00, 0x9C, 0x0E, 0x8F, 0x28, 0x1F, 0x96, 0xB9, 0xA3, 0xFF,
    ];
    const GC_03H: [u8; 9] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x0E, 0x00, 0xFF];
    const AC_03H: [u8; 21] = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x14, 0x07, 0x38, 0x39, 0x3A, 0x3B, 0x3C,
        0x3D, 0x3E, 0x3F, 0x0C, 0x00, 0x0F, 0x08, 0x00,
    ];
    unsafe {
        outb(0x3C2, 0x67);
        write_regs_text(&CRTC_03H, &GC_03H, &AC_03H);
        load_text_font();
        BACK = None;
        LFB = core::ptr::null_mut();
        HD_ACTIVE.store(false, Ordering::Release);
        USERLAND_OWNS_DISPLAY.store(false, Ordering::Release);
    }
    crate::drivers::gpu::deactivate();
    crate::serial_println!("[gfx] retour mode texte");
}

// BOUCHAUD_BANC_PRESENTATION_V1
//
// BGA CONTRE VIRTIO-GPU 2D, SUR LA MEME CHARGE.
//
// Le bureau au repos ne presente presque rien (l'horloge, une fois par
// seconde) : comparer les deux ecrans sur lui, c'est comparer deux silences.
// Ce banc presente la MEME suite de trames sur l'ecran actif, par categorie,
// et chronometre chaque `present_rect` -- copie vers l'ecran, plus, sous
// virtio-gpu, `TRANSFER_TO_HOST_2D` + `RESOURCE_FLUSH` et leurs reponses.
// Le dessin dans le tampon arriere n'est PAS compte : il est le meme pour
// les deux ecrans.
//
// Ce que le banc ne mesure pas : quand l'hote AFFICHE la trame. Sous BGA,
// rien ne le dit a l'invite (la VRAM est relue par l'affichage QEMU a son
// rythme) ; sous virtio-gpu, la reponse au FLUSH dit que l'hote a mis a jour
// sa surface -- c'est la seule latence de trame observable, et elle est
// incluse dans le cout mesure.

/// Une categorie : nom, rectangle, nombre de presentations.
const BANC_CATEGORIES: [(&str, usize, usize, usize, usize, usize); 3] = [
    ("plein", 0, 0, WIDTH, HEIGHT, 40),
    ("bande", 0, 0, WIDTH, 30, 200),
    ("tuile", 600, 300, 64, 64, 400),
];

/// `banc-present` : entre en mode graphique, presente, mesure, ressort.
///
/// `banc-present` mesure depuis le contexte d'amorcage (ou l'attente d'une
/// reponse ne peut que tourner) ; `banc-present tache` depuis une tache
/// noyau epinglee au coeur zero, comme le bureau (`run_noyau`) -- le seul
/// contexte ou l'attente peut ceder ou dormir (BOUCHAUD_VIRTIO_GPU_IRQ_V1).
pub fn banc_presentation(en_tache: bool) {
    enter();
    if !is_active() {
        crate::serial_println!("[BANC-PRESENT] ECHEC raison=aucun-ecran-actif");
        return;
    }
    reset_clip();
    if en_tache {
        let code = crate::kernel::task::run_noyau(fil_banc_presentation, "banc-present");
        if code != 0 {
            crate::serial_println!("[BANC-PRESENT] ECHEC raison=tache-du-banc code={}", code);
        }
    } else {
        mesure_categories("amorcage");
    }
    leave();
}

// BOUCHAUD_VIRTIO_GPU_TRAME_V1 (P10+.3b) : une trame de bureau typique --
// barre du haut et horloge, barre des taches, deux tuiles voisines, curseur,
// titre et corps d'une fenetre -- presentee 100 fois, chronometree de
// `debut_trame` a la fin de sa soumission.
const BANC_TRAME_REGIONS: [(usize, usize, usize, usize); 8] = [
    (0, 0, WIDTH, 30),
    (1180, 5, 90, 20),
    (0, HEIGHT - 30, WIDTH, 30),
    (100, 100, 64, 64),
    (164, 100, 64, 64),
    (640, 360, 16, 16),
    (300, 200, 400, 24),
    (300, 224, 400, 200),
];
const BANC_TRAME_N: usize = 100;

/// `banc-trame` : entre en mode graphique, mesure depuis une tache noyau
/// (contexte du bureau), ressort.
pub fn banc_trame() {
    enter();
    if !is_active() {
        crate::serial_println!("[BANC-TRAME] ECHEC raison=aucun-ecran-actif");
        return;
    }
    reset_clip();
    let code = crate::kernel::task::run_noyau(fil_banc_trame, "banc-trame");
    if code != 0 {
        crate::serial_println!("[BANC-TRAME] ECHEC raison=tache-du-banc code={}", code);
    }
    leave();
}

fn fil_banc_trame() -> ! {
    let ecran = if VIRTIO_SCANOUT.load(Ordering::Acquire) { "virtio-gpu-2d" } else { "autre" };
    let trame = if TRAME_VOULUE.load(Ordering::Acquire) { "on" } else { "off" };
    let (ok0, echecs0, pixels0, _) = crate::drivers::virtio_gpu::compteurs();
    let (_, commandes0) = crate::drivers::virtio_gpu::compteurs_trame();
    let mut durees: alloc::vec::Vec<u64> = alloc::vec::Vec::with_capacity(BANC_TRAME_N);
    for i in 0..BANC_TRAME_N {
        let debut = crate::kernel::timer::monotonic_ns();
        debut_trame();
        for (x, y, l, h) in BANC_TRAME_REGIONS {
            fill_rect(x, y, l, h, (i % 15 + 1) as u8);
            present_rect(x, y, l, h);
        }
        fin_trame();
        durees.push(crate::kernel::timer::monotonic_ns().saturating_sub(debut));
    }
    let (ok1, echecs1, pixels1, _) = crate::drivers::virtio_gpu::compteurs();
    let (_, commandes1) = crate::drivers::virtio_gpu::compteurs_trame();
    durees.sort_unstable();
    let n = durees.len();
    let centile = |c: usize| durees[(n * c / 100).min(n - 1)] / 1000;
    // Hors trame, chaque presentation reussie a coute deux commandes.
    let presentations = ok1.saturating_sub(ok0);
    let commandes = if trame == "on" { commandes1.saturating_sub(commandes0) } else { presentations * 2 };
    crate::serial_println!(
        "[BANC-TRAME] ecran={} trame={} n={} regions={} p50_us={} p95_us={} p99_us={} max_us={} commandes={} \
         commandes_par_trame_x10={} presentations_ok={} echecs={} pixels={} actif={}",
        ecran, trame, n, BANC_TRAME_REGIONS.len(), centile(50), centile(95), centile(99), durees[n - 1] / 1000,
        commandes, commandes * 10 / n as u64, presentations, echecs1.saturating_sub(echecs0),
        pixels1.saturating_sub(pixels0), crate::drivers::virtio_gpu::actif() as u8,
    );
    crate::kernel::task::exit_current(0)
}

fn fil_banc_presentation() -> ! {
    mesure_categories("tache");
    crate::kernel::task::exit_current(0)
}

fn mesure_categories(contexte: &str) {
    let ecran = if firmware_backend_installed() {
        "gop"
    } else if VIRTIO_SCANOUT.load(Ordering::Acquire) {
        "virtio-gpu-2d"
    } else {
        "bga"
    };
    // Ce que l'attente d'une reponse fera ICI (meme decision que le pilote).
    let c0 = crate::drivers::virtio_gpu::compteurs_irq();
    let attente = if ecran != "virtio-gpu-2d" {
        "-"
    } else if crate::drivers::virtio_gpu_irq::strategie(
        crate::kernel::scheduler::preempt::cession_volontaire_sure(),
        c0.armee,
        c0.voulue,
    ) == crate::drivers::virtio_gpu_irq::Strategie::Dort
    {
        "irq"
    } else {
        "scrute"
    };
    let (ok0, echecs0, _, _) = crate::drivers::virtio_gpu::compteurs();
    let tampon = if TAMPON_DIRECT.load(Ordering::Acquire) { "direct" } else { "copie" };
    for (nom, x, y, l, h, n) in BANC_CATEGORIES {
        let (_, _, copies0, directs0, acces0) = compteurs_tampon();
        let mut durees: alloc::vec::Vec<u64> = alloc::vec::Vec::with_capacity(n);
        let avant = crate::drivers::virtio_gpu::compteurs_irq();
        // BOUCHAUD_VIRTIO_GPU_IRQ_V1 : ce que l'attente coute au coeur ou
        // tourne le banc -- la part de temps ou il est reste INACTIF.
        let coeur = crate::arch::x86_64::usermode::cpu_index();
        let (inactif0, horloge0) = (crate::arch::x86_64::cpu::idle_ns(coeur), crate::kernel::timer::monotonic_ns());
        for i in 0..n {
            // Une couleur differente a chaque trame : chaque presentation
            // transporte des pixels qui ont change.
            fill_rect(x, y, l, h, (i % 15 + 1) as u8);
            let debut = crate::kernel::timer::monotonic_ns();
            present_rect(x, y, l, h);
            durees.push(crate::kernel::timer::monotonic_ns().saturating_sub(debut));
        }
        let apres = crate::drivers::virtio_gpu::compteurs_irq();
        let inactif = crate::arch::x86_64::cpu::idle_ns(coeur).saturating_sub(inactif0);
        let horloge = crate::kernel::timer::monotonic_ns().saturating_sub(horloge0).max(1);
        durees.sort_unstable();
        let total: u64 = durees.iter().sum();
        let moyen = total / n as u64;
        let centile = |c: usize| durees[(n * c / 100).min(n - 1)];
        let pixels = (l * h * n) as u64;
        crate::serial_println!(
            "[BANC-PRESENT] ecran={} categorie={} rect={}x{} n={} moyen_us={} p50_us={} p95_us={} max_us={} mpix_s={} \
             contexte={} attente={} cessions={} sommeils={} irq={} irq_sans_progres={} vus_par_relecture={} echues={} \
             coeur={} inactif_pour_mille={} tampon={} octets_copies={} octets_directs={} acces_en_transfert={}",
            ecran, nom, l, h, n,
            moyen / 1000, centile(50) / 1000, centile(95) / 1000, durees[n - 1] / 1000,
            if total == 0 { 0 } else { pixels.saturating_mul(1000) / total },
            contexte, attente,
            apres.cessions - avant.cessions,
            apres.sommeils - avant.sommeils,
            apres.irq - avant.irq,
            apres.irq_sans_progres - avant.irq_sans_progres,
            apres.vus_par_relecture - avant.vus_par_relecture,
            apres.echues - avant.echues,
            coeur,
            inactif.saturating_mul(1000) / horloge,
            tampon,
            compteurs_tampon().2 - copies0,
            compteurs_tampon().3 - directs0,
            compteurs_tampon().4 - acces0,
        );
    }
    let (ok1, echecs1, _, _) = crate::drivers::virtio_gpu::compteurs();
    crate::serial_println!(
        "[BANC-PRESENT] ecran={} fin presentations_virtio_ok={} echecs_virtio={} actif={} contexte={} attente={}",
        ecran,
        ok1.saturating_sub(ok0),
        echecs1.saturating_sub(echecs0),
        is_active() as u8,
        contexte,
        attente,
    );
}

fn reverse_bits(mut b: u8) -> u8 {
    let mut r = 0u8;
    for _ in 0..8 {
        r = (r << 1) | (b & 1);
        b >>= 1;
    }
    r
}

/// Recharge une police 8x16 dans le plan 2 (generateur de caracteres texte).
unsafe fn load_text_font() {
    outb(0x3C4, 0x00); outb(0x3C5, 0x01);
    outb(0x3C4, 0x02); outb(0x3C5, 0x04);
    outb(0x3C4, 0x04); outb(0x3C5, 0x07);
    outb(0x3C4, 0x00); outb(0x3C5, 0x03);
    outb(0x3CE, 0x04); outb(0x3CF, 0x02);
    outb(0x3CE, 0x05); outb(0x3CF, 0x00);
    outb(0x3CE, 0x06); outb(0x3CF, 0x00);

    let base = 0xA0000 as *mut u8;
    for c in 0u16..256 {
        let glyph = font::glyph(c as u8);
        for r in 0..16usize {
            let src = glyph[r / 2];
            let byte = reverse_bits(src);
            core::ptr::write_volatile(base.add((c as usize) * 32 + r), byte);
        }
    }

    outb(0x3C4, 0x00); outb(0x3C5, 0x01);
    outb(0x3C4, 0x02); outb(0x3C5, 0x03);
    outb(0x3C4, 0x04); outb(0x3C5, 0x03);
    outb(0x3C4, 0x00); outb(0x3C5, 0x03);
    outb(0x3CE, 0x04); outb(0x3CF, 0x00);
    outb(0x3CE, 0x05); outb(0x3CF, 0x10);
    outb(0x3CE, 0x06); outb(0x3CF, 0x0E);
}

unsafe fn write_regs_text(crtc: &[u8; 25], gc: &[u8; 9], ac: &[u8; 21]) {
    const SEQ_T: [u8; 5] = [0x03, 0x00, 0x03, 0x00, 0x02];
    for (i, &v) in SEQ_T.iter().enumerate() {
        outb(0x3C4, i as u8);
        outb(0x3C5, v);
    }
    outb(0x3D4, 0x11);
    outb(0x3D5, inb(0x3D5) & !0x80);
    for (i, &v) in crtc.iter().enumerate() {
        outb(0x3D4, i as u8);
        outb(0x3D5, v);
    }
    for (i, &v) in gc.iter().enumerate() {
        outb(0x3CE, i as u8);
        outb(0x3CF, v);
    }
    for (i, &v) in ac.iter().enumerate() {
        let _ = inb(0x3DA);
        outb(0x3C0, i as u8);
        outb(0x3C0, v);
    }
    let _ = inb(0x3DA);
    outb(0x3C0, 0x20);
}

// --- Dessin sur le double-buffer (32 bits) ----------------------------------

/// Le tampon du bureau, en lecture, pour le flux distant. Le bureau peut y
/// ecrire en meme temps : `Vue::encode` lit entre deux trames et verifie.
pub fn tampon_bureau() -> &'static [u32] {
    back()
}

fn back() -> &'static mut [u32] {
    if TAMPON_DIRECT.load(Ordering::Acquire) {
        if !crate::drivers::virtio_gpu::tampon_ecrivable() {
            ACCES_EN_TRANSFERT.fetch_add(1, Ordering::Relaxed);
        }
        let lfb = unsafe { LFB };
        if lfb.is_null() {
            return &mut [];
        }
        // La memoire DMA du scanout couvre `width() x height()` pixels
        // (`active_scanout` l'a allouee pour cette geometrie).
        return unsafe { core::slice::from_raw_parts_mut(lfb, width() * height()) };
    }
    unsafe {
        BACK.as_mut()
            .and_then(|v| v.get_mut(DECALAGE_BACK..))
            .unwrap_or(&mut [])
    }
}

/// `gpu-tampon direct|copie` : la politique, prise au prochain `enter()`.
/// Rend la precedente.
pub fn veut_tampon_direct(oui: bool) -> bool {
    TAMPON_DIRECT_VOULU.swap(oui, Ordering::AcqRel)
}

/// `(voulu, actif, octets copies, octets presentes sans copie, acces pendant
/// un transfert)`.
pub fn compteurs_tampon() -> (bool, bool, u64, u64, u64) {
    (
        TAMPON_DIRECT_VOULU.load(Ordering::Acquire),
        TAMPON_DIRECT.load(Ordering::Acquire),
        OCTETS_COPIES.load(Ordering::Relaxed),
        OCTETS_DIRECTS.load(Ordering::Relaxed),
        ACCES_EN_TRANSFERT.load(Ordering::Relaxed),
    )
}

/// Le scanout virtio est abandonne : sa memoire peut encore etre lue par
/// l'hote (transfert sans reponse) et ne doit plus etre ecrite. En
/// composition directe, le bureau repart sur un tampon arriere -- l'image
/// courante y est recopiee (lire la memoire est sans danger).
fn quitte_memoire_scanout() {
    unsafe {
        if TAMPON_DIRECT.swap(false, Ordering::AcqRel) && !LFB.is_null() {
            let n = width() * height();
            let mut v = tampon_arriere(n);
            core::ptr::copy_nonoverlapping(LFB, v.as_mut_ptr().add(DECALAGE_BACK), n);
            BACK = Some(v);
        }
        LFB = core::ptr::null_mut();
    }
}

fn reprend_gop_apres_virtio() {
    if firmware_backend_installed() {
        LFB_PHYS.store(0, Ordering::Release);
        crate::drivers::gpu::deactivate();
        crate::serial_println!("[gfx] UEFI scanout=gop raison=perte-virtio");
        present_firmware_full();
    }
}

pub fn clear(color: u8) {
    let c = rgb(color);
    for p in back().iter_mut() { *p = c; }
}

/// Voie palette 16 couleurs : console de demarrage et affichage de secours.
///
/// Volontairement HORS de la decoupe (`BOUCHAUD_GUI_CLIP_V1`). C'est par ici
/// que passe ce qui doit s'afficher quand plus rien d'autre ne marche -- une
/// panique, un message de demarrage. Le decouper reviendrait a pouvoir masquer
/// exactement le message qu'on a besoin de lire.
#[inline]
pub fn pixel(x: usize, y: usize, color: u8) {
    if x < width() && y < height() {
        back()[y * width() + x] = rgb(color);
    }
}

pub fn fill_rect(x: usize, y: usize, w: usize, h: usize, color: u8) {
    let c = rgb(color);
    let buf = back();
    if buf.is_empty() { return; }
    let x1 = (x + w).min(width());
    let y1 = (y + h).min(height());
    let mut yy = y;
    while yy < y1 {
        let row = yy * width();
        let mut xx = x;
        while xx < x1 { buf[row + xx] = c; xx += 1; }
        yy += 1;
    }
}

pub fn rect(x: usize, y: usize, w: usize, h: usize, color: u8) {
    if w == 0 || h == 0 { return; }
    fill_rect(x, y, w, 1, color);
    fill_rect(x, y + h - 1, w, 1, color);
    fill_rect(x, y, 1, h, color);
    fill_rect(x + w - 1, y, 1, h, color);
}

/// Copie le double-buffer vers le framebuffer lineaire (sans effet si BGA off).
pub fn present() {
    if userland_owns_display() { return; }
    crate::net::diag_distant::VUE.presente(0, 0, width(), height());
    if firmware_backend_installed() && !VIRTIO_SCANOUT.load(Ordering::Acquire) {
        present_firmware_full();
        return;
    }
    let buf = back();
    if buf.is_empty() { return; }
    let lfb = unsafe { LFB };
    if lfb.is_null() { return; }
    if loupe::active() { return present_rect(0, 0, width(), height()); }
    let octets = (width() * height() * core::mem::size_of::<u32>()) as u64;
    if TAMPON_DIRECT.load(Ordering::Acquire) {
        // BOUCHAUD_VIRTIO_GPU_TAMPONS_V1 : le bureau a compose dans la
        // memoire du scanout ; aucune copie.
        OCTETS_DIRECTS.fetch_add(octets, Ordering::Relaxed);
    } else {
        unsafe {
            core::ptr::copy_nonoverlapping(buf.as_ptr(), lfb, width() * height());
        }
        OCTETS_COPIES.fetch_add(octets, Ordering::Relaxed);
    }
    presente_virtio(0, 0, width(), height());
    crate::drivers::gpu::note_present(width() * height() * core::mem::size_of::<u32>());
}

/// Copie uniquement une region du double-buffer vers le scanout lineaire.
///
/// BGA n'offre pas de commande de damage: la bonne primitive est donc un
/// memcpy par ligne. Les coordonnees sont rognees avant toute arithmetique afin
/// qu'un rectangle client hostile ne puisse sortir du framebuffer.
// BOUCHAUD_GFX_PRESENT_TRACE_V1
//
// POURQUOI CETTE FONCTION EST INSTRUMENTEE
// ----------------------------------------
// `present_rect` a cinq sorties anticipees et aucune ne dit rien. Le
// compositeur, lui, compte sa presentation AVANT d'appeler. Les compteurs
// `presents`, `presented_pixels` et `frames_composed` peuvent donc monter
// regulierement pendant qu'AUCUN pixel n'atteint le framebuffer lineaire :
//
//   * l'affichage a ete remis a un programme ring 3 et ne revient pas ;
//   * le backbuffer n'est pas alloue ;
//   * le LFB n'est pas mappe ;
//   * le rectangle est vide une fois ramene a l'ecran.
//
// C'est exactement la forme d'un bureau « vivant mais fige » : le noyau tourne,
// la boucle tourne, les trames se composent, et l'ecran ne change pas. Sans ces
// compteurs, rien dans la trace ne permet de distinguer ce cas d'un compositeur
// qui ne compose plus.
//
// `lfb_present_generation` ne monte que si des pixels ont ete ECRITS dans le
// LFB. C'est le dernier maillon de la chaine, et le seul qui prouve l'affichage.

static PRESENTS_DEMANDES: AtomicU64 = AtomicU64::new(0);
static PRESENTS_COPIES: AtomicU64 = AtomicU64::new(0);
static PIXELS_COPIES_LFB: AtomicU64 = AtomicU64::new(0);
static REFUS_USERLAND: AtomicU64 = AtomicU64::new(0);
static REFUS_TAMPON: AtomicU64 = AtomicU64::new(0);
static REFUS_LFB: AtomicU64 = AtomicU64::new(0);
static REFUS_RECT_VIDE: AtomicU64 = AtomicU64::new(0);
static DERNIER_PRESENT_NS: AtomicU64 = AtomicU64::new(0);
/// Dernier rectangle reellement copie, empaquete `x | y << 16 | w << 32 | h << 48`.
static DERNIER_PRESENT_RECT: AtomicU64 = AtomicU64::new(0);

fn empaquete_rect(x: usize, y: usize, largeur: usize, hauteur: usize) -> u64 {
    ((x as u64) & 0xffff)
        | (((y as u64) & 0xffff) << 16)
        | (((largeur as u64) & 0xffff) << 32)
        | (((hauteur as u64) & 0xffff) << 48)
}

/// `(x, y, largeur, hauteur)` du dernier rectangle copie dans le LFB.
pub fn dernier_present_rect() -> (usize, usize, usize, usize) {
    let brut = DERNIER_PRESENT_RECT.load(Ordering::Relaxed);
    (
        (brut & 0xffff) as usize,
        ((brut >> 16) & 0xffff) as usize,
        ((brut >> 32) & 0xffff) as usize,
        ((brut >> 48) & 0xffff) as usize,
    )
}

/// Trace du dernier maillon : `(demandes, copies, pixels_copies, refus_userland,
/// refus_tampon, refus_lfb, refus_rect_vide, dernier_present_ns)`.
pub fn trace_present() -> (u64, u64, u64, u64, u64, u64, u64, u64) {
    (
        PRESENTS_DEMANDES.load(Ordering::Relaxed),
        PRESENTS_COPIES.load(Ordering::Relaxed),
        PIXELS_COPIES_LFB.load(Ordering::Relaxed),
        REFUS_USERLAND.load(Ordering::Relaxed),
        REFUS_TAMPON.load(Ordering::Relaxed),
        REFUS_LFB.load(Ordering::Relaxed),
        REFUS_RECT_VIDE.load(Ordering::Relaxed),
        DERNIER_PRESENT_NS.load(Ordering::Relaxed),
    )
}

/// Nombre de presentations qui ont reellement ecrit dans le LFB.
///
/// Le seul compteur qui prouve que l'ecran a change.
pub fn lfb_present_generation() -> u64 {
    PRESENTS_COPIES.load(Ordering::Relaxed)
}

pub fn present_rect(x: usize, y: usize, rect_width: usize, rect_height: usize) {
    let _ = presente_rect_juge(x, y, rect_width, rect_height, true);
}

/// BOUCHAUD_COMPOSITORD_PRESENTATION_V1 (revue de la PR #286) : presente le
/// rectangle IMMEDIATEMENT (jamais differe a la fin d'une trame) et dit
/// pourquoi il ne l'a pas ete. Le firmware est refuse : son framebuffer
/// n'est pas relu par `pixel_affiche`.
pub fn present_rect_verifie(x: usize, y: usize, l: usize, h: usize) -> Result<(), &'static str> {
    if firmware_backend_installed() {
        return Err("firmware");
    }
    presente_rect_juge(x, y, l, h, false)
}

/// Le pixel (x,y) tel qu'il est dans le tampon AFFICHE (LFB : BGA, ou memoire
/// du scanout virtio transferee a l'hote), pas dans le tampon arriere.
pub fn pixel_affiche(x: usize, y: usize) -> Option<u32> {
    if x >= width() || y >= height() || firmware_backend_installed() {
        return None;
    }
    let lfb = unsafe { LFB };
    if lfb.is_null() {
        return None;
    }
    Some(unsafe { core::ptr::read_volatile(lfb.add(y * width() + x)) } & 0x00ff_ffff)
}

/// La ligne `[x, x + dst.len())` de `y`, telle qu'elle est dans le tampon
/// AFFICHE -- `pixel_affiche` par ligne : les memes lectures volatiles, mais
/// les bornes, le backend et le LFB ne sont juges qu'une fois par ligne et non
/// une fois par pixel. Faux si la ligne sort de l'ecran ou n'est pas relisible.
pub fn ligne_affichee(x: usize, y: usize, dst: &mut [u32]) -> bool {
    let (l, h) = (width(), height());
    if y >= h || x >= l || dst.len() > l - x || firmware_backend_installed() {
        return false;
    }
    let lfb = unsafe { LFB };
    if lfb.is_null() {
        return false;
    }
    let debut = y * l + x;
    for (i, px) in dst.iter_mut().enumerate() {
        *px = unsafe { core::ptr::read_volatile(lfb.add(debut + i)) } & 0x00ff_ffff;
    }
    true
}

fn presente_rect_juge(x: usize, y: usize, rect_width: usize, rect_height: usize, differable: bool)
    -> Result<(), &'static str> {
    PRESENTS_DEMANDES.fetch_add(1, Ordering::Relaxed);
    if !userland_owns_display() && crate::net::diag_distant::VUE.active() {
        let t = crate::kernel::timer::monotonic_ns();
        crate::net::diag_distant::VUE.presente(x, y, rect_width, rect_height);
        NS_VUE.fetch_add(crate::kernel::timer::monotonic_ns().saturating_sub(t), Ordering::Relaxed);
    }
    // Sous la loupe, tout point du bureau peut etre partout a l'ecran.
    let (x, y, rect_width, rect_height) = if loupe::active() { (0, 0, width(), height()) } else { (x, y, rect_width, rect_height) };
    if firmware_backend_installed() && !VIRTIO_SCANOUT.load(Ordering::Acquire) {
        present_firmware_rect(x, y, rect_width, rect_height);
        return Ok(());
    }
    if userland_owns_display() {
        REFUS_USERLAND.fetch_add(1, Ordering::Relaxed);
        return Err("userland");
    }
    let debut_copie = crate::kernel::timer::monotonic_ns();
    let buf = back();
    if buf.is_empty() {
        REFUS_TAMPON.fetch_add(1, Ordering::Relaxed);
        return Err("tampon");
    }
    let lfb = unsafe { LFB };
    if lfb.is_null() {
        REFUS_LFB.fetch_add(1, Ordering::Relaxed);
        return Err("lfb");
    }
    let x1 = x.saturating_add(rect_width).min(width());
    let y1 = y.saturating_add(rect_height).min(height());
    if x >= x1 || y >= y1 {
        REFUS_RECT_VIDE.fetch_add(1, Ordering::Relaxed);
        return Err("rect-vide");
    }
    let count = x1 - x;
    // BOUCHAUD_GFX_PRESENT_BLOC_V1
    //
    // Un rectangle qui prend toute la largeur est CONTIGU des deux cotes : ses
    // lignes se suivent dans le tampon comme dans le framebuffer. Une seule
    // copie suffit alors, au lieu d'une par ligne.
    //
    // Ce n'est pas un cas rare : le compositeur presente la barre du haut a
    // chaque seconde -- `last_present_rect=0,0,1280,30` --, la barre des taches
    // a chaque changement de fenetre, et l'ecran entier a chaque apparition.
    // Trente appels deviennent un, sept cent vingt deviennent un.
    let octets = (count * (y1 - y) * core::mem::size_of::<u32>()) as u64;
    if TAMPON_DIRECT.load(Ordering::Acquire) {
        // BOUCHAUD_VIRTIO_GPU_TAMPONS_V1 : le rectangle est deja dans la
        // memoire du scanout (memoire ordinaire, coherente pour le DMA) :
        // aucune copie, seul le transfert part.
        OCTETS_DIRECTS.fetch_add(octets, Ordering::Relaxed);
    // SAFETY : le LFB a la largeur et la hauteur de l'ecran.
    } else if ecrit_loupe(|row, ligne| unsafe {
        core::ptr::copy_nonoverlapping(ligne.as_ptr(), lfb.add(row * ligne.len()), ligne.len());
    }) {
    } else if count == width() {
        let offset = y * width();
        unsafe {
            core::ptr::copy_nonoverlapping(
                buf.as_ptr().add(offset), lfb.add(offset), count * (y1 - y));
        }
    } else {
        for row in y..y1 {
            let offset = row * width() + x;
            unsafe {
                core::ptr::copy_nonoverlapping(buf.as_ptr().add(offset), lfb.add(offset), count);
            }
        }
    }
    if !TAMPON_DIRECT.load(Ordering::Acquire) {
        OCTETS_COPIES.fetch_add(octets, Ordering::Relaxed);
    }
    // LA BARRIERE, SANS LAQUELLE L'ECRITURE COMBINEE SE RETOURNE CONTRE NOUS.
    //
    // En ecriture combinee, les ecritures restent dans les tampons du
    // processeur et partent groupees, quand il le decide. C'est precisement ce
    // qui fait passer une trame plein ecran de soixante-quinze millisecondes a
    // quelques-unes -- et c'est aussi ce qui rend une trame invisible tant que
    // les tampons n'ont pas ete vides.
    //
    // `sfence` les vide. Il coute quelques dizaines de cycles, une fois par
    // presentation, contre huit megaoctets qu'il rend visibles.
    core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
    unsafe { core::arch::asm!("sfence", options(nomem, nostack, preserves_flags)) };
    if !(differable && differe_dans_la_trame(x, y, count, y1 - y))
        && !presente_virtio(x, y, count, y1 - y)
    {
        return Err("virtio");
    }

    NANOS_DANS_PRESENT.fetch_add(
        crate::kernel::timer::monotonic_ns().saturating_sub(debut_copie),
        Ordering::Relaxed,
    );
    // Ici, et seulement ici, des pixels ont atteint l'ecran.
    PRESENTS_COPIES.fetch_add(1, Ordering::Relaxed);
    PIXELS_COPIES_LFB.fetch_add((count * (y1 - y)) as u64, Ordering::Relaxed);
    DERNIER_PRESENT_RECT.store(empaquete_rect(x, y, count, y1 - y), Ordering::Relaxed);
    DERNIER_PRESENT_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Relaxed);
    crate::drivers::gpu::note_present(count * (y1 - y) * core::mem::size_of::<u32>());
    Ok(())
}

// --- Texte bitmap 8×8 (zéro allocation, zéro tas) ---------------------------

fn draw_char_bmp(x: usize, y: usize, c: u8, color: u8) {
    let glyph = font::glyph(c);
    for (row, bits) in glyph.iter().enumerate() {
        for col in 0..8 {
            if bits & (1 << col) != 0 { pixel(x + col, y + row, color); }
        }
    }
}

/// Dessine `s` en police bitmap 8×8, couleur de palette (zéro alloc).
pub fn draw_text(x: usize, y: usize, s: &str, color: u8) {
    for (i, ch) in s.chars().enumerate() {
        draw_char_bmp(x + i * 8, y, ch as u8, color);
    }
}

/// Police bitmap agrandie `scale` fois, couleur de palette.
pub fn draw_text_scaled(x: usize, y: usize, s: &str, color: u8, scale: usize) {
    let sc = scale.max(1);
    let fg = rgb(color);
    for (i, ch) in s.chars().enumerate() {
        let glyph = font::glyph(ch as u8);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..8usize {
                if bits & (1 << col) != 0 {
                    for dy in 0..sc { for dx in 0..sc {
                        pixel_rgb(x + i*8*sc + col*sc + dx, y + row*sc + dy, fg);
                    }}
                }
            }
        }
    }
}

/// Police bitmap `scale` fois, couleur RGB 24 bits directe.
pub fn draw_text_rgb(x: usize, y: usize, s: &str, rgb_color: u32, scale: usize) {
    let sc = scale.max(1);
    for (i, ch) in s.chars().enumerate() {
        let glyph = font::glyph(ch as u8);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..8usize {
                if bits & (1 << col) != 0 {
                    for dy in 0..sc { for dx in 0..sc {
                        pixel_rgb(x + i*8*sc + col*sc + dx, y + row*sc + dy, rgb_color);
                    }}
                }
            }
        }
    }
}

/// Dessine `s` en mode **proportionnel** via le rasterizer TTF from-scratch
/// (Selawik, repli DejaVu Sans, antialiasé). Repli bitmap si indisponible.
/// Retourne la position X finale.
pub fn draw_text_prop(x: usize, y: usize, s: &str, rgb_color: u32, px: f32, bold: bool) -> usize {
    use crate::gui::font as ftf;
    // Les polices sont embarquees et possedent deux rasteriseurs
    // anticreneles. Ne jamais substituer silencieusement la police bitmap :
    // un echec total doit rester visible dans les diagnostics, pas degrader
    // l'interface en glyphes 8x8.
    let _ = ftf::draw_text(x as i32, y as i32, s, rgb_color, px as i32, bold);
    x + ftf::text_width(s, px as i32, bold) as usize
}

/// Largeur en pixels d'une chaîne proportionnelle (sans dessin).
pub fn text_width(s: &str, px: f32, bold: bool) -> usize {
    crate::gui::font::text_width(s, px as i32, bold) as usize
}

pub mod font;
pub mod pixels;

/// Les boucles de pixels peuvent-elles employer AVX2 ? (`atelier::fond::avx2`)
pub fn regle_avx2(oui: bool) { pixels::AVX2.store(oui, Ordering::Relaxed); }

/// Remplit une ligne du tampon (BOUCHAUD_GFX_REMPLISSAGE_STOS_V1).
///
/// Au-dela de quelques pixels, `rep stosq` ecrit le motif `rgb:rgb` par mots
/// de 64 bits : deux pixels par iteration sous QEMU TCG, des lignes de cache
/// entieres sur le materiel. En dessous, son cout de demarrage domine et la
/// boucle ordinaire reste meilleure. Voir `pixels.rs`.
#[inline]
fn remplit(ligne: &mut [u32], rgb: u32) {
    const SEUIL_STOS: usize = 16;
    let n = ligne.len();
    if n < SEUIL_STOS {
        ligne.fill(rgb);
        return;
    }
    let mut debut = 0usize;
    if (ligne.as_ptr() as usize) & 7 != 0 {
        ligne[0] = rgb;
        debut = 1;
    }
    let paires = (n - debut) / 2;
    let motif = ((rgb as u64) << 32) | rgb as u64;
    // SAFETY : `debut + 2 * paires <= n` ; la destination est alignee sur 8
    // et entierement dans `ligne`. L'ABI garantit DF = 0 a l'entree d'un bloc
    // `asm!` : `rep stosq` avance.
    unsafe {
        core::arch::asm!("rep stosq",
            inout("rcx") paires => _,
            inout("rdi") ligne.as_mut_ptr().add(debut) => _,
            in("rax") motif,
            options(nostack, preserves_flags));
    }
    if debut + 2 * paires < n {
        ligne[n - 1] = rgb;
    }
}

// --- Primitives truecolor (RGB direct, 0x00RRGGBB) --------------------------
// Utilisees par le moteur de rendu web (couleurs CSS + images) ; le framebuffer
// est deja 32 bits, donc on ecrit la valeur RGB telle quelle.

// BOUCHAUD_GUI_CLIP_V1
//
// Rectangle de decoupe du backbuffer.
//
// # Le probleme qu'il resout
//
// Le compositeur bornait deja la COPIE finale vers l'ecran (`present_rect`),
// mais pas le DESSIN. `draw_wallpaper` repeignait un degrade plein ecran ligne
// par ligne a chaque trame -- 921 600 ecritures a 1280x720 -- meme quand seul
// un curseur de 14x22 avait bouge. Les icones, la barre, les cadres et tout le
// texte suivaient.
//
// Plutot qu'un parametre de region a chaque widget -- « une foret de conditions
// specifiques » -- la decoupe vit au seul endroit par ou passent tous les
// pixels : les quatre ecrivains ci-dessous. Aucun widget ne change, et aucun ne
// peut l'oublier.
//
// # Pourquoi c'est sur
//
// Le backbuffer persiste d'une trame a l'autre. Ne pas dessiner hors de la
// decoupe n'est donc correct que si l'on ne PRESENTE jamais hors d'elle. Le
// compositeur pose la decoupe egale au rectangle qu'il va presenter, ce qui
// tient l'invariant par construction : ce qui n'est pas dessine n'est pas
// copie, et ce qui est copie vient d'etre dessine.
static CLIP_X0: AtomicUsize = AtomicUsize::new(0);
static CLIP_Y0: AtomicUsize = AtomicUsize::new(0);
static CLIP_X1: AtomicUsize = AtomicUsize::new(0);
static CLIP_Y1: AtomicUsize = AtomicUsize::new(0);
static PIXELS_DESSINES: AtomicU64 = AtomicU64::new(0);

// BOUCHAUD_GFX_TEXTE_SEGMENT_V1
//
// Pixels de TEXTE melanges dans le backbuffer. Comptes a part, et non ajoutes
// a `PIXELS_DESSINES`, pour que les releves d'avant et d'apres restent
// comparables : le texte n'a jamais ete compte, il l'est desormais, et
// confondre les deux ferait passer une mesure nouvelle pour une regression.
//
// C'est la mesure qui manquait. Le rendu du texte etait le seul chemin de
// dessin invisible aux metriques, et c'est precisement la que le compositeur
// depensait le plus par rectangle de degat.
static PIXELS_TEXTE: AtomicU64 = AtomicU64::new(0);

/// Borne le dessin a ce rectangle jusqu'au prochain [`reset_clip`].
pub fn set_clip(x: usize, y: usize, w: usize, h: usize) {
    CLIP_X0.store(x.min(width()), Ordering::Relaxed);
    CLIP_Y0.store(y.min(height()), Ordering::Relaxed);
    CLIP_X1.store((x + w).min(width()), Ordering::Relaxed);
    CLIP_Y1.store((y + h).min(height()), Ordering::Relaxed);
}

/// Rend le dessin a l'ecran entier.
pub fn reset_clip() {
    CLIP_X0.store(0, Ordering::Relaxed);
    CLIP_Y0.store(0, Ordering::Relaxed);
    CLIP_X1.store(width(), Ordering::Relaxed);
    CLIP_Y1.store(height(), Ordering::Relaxed);
}

#[inline]
fn clip() -> (usize, usize, usize, usize) {
    (
        CLIP_X0.load(Ordering::Relaxed),
        CLIP_Y0.load(Ordering::Relaxed),
        CLIP_X1.load(Ordering::Relaxed),
        CLIP_Y1.load(Ordering::Relaxed),
    )
}

#[inline]
fn dans_clip(x: usize, y: usize) -> bool {
    let (x0, y0, x1, y1) = clip();
    x >= x0 && x < x1 && y >= y0 && y < y1
}

/// Intersection de deux rectangles en bornes `(x0, y0, x1, y1)` exclusives.
///
/// Extraite pour etre exercee sur l'hote : une intersection fausse ne produit
/// aucune erreur, seulement des pixels au mauvais endroit -- et quelques
/// pixels de decalage ne se voient pas dans un journal.
///
/// Rend un rectangle VIDE (x1 <= x0 ou y1 <= y0) quand les deux sont
/// disjoints ; l'appelant sort alors sans rien parcourir.
pub fn intersection(
    a: (usize, usize, usize, usize),
    b: (usize, usize, usize, usize),
) -> (usize, usize, usize, usize) {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
}

/// Rectangle de decoupe courant, en bornes exclusives `(x0, y0, x1, y1)`.
///
/// Pour les rares appelants qui copient par lignes entieres et ne peuvent pas
/// passer par les primitives ci-dessus -- la recopie d'une surface cliente.
pub fn clip_rect() -> (usize, usize, usize, usize) {
    clip()
}

// BOUCHAUD_GFX_CULLING_AMONT_V1
//
// La trame va-t-elle presenter un seul pixel de ce rectangle ?
//
// # Pourquoi un predicat, alors que la decoupe rejette deja
//
// Parce que la decoupe rejette les PIXELS, pas le TRAVAIL qui les produit.
//
// Le compositeur dessine une fois par rectangle de degat. `apps::draw_app`
// etait donc rappele pour chacun -- y compris pour un degat qui ne touche que
// la barre de titre. L'explorateur de fichiers y parcourt le RAMFS pour
// compter ses entrees et alloue une chaine par ligne ; le moniteur systeme y
// lit l'horloge temps reel par ports d'E/S, les statistiques du tas et le
// nombre de processus. Tout cela pour des pixels que la decoupe jetait.
//
// Sous TCG et sous le gros verrou du noyau, ce n'est pas un detail : ce sont
// des acces materiel et des prises de verrou faits plusieurs fois par trame
// pour rien.
//
// Un appelant qui l'oublie ne dessine pas faux -- la decoupe est toujours la.
// Il paie seulement ce qu'il aurait pu ne pas payer.
pub fn decoupe_touche(x: usize, y: usize, w: usize, h: usize) -> bool {
    if w == 0 || h == 0 { return false }
    let (x0, y0, x1, y1) = intersection(
        clip(),
        (x, y, x.saturating_add(w), y.saturating_add(h)),
    );
    x1 > x0 && y1 > y0
}

/// Compte des pixels ecrits par un chemin qui n'utilise pas les primitives.
pub fn note_pixels_dessines(nombre: u64) {
    PIXELS_DESSINES.fetch_add(nombre, Ordering::Relaxed);
}

/// Pixels de texte melanges dans le backbuffer depuis le demarrage.
pub fn pixels_texte() -> u64 {
    PIXELS_TEXTE.load(Ordering::Relaxed)
}

/// Pixels reellement ecrits dans le backbuffer depuis le demarrage.
///
/// C'est la mesure qui distingue « on copie moins » de « on dessine moins ».
/// La premiere etait deja vraie avant la decoupe ; seule la seconde compte
/// pour le temps passe.
pub fn pixels_dessines() -> u64 {
    PIXELS_DESSINES.load(Ordering::Relaxed)
}

#[inline]
pub fn pixel_rgb(x: usize, y: usize, rgb: u32) {
    if dans_clip(x, y) {
        back()[y * width() + x] = rgb;
        PIXELS_DESSINES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Tranche mutable d'une ligne du backbuffer, bornee a l'ecran.
///
/// C'est le chemin par lequel le compositeur ecrit la surface d'un client :
/// les pixels vont des frames partagees au double-tampon du bureau par un
/// `copy_from_slice`, sans passer par un tampon intermediaire ni par un test de
/// bornes par pixel. Rend une tranche vide si la ligne tombe hors de l'ecran,
/// ce qui laisse l'appelant ecrire `if dst.is_empty() { continue }` plutot que
/// de refaire le rognage de son cote.
pub fn ligne_mut(x: usize, y: usize, n: usize) -> &'static mut [u32] {
    if y >= height() || x >= width() {
        return &mut [];
    }
    let n = n.min(width() - x);
    let buf = back();
    if buf.is_empty() {
        return &mut [];
    }
    let debut = y * width() + x;
    &mut buf[debut..debut + n]
}

/// Lit la couleur RGB du pixel (x,y) dans le backbuffer.
pub fn get_pixel_rgb(x: usize, y: usize) -> u32 {
    if x < width() && y < height() {
        let b = back();
        if !b.is_empty() { b[y * width() + x] } else { 0 }
    } else { 0 }
}

/// Melange `rgb` sur le pixel (x,y) selon une couverture `alpha` (0..=255).
/// Lit le pixel de fond et compose : sert au rendu de police antialiasee.
pub fn blend_rgb(x: usize, y: usize, rgb: u32, alpha: u8) {
    if alpha == 0 || !dans_clip(x, y) { return; }
    let buf = back();
    if buf.is_empty() { return; }
    let idx = y * width() + x;
    // `alpha` est un u8 : `>= 255` ne peut valoir que `== 255`. Clippy le
    // refuse a juste titre -- une comparaison dont un cote est toujours faux
    // se lit comme une borne, alors que c'est une egalite.
    melange_pixel(buf, idx, rgb, alpha);
}

// BOUCHAUD_GFX_TEXTE_SEGMENT_V1
//
// Melange une SUITE de pixels d'un glyphe sur une ligne, decoupe comprise.
//
// `blend_rgb` relit la decoupe -- quatre chargements atomiques -- a chaque
// pixel. Un glyphe de 9x12 en coutait donc 432 rien que pour decider de ne pas
// dessiner. Ici la decoupe est evaluee UNE fois pour la ligne, et le writer
// reste le seul endroit qui l'applique : `BOUCHAUD_GUI_CLIP_V1` tient.
//
// `couverture[i]` est l'alpha du pixel `x + i`. Zero ne touche rien.
pub fn blend_span(x: usize, y: usize, rgb: u32, couverture: &[u8], gras: bool) {
    if couverture.is_empty() { return; }
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return; }
    let row = y * width();
    let mut ecrits = 0u64;
    for (index, &alpha) in couverture.iter().enumerate() {
        if alpha == 0 { continue }
        let px = x + index;
        // Le gras redouble chaque pixel vers la droite ; les deux passent par
        // la meme decoupe.
        for px in [px, px + 1] {
            if px < cx0 || px >= cx1 { continue }
            melange_pixel(buf, row + px, rgb, alpha);
            ecrits += 1;
            if !gras { break }
        }
    }
    if ecrits != 0 { PIXELS_TEXTE.fetch_add(ecrits, Ordering::Relaxed); }
}

/// Melange une couleur uniforme sur une suite de pixels, chacun a SA
/// couverture (`alphas[i]` pour `x + i` ; 0 ne touche rien, 255 remplace).
///
/// BOUCHAUD_GFX_OMBRE_PAR_LIGNE_V1 : c'est la rampe d'une ombre douce sur les
/// bords verticaux d'une fenetre -- huit pixels voisins, huit opacites. Huit
/// appels a `blend_rect_rgb` d'un pixel relisaient chacun la decoupe et le
/// tampon ; ici une fois par ligne. Compte dans `pixels_dessines`, comme
/// `blend_rect_rgb` qu'il remplace.
pub fn melange_rampe(x: usize, y: usize, rgb: u32, alphas: &[u8]) {
    if alphas.is_empty() { return; }
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return; }
    let debut = cx0.saturating_sub(x).min(alphas.len());
    let fin = cx1.saturating_sub(x).min(alphas.len());
    if fin <= debut { return; }
    let row = y * width() + x;
    let mut ecrits = 0u64;
    for (i, &alpha) in alphas[debut..fin].iter().enumerate() {
        if alpha == 0 { continue; }
        melange_pixel(buf, row + debut + i, rgb, alpha);
        ecrits += 1;
    }
    if ecrits != 0 { PIXELS_DESSINES.fetch_add(ecrits, Ordering::Relaxed); }
}

/// Melange source sur destination a l'index deja verifie.
#[inline]
fn melange_pixel(buf: &mut [u32], idx: usize, rgb: u32, alpha: u8) {
    // `alpha` est un u8 : `>= 255` ne peut valoir que `== 255`. Clippy le
    // refuse a juste titre -- une comparaison dont un cote est toujours faux
    // se lit comme une borne, alors que c'est une egalite.
    if alpha == 255 { buf[idx] = rgb & 0x00ff_ffff; return; }
    // Meme resultat au bit pres que la formule a trois canaux : `pixels.rs`.
    buf[idx] = pixels::melange(buf[idx], rgb, alpha as u32);
}

// BOUCHAUD_GFX_IMAGE_SEGMENT_V1
//
// Compose une ligne d'image `0xAARRGGBB` sur le backbuffer.
//
// Meme raison d'etre que `blend_span` : la decoupe est evaluee UNE fois pour la
// ligne au lieu d'une fois par pixel. Une icone de 56x56 coutait sinon 3 136
// appels a `blend_rgb`, chacun relisant quatre atomiques -- pour une image que
// le compositeur repeint a chaque degat qui la touche.
//
// L'alpha n'est PAS premultiplie : c'est ce que rend `atelier::assets::ouvre`, et le
// melange se fait ici.
pub fn blit_argb_span(x: usize, y: usize, ligne: &[u32]) {
    if ligne.is_empty() { return }
    let buf = back();
    if buf.is_empty() { return }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return }
    // Bornes de colonnes, une fois pour toute la ligne.
    let debut = cx0.saturating_sub(x).min(ligne.len());
    let fin = cx1.saturating_sub(x).min(ligne.len());
    if fin <= debut { return }
    let base = y * width() + x;
    let ecrits = pixels::melange_image(&mut buf[base + debut..base + fin], &ligne[debut..fin]);
    if ecrits != 0 { PIXELS_DESSINES.fetch_add(ecrits, Ordering::Relaxed); }
}

/// Melange une COULEUR UNIFORME sur un segment horizontal, a couverture fixe.
///
/// BOUCHAUD_C12_MELANGE_PAR_SEGMENT_V1
///
/// `blend_rgb` melange un pixel et refait sa decoupe a chaque appel. L'anti-
/// crenelage des formes arrondies produit au contraire des SEGMENTS de
/// couverture constante -- la frange d'un coin est une poignee de courses, pas
/// une nuee de pixels isoles. Les traiter un par un rendrait au rasteriseur le
/// cout que son architecture par segments existe pour supprimer.
///
/// Ici la decoupe est faite UNE fois pour le segment, puis la boucle ne fait
/// plus que du melange. Une couverture pleine retombe sur `fill_rect_rgb`, donc
/// l'interieur des formes ne paie rien.
pub fn blend_rect_rgb(x: usize, y: usize, w: usize, rgb: u32, alpha: u8) {
    if alpha == 0 || w == 0 { return; }
    if alpha == 255 { fill_rect_rgb(x, y, w, 1, rgb); return; }
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return; }
    let x0 = x.max(cx0);
    let x1 = (x + w).min(cx1);
    if x1 <= x0 { return; }
    let row = y * width();
    // Une tranche, une verification de bornes, et la part de la source
    // calculee une fois : `pixels::melange_ligne`.
    pixels::melange_ligne(&mut buf[row + x0..row + x1], rgb & 0x00ff_ffff, alpha as u32);
    note_pixels_dessines((x1 - x0) as u64);
}

pub fn fill_rect_rgb(x: usize, y: usize, w: usize, h: usize, rgb: u32) {
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    // L'intersection est faite UNE fois, pas par pixel : un remplissage
    // entierement hors decoupe sort sans avoir rien parcouru, et c'est
    // exactement le cas du fond d'ecran quand seul un curseur a bouge.
    let x0 = x.max(cx0);
    let y0 = y.max(cy0);
    let x1 = (x + w).min(cx1);
    let y1 = (y + h).min(cy1);
    if x1 <= x0 || y1 <= y0 { return; }
    // BOUCHAUD_GFX_REMPLISSAGE_TRANCHE_V1
    //
    // `buf[row + xx] = rgb` dans une boucle indexee, c'est une verification de
    // bornes par pixel. `fill` sur une tranche donne au compilateur ce qu'il
    // lui faut pour emettre un remplissage memoire vectorise : une seule
    // verification de bornes pour toute la ligne.
    //
    // Le fond d'ecran, les barres et desormais chaque segment de la forme des
    // fenetres passent par ici. Sur un remplissage plein ecran, cela fait 720
    // verifications de bornes au lieu de 921 600 -- et sous TCG, ou chaque
    // instruction est traduite, la boucle serree compte autant que le nombre
    // de pixels.
    let mut yy = y0;
    while yy < y1 {
        let row = yy * width();
        remplit(&mut buf[row + x0..row + x1], rgb);
        yy += 1;
    }
    PIXELS_DESSINES.fetch_add(((x1 - x0) * (y1 - y0)) as u64, Ordering::Relaxed);
}

/// Copie un bloc d'image RGB (`pix` de `iw`x`ih`) a la position (x,y), borne
/// a la zone (clip_x,clip_y,clip_w,clip_h). Pixels hors zone ignores.
pub fn blit_rgb(x: usize, y: usize, iw: usize, ih: usize, pix: &[u32],
                clip_x: usize, clip_y: usize, clip_w: usize, clip_h: usize) {
    let buf = back();
    if buf.is_empty() { return; }
    // La decoupe demandee par l'appelant ET celle de la trame : la plus
    // restrictive des deux gagne, sans quoi un widget pourrait dessiner hors
    // de la region que le compositeur va presenter.
    //
    // BOUCHAUD_GUI_CLIP_V2 : les bornes DROITES se calculent depuis les bornes
    // gauches D'ORIGINE. La version precedente faisait :
    //
    //     clip_x = max(clip_x, gx0)
    //     cx1    = min(clip_x + clip_w, gx1)   // <- clip_x deja deplace
    //
    // ce qui DECALE la fenetre vers la droite au lieu de l'intersecter : une
    // decoupe [10, 20) recadree par un global commencant a 15 devenait
    // [15, 25) et non [15, 20). Le rectangle gagnait a droite ce qu'il perdait
    // a gauche. Les ecritures restaient dans l'ecran -- `gx1` est borne par
    // `width()` -- donc ce n'etait pas une faute memoire, mais un widget pouvait
    // peindre cinq pixels hors de la zone qu'il avait demandee.
    let (gx0, gy0, gx1, gy1) = clip();
    let origine_x1 = clip_x.saturating_add(clip_w);
    let origine_y1 = clip_y.saturating_add(clip_h);
    let clip_x = clip_x.max(gx0);
    let clip_y = clip_y.max(gy0);
    let cx1 = origine_x1.min(gx1);
    let cy1 = origine_y1.min(gy1);
    for row in 0..ih {
        let py = match y.checked_add(row) {
            Some(v) => v,
            None => continue,
        };
        if py < clip_y || py >= cy1 { continue; }
        let base = match row.checked_mul(iw) {
            Some(v) => v,
            None => continue,
        };
        for col in 0..iw {
            let px = match x.checked_add(col) {
                Some(v) => v,
                None => continue,
            };
            if px < clip_x || px >= cx1 { continue; }
            if base + col < pix.len() {
                buf[py * width() + px] = pix[base + col];
            }
        }
    }
}

static NS_VUE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub fn temps_sorties_ns() -> (u64, u64) {
    (NANOS_DANS_PRESENT.load(Ordering::Relaxed), NS_VUE.load(Ordering::Relaxed))
}
