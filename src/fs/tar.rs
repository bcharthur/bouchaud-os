//! Archive `tar` depliee dans le RAMFS au demarrage.
//!
//! Repond a une limite tres concrete : jusqu'ici, deposer un programme sur la
//! machine imposait de l'inclure dans le noyau (`include_bytes!`) puis de tout
//! recompiler. Impossible d'y installer quoi que ce soit de volumineux —
//! l'image de boot depasse deja 20 Mio — et impossible d'iterer autrement qu'en
//! reconstruisant l'OS entier.
//!
//! Le principe est celui d'un `initramfs` : un second disque contient une
//! archive `tar`, le noyau la lit au boot et la deplie dans le RAMFS. Le flux de
//! travail devient « je fabrique l'image, je demarre, `exec /mon-programme` ».
//!
//! ## Pourquoi `tar` et pas un systeme de fichiers
//!
//! Un vrai systeme de fichiers (FAT, ext2) demanderait un allocateur de blocs,
//! une table d'inodes, une gestion d'ecriture — pour un besoin qui est ici de
//! lire une fois, en sequence, au demarrage. Le format `tar` se lit d'un bout a
//! l'autre sans index, se fabrique avec l'outil du meme nom present partout, et
//! tient en une centaine de lignes d'analyse. L'ecriture persistante viendra
//! avec un vrai systeme de fichiers ; ce n'est pas ce qui bloquait.

use alloc::string::String;

use crate::drivers::ata::{self, Drive, SECTOR_SIZE};
use crate::fs::ramfs;

/// Taille d'un en-tete `tar` (et unite de bloc de l'archive).
const BLOCK: usize = 512;

/// Ladybird est lie statiquement : WebContent pese plusieurs centaines de Mio.
/// Cette limite ne s'applique qu'aux fichiers de l'archive de boot, qui est une
/// image de confiance fabriquee par notre CI. Les ecritures ordinaires du RAMFS
/// restent protegees par `ramfs::MAX_FILE_SIZE` (64 Mio).
const MAX_BOOT_FILE_SIZE: usize = 512 * 1024 * 1024;

/// Jusqu'ou l'indexation du second disque a le droit d'aller.
///
/// Cette borne a ete ecrite pour l'ancien chemin **glouton**, qui allouait un
/// `Vec` de la taille du disque entier avant de l'analyser : la limiter, c'etait
/// limiter une allocation noyau. Ce chemin n'existe plus. `index_data_disk` lit
/// un secteur d'en-tete par entree TAR, saute par-dessus les donnees, et ne
/// copie en RAM que les fichiers de moins de `INLINE_BOOT_FILE_SIZE`. Son cout
/// est proportionnel au NOMBRE d'entrees, pas a la taille du disque.
///
/// Le plafond reel est ailleurs : `drivers::ata::read` n'implemente que LBA28
/// et s'arrete a 2^28 secteurs, soit 128 Gio. La borne ci-dessous reste donc un
/// garde-fou contre un disque aberrant, pas une contrainte de ressources.
///
/// 768 Mio ne suffisaient plus : depouillees de leur DWARF, les sept runtimes
/// Ladybird pesent encore 1038 Mio (run 32420097987), parce que WebContent,
/// WebWorker, Compositor, WebDriver et le BrowserHost embarquent chacun tout
/// LibWeb/LibJS/Skia par edition de liens statique. 2 Gio couvre cette charge
/// avec de la marge sans rien couter au demarrage.
const MAX_ARCHIVE_DISK_SIZE: usize = 2048 * 1024 * 1024;

/// Champs d'un en-tete `ustar`, en octets depuis son debut.
const NAME: usize = 0;
const MODE: usize = 100;
const SIZE: usize = 124;
const TYPEFLAG: usize = 156;
const MAGIC: usize = 257;
const PREFIX: usize = 345;

/// Types d'entree que l'on traite.
const TYPE_FILE: u8 = b'0';
const TYPE_FILE_ALT: u8 = b'\0';
const TYPE_DIR: u8 = b'5';
/// Lien physique (`ln`) : un second nom pour un fichier deja dans l'archive.
const TYPE_LINK: u8 = b'1';
/// Champ `linkname` d'un en-tete `ustar`.
const LINKNAME: usize = 157;

/// Lit un champ numerique octal termine par un espace ou un zero.
fn octal(header: &[u8], offset: usize, len: usize) -> u64 {
    let mut value = 0u64;
    for &byte in &header[offset..offset + len] {
        if byte == 0 || byte == b' ' {
            // Les champs sont completes par des espaces ou des zeros : le
            // premier rencontre termine le nombre.
            if value != 0 {
                break;
            }
            continue;
        }
        if !(b'0'..=b'7').contains(&byte) {
            break;
        }
        value = value * 8 + (byte - b'0') as u64;
    }
    value
}

/// Lit une chaine terminee par zero (ou par la fin du champ).
fn field(header: &[u8], offset: usize, len: usize) -> &str {
    let slice = &header[offset..offset + len];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    core::str::from_utf8(&slice[..end]).unwrap_or("")
}

/// BOUCHAUD_SERVICES_UNIQUES_V1 -- un lien physique de l'archive.
///
/// Les services Ladybird peuvent etre livres comme UN executable
/// multi-appels et plusieurs noms (`WebContent`, `RequestServer`...). GNU tar
/// range les noms suivants en entrees de type `1` qui designent le premier.
/// Le nom est cree dans le RAMFS et partage l'etendue de sa cible
/// (`backing::alias`) : un seul jeu de pages physiques pour tous les noms.
/// Une cible au contenu en ligne est recopiee. Cible absente : `false`.
fn lie(path: &str, header: &[u8], mode: u16) -> bool {
    let cible = field(header, LINKNAME, 100).trim_start_matches("./").trim_start_matches('/');
    if path.is_empty() || cible.is_empty() {
        return false;
    }
    let (parent_path, file_name) = match path.rfind('/') {
        Some(index) => (&path[..index], &path[index + 1..]),
        None => ("", path),
    };
    let parent = if parent_path.is_empty() { 0 } else { mkdir_path(parent_path) };
    let mut fs = ramfs::fs();
    let chemin_cible = alloc::format!("/{}", cible);
    let Some(noeud_cible) = fs.resolve(&chemin_cible, 0) else {
        return false;
    };
    let node = match fs.find_child(parent, file_name) {
        Some(existing) => existing,
        None => match fs.touch_at(parent, file_name) {
            Ok(created) => created,
            Err(_) => return false,
        },
    };
    if node == noeud_cible {
        return true;
    }
    let mode_cible = fs.nodes[noeud_cible].mode;
    fs.nodes[node].mode = if mode == 0 { mode_cible } else { mode };
    if crate::fs::backing::alias(node, noeud_cible) {
        fs.nodes[node].content.clear();
    } else {
        crate::fs::backing::unregister(node);
        let contenu = fs.nodes[noeud_cible].content.clone();
        fs.nodes[node].content = contenu;
    }
    true
}

/// L'en-tete porte-t-il la signature `ustar` ?
fn is_ustar(header: &[u8]) -> bool {
    &header[MAGIC..MAGIC + 5] == b"ustar"
}

/// Cree (ou retrouve) un repertoire par son chemin, en creant les parents.
fn mkdir_path(path: &str) -> usize {
    let mut fs = ramfs::fs();
    let mut current = 0usize;
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        current = match fs.find_child(current, segment) {
            Some(existing) => existing,
            None => match fs.mkdir_at(current, segment) {
                Ok(created) => created,
                Err(_) => return 0,
            },
        };
    }
    current
}

/// Depose un fichier de l'archive de boot dans le RAMFS, en creant
/// l'arborescence au besoin.
///
/// On n'utilise volontairement pas `write_node_bytes`: sa limite de 64 Mio
/// protege les ecritures ordinaires et ne doit pas etre relevee uniquement pour
/// Ladybird. L'archive de boot a son propre plafond, plus haut mais toujours
/// borne, et provient exclusivement de notre image ustar de confiance.
fn write_file(path: &str, content: &[u8], mode: u16) -> bool {
    if content.len() > MAX_BOOT_FILE_SIZE {
        return false;
    }

    let (parent_path, name) = match path.rfind('/') {
        Some(index) => (&path[..index], &path[index + 1..]),
        None => ("", path),
    };
    if name.is_empty() {
        return false;
    }
    let parent = if parent_path.is_empty() {
        0
    } else {
        mkdir_path(parent_path)
    };

    let mut fs = ramfs::fs();
    let node = match fs.find_child(parent, name) {
        Some(existing) => existing,
        None => match fs.touch_at(parent, name) {
            Ok(created) => created,
            Err(_) => return false,
        },
    };
    fs.nodes[node].content = content.to_vec();
    fs.nodes[node].mode = mode;
    true
}

/// Resultat d'un depliage.
pub struct Unpacked {
    pub files: usize,
    pub directories: usize,
    pub bytes: usize,
    /// Entrees refusees (trop grosses, table d'inodes pleine ou type inconnu).
    pub skipped: usize,
    /// Archive tronquee ou incoherente : on s'est arrete avant de lire des
    /// donnees partielles comme si elles formaient un fichier valide.
    pub truncated: bool,
}

/// Deplie une archive `tar` deja en memoire.
pub fn unpack(archive: &[u8]) -> Unpacked {
    let mut result = Unpacked {
        files: 0,
        directories: 0,
        bytes: 0,
        skipped: 0,
        truncated: false,
    };
    let mut offset = 0usize;

    while offset + BLOCK <= archive.len() {
        let header = &archive[offset..offset + BLOCK];
        // Deux blocs nuls consecutifs marquent la fin ; un seul suffit a nous
        // arreter, il n'y a rien d'exploitable apres.
        if header.iter().all(|&byte| byte == 0) {
            break;
        }
        if !is_ustar(header) {
            break;
        }

        let prefix = field(header, PREFIX, 155);
        let name = field(header, NAME, 100);
        let path = if prefix.is_empty() {
            String::from(name)
        } else {
            alloc::format!("{}/{}", prefix, name)
        };
        // Les chemins d'une archive sont relatifs : on les ancre a la racine.
        let path = path.trim_start_matches("./").trim_start_matches('/');

        let size = octal(header, SIZE, 12) as usize;
        let mode = octal(header, MODE, 8) as u16 & 0o7777;
        let kind = header[TYPEFLAG];
        offset += BLOCK;

        // Ne jamais donner un fichier partiel au RAMFS. C'etait exactement ce
        // que faisait l'ancien `min(offset + size, archive.len())` quand hdb
        // etait coupe a 192 Mio : WebContent devenait un fragment puis le
        // parseur sautait hors du tampon et n'atteignait plus le bootstrap.
        let end = match offset.checked_add(size) {
            Some(end) if end <= archive.len() => end,
            _ => {
                result.skipped += 1;
                result.truncated = true;
                break;
            }
        };

        match kind {
            TYPE_DIR => {
                if !path.is_empty() && mkdir_path(path) != 0 {
                    result.directories += 1;
                }
            }
            TYPE_FILE | TYPE_FILE_ALT => {
                if !path.is_empty() {
                    if write_file(
                        path,
                        &archive[offset..end],
                        if mode == 0 { 0o644 } else { mode },
                    ) {
                        result.files += 1;
                        result.bytes += size;
                    } else {
                        result.skipped += 1;
                    }
                }
            }
            // Liens, peripheriques, entetes longues GNU : ignores en silence,
            // ils n'ont pas d'equivalent dans le RAMFS.
            TYPE_LINK => {
                if lie(path, &header, mode) {
                    result.files += 1;
                } else {
                    result.skipped += 1;
                }
            }
            _ => result.skipped += 1,
        }

        // Le contenu est complete jusqu'au bloc suivant.
        let padded = match size.checked_add(BLOCK - 1) {
            Some(value) => value / BLOCK * BLOCK,
            None => {
                result.truncated = true;
                break;
            }
        };
        offset = match offset.checked_add(padded) {
            Some(next) => next,
            None => {
                result.truncated = true;
                break;
            }
        };
    }
    result
}

/// Etat du dernier montage, expose aux commandes systeme.
static mut MOUNTED: Option<(usize, usize, usize)> = None;

/// A-t-on deplie une archive au demarrage ?
pub fn mounted() -> Option<(usize, usize, usize)> {
    unsafe { MOUNTED }
}

/// Seuil sous lequel un fichier de boot reste resident dans le RAMFS.
const INLINE_BOOT_FILE_SIZE: usize = 4 * 1024 * 1024;

/// Indexe directement l'USTAR sur hdb, secteur par secteur.
///
/// Aucun `Vec` de la taille du disque n'est alloue. Les donnees d'un gros
/// fichier ne sont meme pas lues au boot : seule son etendue est enregistree.
fn index_data_disk() -> Option<Unpacked> {
    if !ata::present(Drive::Slave) {
        return None;
    }

    let (_, slave_sectors) = ata::capacities();
    let max_sectors = (MAX_ARCHIVE_DISK_SIZE / SECTOR_SIZE) as u64;
    let disk_sectors = core::cmp::min(slave_sectors, max_sectors);
    if disk_sectors == 0 {
        return None;
    }

    // Un disque plus grand que le plafond ne provoque pas d'erreur ici : la
    // zone persistante occupe justement la fin de hdb, bien au-dela de
    // l'archive. Mais la borne de lecture doit s'annoncer avec ses chiffres
    // exacts, sinon une archive trop lourde perd ses dernieres entrees en
    // silence et le defaut se decouvre a l'execution, sous la forme d'un
    // fichier « absent » que l'image contient pourtant.
    if slave_sectors > max_sectors {
        crate::kernel::dmesg::log_fmt(format_args!(
            "tar: hdb = {} secteurs ({} Mio), indexation bornee a {} secteurs ({} Mio)",
            slave_sectors,
            slave_sectors * SECTOR_SIZE as u64 / (1024 * 1024),
            max_sectors,
            MAX_ARCHIVE_DISK_SIZE / (1024 * 1024)
        ));
    }

    crate::fs::backing::reset();

    let mut result = Unpacked {
        files: 0,
        directories: 0,
        bytes: 0,
        skipped: 0,
        truncated: false,
    };

    let mut sector = 0u64;
    while sector < disk_sectors {
        let mut header = [0u8; SECTOR_SIZE];
        if ata::read(Drive::Slave, sector, 1, &mut header) != 1 {
            result.truncated = true;
            break;
        }

        if header.iter().all(|&byte| byte == 0) {
            break;
        }
        if !is_ustar(&header) {
            if sector == 0 {
                return None;
            }
            break;
        }

        let prefix = field(&header, PREFIX, 155);
        let name = field(&header, NAME, 100);
        let path = if prefix.is_empty() {
            String::from(name)
        } else {
            alloc::format!("{}/{}", prefix, name)
        };
        let path = path.trim_start_matches("./").trim_start_matches('/');

        let size = octal(&header, SIZE, 12) as usize;
        let mode = octal(&header, MODE, 8) as u16 & 0o7777;
        let kind = header[TYPEFLAG];
        let data_lba = sector + 1;
        let data_sectors = ((size + SECTOR_SIZE - 1) / SECTOR_SIZE) as u64;

        if data_lba.saturating_add(data_sectors) > disk_sectors {
            crate::kernel::dmesg::log_fmt(format_args!(
                "tar: ARCHIVE TRONQUEE sur '{}' ({} octets a partir du secteur {}), au-dela du secteur {}",
                path, size, data_lba, disk_sectors
            ));
            result.skipped += 1;
            result.truncated = true;
            break;
        }

        match kind {
            TYPE_DIR => {
                if !path.is_empty() && mkdir_path(path) != 0 {
                    result.directories += 1;
                }
            }
            TYPE_FILE | TYPE_FILE_ALT => {
                if !path.is_empty() {
                    let (parent_path, file_name) = match path.rfind('/') {
                        Some(index) => (&path[..index], &path[index + 1..]),
                        None => ("", path),
                    };
                    let parent = if parent_path.is_empty() {
                        0
                    } else {
                        mkdir_path(parent_path)
                    };

                    let mut fs = ramfs::fs();
                    let node = match fs.find_child(parent, file_name) {
                        Some(existing) => existing,
                        None => match fs.touch_at(parent, file_name) {
                            Ok(created) => created,
                            Err(_) => {
                                result.skipped += 1;
                                sector = data_lba + data_sectors;
                                continue;
                            }
                        },
                    };
                    fs.nodes[node].mode = if mode == 0 { 0o644 } else { mode };

                    if size <= INLINE_BOOT_FILE_SIZE {
                        let sectors = data_sectors as usize;
                        let mut content = alloc::vec![0u8; sectors * SECTOR_SIZE];
                        if sectors > 0
                            && ata::read(Drive::Slave, data_lba, sectors, &mut content) != sectors
                        {
                            result.skipped += 1;
                            result.truncated = true;
                            break;
                        }
                        content.truncate(size);
                        crate::fs::backing::unregister(node);
                        fs.nodes[node].content = content;
                    } else {
                        fs.nodes[node].content.clear();
                        crate::fs::backing::register_disk(node, Drive::Slave, data_lba, size);
                    }

                    result.files += 1;
                    result.bytes += size;
                }
            }
            TYPE_LINK => {
                if lie(path, &header, mode) {
                    result.files += 1;
                } else {
                    result.skipped += 1;
                }
            }
            _ => result.skipped += 1,
        }

        sector = data_lba + data_sectors;
    }

    // BOUCHAUD_ATA_INTEGRITE_V1 : ou s'arrete l'archive sur hdb. Ses fichiers
    // paresseux y sont relus a la demande ; un test d'ecriture brute ne doit
    // jamais y toucher.
    FIN_ARCHIVE_SECTEUR.store(sector, core::sync::atomic::Ordering::Release);
    Some(result)
}

static FIN_ARCHIVE_SECTEUR: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Premier secteur de hdb apres l'archive indexee (0 : aucune archive lue).
pub fn fin_archive_secteur() -> u64 {
    FIN_ARCHIVE_SECTEUR.load(core::sync::atomic::Ordering::Acquire)
}

/// Cherche une archive sur le disque de donnees et la deplie dans le RAMFS.
///
/// Sans archive, le systeme demarre normalement : c'est un enrichissement, pas
/// une dependance.
pub fn mount_data_disk() {
    let result = match index_data_disk() {
        Some(result) => result,
        None => {
            crate::kernel::dmesg::log("tar: aucune archive sur hdb (demarrage sans userland)");
            return;
        }
    };

    unsafe {
        MOUNTED = Some((result.files, result.directories, result.bytes));
    }
    let (lazy_files, lazy_bytes, _, _) = crate::fs::backing::stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "BOUCHAUD_SERVICES_UNIQUES liens_physiques={}",
        crate::fs::backing::alias_enregistres()
    ));
    crate::kernel::dmesg::log_fmt(format_args!(
        "tar: hdb deplie -> {} fichiers, {} repertoires, {} Kio{}{} ({} fichiers paresseux, {} Kio non copies)",
        result.files,
        result.directories,
        result.bytes / 1024,
        if result.skipped > 0 {
            alloc::format!(" ({} entrees ignorees)", result.skipped)
        } else {
            String::new()
        },
        if result.truncated { " [ARCHIVE TRONQUEE]" } else { "" },
        lazy_files,
        lazy_bytes / 1024
    ));
}

// BOUCHAUD_TRIGKEY_UEFI_RAMDISK_V1
/// Indexe l'USTAR charge par le bootloader UEFI sans recopier les gros binaires.
/// Les petits fichiers restent residents; les gros ELF pointent directement
/// dans la plage virtuelle du ramdisk et sont lus a la demande par backing::read_at.
fn index_boot_ramdisk(address: u64, byte_len: usize) -> Option<Unpacked> {
    if address == 0 || byte_len < BLOCK * 2 || byte_len > MAX_ARCHIVE_DISK_SIZE {
        return None;
    }

    // SAFETY: bootloader_api reserve les frames du ramdisk et maintient leur
    // mapping virtuel apres ExitBootServices. `byte_len` vient du meme BootInfo.
    let archive = unsafe { core::slice::from_raw_parts(address as *const u8, byte_len) };
    crate::fs::backing::reset();
    index_memoire(archive)
}

fn index_memoire(archive: &'static [u8]) -> Option<Unpacked> {
    let address = archive.as_ptr() as u64;
    let mut result = Unpacked {
        files: 0,
        directories: 0,
        bytes: 0,
        skipped: 0,
        truncated: false,
    };
    let mut offset = 0usize;

    while offset + BLOCK <= archive.len() {
        let header = &archive[offset..offset + BLOCK];
        if header.iter().all(|&byte| byte == 0) {
            break;
        }
        if !is_ustar(header) {
            if offset == 0 { return None; }
            break;
        }

        let prefix = field(header, PREFIX, 155);
        let name = field(header, NAME, 100);
        let path = if prefix.is_empty() {
            String::from(name)
        } else {
            alloc::format!("{}/{}", prefix, name)
        };
        let path = path.trim_start_matches("./").trim_start_matches('/');
        let size = octal(header, SIZE, 12) as usize;
        let mode = octal(header, MODE, 8) as u16 & 0o7777;
        let kind = header[TYPEFLAG];
        let data_offset = offset + BLOCK;
        let end = match data_offset.checked_add(size) {
            Some(end) if end <= archive.len() => end,
            _ => {
                result.skipped += 1;
                result.truncated = true;
                break;
            }
        };

        match kind {
            TYPE_DIR => {
                if !path.is_empty() && mkdir_path(path) != 0 {
                    result.directories += 1;
                }
            }
            TYPE_FILE | TYPE_FILE_ALT => {
                if !path.is_empty() {
                    let (parent_path, file_name) = match path.rfind('/') {
                        Some(index) => (&path[..index], &path[index + 1..]),
                        None => ("", path),
                    };
                    let parent = if parent_path.is_empty() { 0 } else { mkdir_path(parent_path) };
                    let mut fs = ramfs::fs();
                    let node = match fs.find_child(parent, file_name) {
                        Some(existing) => existing,
                        None => match fs.touch_at(parent, file_name) {
                            Ok(created) => created,
                            Err(_) => {
                                result.skipped += 1;
                                let padded = size.saturating_add(BLOCK - 1) / BLOCK * BLOCK;
                                offset = data_offset.saturating_add(padded);
                                continue;
                            }
                        },
                    };
                    fs.nodes[node].mode = if mode == 0 { 0o644 } else { mode };

                    if size <= INLINE_BOOT_FILE_SIZE {
                        crate::fs::backing::unregister(node);
                        fs.nodes[node].content = archive[data_offset..end].to_vec();
                    } else {
                        let data_address = match address.checked_add(data_offset as u64) {
                            Some(value) => value,
                            None => {
                                result.skipped += 1;
                                result.truncated = true;
                                break;
                            }
                        };
                        fs.nodes[node].content.clear();
                        crate::fs::backing::register_memory(node, data_address, size);
                    }
                    result.files += 1;
                    result.bytes += size;
                }
            }
            TYPE_LINK => {
                if lie(path, &header, mode) {
                    result.files += 1;
                } else {
                    result.skipped += 1;
                }
            }
            _ => result.skipped += 1,
        }

        let padded = match size.checked_add(BLOCK - 1) {
            Some(value) => value / BLOCK * BLOCK,
            None => {
                result.truncated = true;
                break;
            }
        };
        offset = match data_offset.checked_add(padded) {
            Some(next) => next,
            None => {
                result.truncated = true;
                break;
            }
        };
    }
    Some(result)
}

/// Une entree d'un volume additionnel, avant publication.
#[cfg(volume_rr)]
pub(super) struct EntreeVolume {
    chemin: String,
    mode: u16,
    octets: usize,
    /// Position des donnees dans le volume ; `None` pour un nom de BusyBox.
    position: Option<usize>,
}

/// Lit les en-tetes d'un volume additionnel (`lit` authentifie chaque bloc),
/// sans rien publier. Aucun repertoire, aucun lien hors BusyBox, aucun chemin
/// hors des listes : tout autre contenu refuse le volume entier.
#[cfg(volume_rr)]
pub(super) fn index_volume(
    octets: usize,
    genre: GenreVolume,
    lit: &dyn Fn(usize, &mut [u8]) -> bool,
) -> Option<alloc::vec::Vec<EntreeVolume>> {
    let mut entrees = alloc::vec::Vec::new();
    let mut offset = 0usize;
    while offset + BLOCK <= octets {
        let mut header = [0u8; BLOCK];
        if !lit(offset, &mut header) { return None; }
        if header.iter().all(|&byte| byte == 0) { break; }
        if !is_ustar(&header) { return None; }
        let prefix = field(&header, PREFIX, 155);
        let name = field(&header, NAME, 100);
        let path = if prefix.is_empty() { String::from(name) } else { alloc::format!("{}/{}", prefix, name) };
        let size = octal(&header, SIZE, 12) as usize;
        // Les commandes Unix du terminal : des noms de plus pour l'unique
        // BusyBox du premier volume. Aucun autre lien n'est admis.
        if genre == GenreVolume::Rust && header[TYPEFLAG] == TYPE_LINK {
            let nom = path.strip_prefix("usr/bin/").unwrap_or("");
            if nom.is_empty() || nom.contains('/') || nom.contains("..")
                || field(&header, LINKNAME, 100) != "bin/busybox" || size != 0 {
                return None;
            }
            entrees.push(EntreeVolume { chemin: path, mode: 0o755, octets: 0, position: None });
            offset += BLOCK;
            continue;
        }
        if header[TYPEFLAG] != TYPE_FILE
            || path.split('/').any(|p| p.is_empty() || p == ".." || p == ".")
            || !chemin_admis(&path, genre) {
            return None;
        }
        let position = offset + BLOCK;
        if position.checked_add(size)? > octets { return None; }
        let mode = octal(&header, MODE, 8) as u16 & 0o7777;
        entrees.push(EntreeVolume {
            chemin: path, mode: if mode == 0 { 0o644 } else { mode }, octets: size, position: Some(position),
        });
        offset = position + size.div_ceil(BLOCK) * BLOCK;
    }
    (!entrees.is_empty()).then_some(entrees)
}

/// Chaque volume a sa liste fermee de chemins.
#[cfg(volume_rr)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GenreVolume {
    Ide,
    Rust,
    #[cfg(volume_outils)]
    Outils,
}

#[cfg(volume_rr)]
fn chemin_admis(path: &str, genre: GenreVolume) -> bool {
    #[cfg(volume_outils)]
    if genre == GenreVolume::Outils {
        // Claude Code, et ce qu'il attend d'un terminal (Python, curl, cc).
        // `publie_volume` ne remplace aucun fichier deja present.
        if path.starts_with("usr/lib/claude-code/") {
            return matches!(path, "usr/lib/claude-code/claude" | "usr/lib/claude-code/manifest.json");
        }
        return ["usr/bin/", "usr/lib/", "usr/libexec/gcc/", "usr/include/", "usr/x86_64-alpine-linux-musl/"]
            .iter().any(|p| path.starts_with(p))
            || matches!(path, "etc/ssl/cert.pem" | "usr/share/misc/magic.mgc");
    }
    if genre == GenreVolume::Rust {
        path.starts_with("usr/lib/rust/")
            || path.starts_with("opt/rustrover/plugins/vcs-github/lib/")
            || path.starts_with("etc/terminfo/")
            || matches!(path,
                "usr/bin/xdg-open" | "usr/lib/node/bin/node"
                | "usr/libexec/git-core/git-submodule" | "usr/libexec/git-core/git-sh-setup"
                | "usr/libexec/git-core/git-sh-i18n" | "usr/libexec/git-core/git-sh-i18n--envsubst"
                | "usr/bin/bash" | "usr/lib/libreadline.so.8"
                | "usr/bin/gh" | "usr/bin/rg" | "usr/bin/less" | "usr/bin/jq"
                | "usr/bin/ld" | "usr/lib/libbfd-2.42.so" | "usr/lib/libctf.so.0"
                | "usr/lib/libsframe.so.1" | "usr/lib/libjansson.so.4" | "usr/lib/libgcc_s.so")
    } else {
        path.starts_with("opt/rustrover/") || path.starts_with("usr/lib/")
            || path.starts_with("etc/fonts/") || path.starts_with("usr/share/")
            || matches!(path, "rustrover.args" | "bin/sh" | "bin/busybox"
                | "lib/libc.musl-x86_64.so.1" | "usr/bin/Xvfb" | "usr/bin/xkbcomp"
                | "usr/bin/git" | "usr/bin/codex" | "usr/libexec/git-core/git-remote-https"
                | "usr/libexec/git-core/git-receive-pack"
                | "usr/bin/fc-cache")
    }
}

/// Ce qui empeche de creer `chemin` : le fichier lui-meme, ou un lien sur la
/// route. Rend le noeud et la longueur du chemin qui y mene.
#[cfg(volume_rr)]
fn premier_obstacle(fs: &ramfs::FileSystem, chemin: &str) -> Option<(usize, usize)> {
    let mut node = 0;
    let fins = chemin.match_indices('/').map(|(i, _)| i).chain([chemin.len()]);
    let mut debut = 0;
    for fin in fins {
        node = fs.find_child(node, &chemin[debut..fin])?;
        if fin == chemin.len() || fs.nodes[node].kind != ramfs::NodeKind::Dir {
            return Some((node, fin));
        }
        debut = fin + 1;
    }
    None
}

/// Publie un volume entierement indexe. `base` : sa position parmi les volumes.
/// Aucun fichier existant n'est remplace.
///
/// Un LIEN l'est : l'image n'en a aucun a ces chemins, il vient donc d'un
/// logiciel que `bopkg repose` a remis en place pendant le chargement. Le
/// volume est signe, il l'emporte -- comme s'il avait ete monte le premier.
#[cfg(volume_rr)]
pub(super) fn publie_volume(entrees: &[EntreeVolume], base: usize) -> bool {
    // Tout ou rien : un conflit se voit avant la premiere publication.
    let mut liens = alloc::vec::Vec::new();
    for e in entrees {
        let fs = ramfs::fs();
        match premier_obstacle(&fs, &e.chemin) {
            None => {}
            Some((node, longueur)) if fs.nodes[node].kind == ramfs::NodeKind::Lien => {
                let chemin = &e.chemin[..longueur];
                if liens.last() != Some(&chemin) { liens.push(chemin); }
            }
            Some(_) => {
                crate::serial_println!("VOLUME_RR conflit={}", e.chemin);
                return false;
            }
        }
    }
    if !liens.is_empty() {
        crate::serial_println!("VOLUME_RR liens_remplaces={} premier={}", liens.len(), liens[0]);
    }
    for chemin in liens {
        let mut fs = ramfs::fs();
        if let Some(node) = fs.resolve(chemin, 0).filter(|&n| fs.nodes[n].kind == ramfs::NodeKind::Lien) {
            fs.libere_noeud(node);
        }
    }
    for e in entrees {
        let (dossier, nom) = e.chemin.rsplit_once('/').unwrap_or(("", &e.chemin));
        let parent = if dossier.is_empty() { 0 } else { mkdir_path(dossier) };
        if parent == 0 && !dossier.is_empty() { return false; }
        let mut fs = ramfs::fs();
        if fs.find_child(parent, nom).is_some() {
            crate::serial_println!("VOLUME_RR conflit={}", e.chemin);
            return false;
        }
        let Ok(node) = fs.touch_at(parent, nom) else { return false };
        fs.nodes[node].mode = e.mode;
        match e.position {
            Some(position) => crate::fs::backing::register_volume(node, base + position, e.octets),
            None => {
                let Some(busybox) = fs.resolve("/bin/busybox", 0) else { return false };
                if !crate::fs::backing::alias(node, busybox) { return false; }
            }
        }
    }
    true
}

/// La taille en clair d'un ramdisk compresse, lue sans allouer : la memoire
/// physique reserve cette plage avant que le tas existe. `None` : en clair, ou
/// en-tete refuse.
pub fn ramdisk_taille_annoncee(brut: &[u8]) -> Option<usize> {
    if bouchaud_ramdisk_core::est_zstd(brut) {
        bouchaud_ramdisk_core::taille_annoncee(brut)
    } else {
        crate::net::encoding::inflate::gzip_taille_annoncee(brut)
    }
}

/// BOUCHAUD_RAMDISK_ZSTD_V1 -- un ramdisk de slot peut etre compresse, en zstd
/// (images actuelles) ou en gzip (images plus anciennes).
///
/// Le systeme complet (Ladybird) ne tient pas en clair dans un slot de
/// 107 Mio : 245 Mio, 93 en gzip -9, 70 en zstd -19. On le decompresse UNE
/// fois, verifie (longueur et somme de controle), dans un tampon qui vit autant
/// que le noyau -- l'index pointe dedans comme il pointait dans la plage du
/// chargeur. Une archive USTAR en clair passe telle quelle.
fn decompresse(address: u64, byte_len: usize) -> Option<(u64, usize)> {
    if address == 0 || byte_len < 18 { return Some((address, byte_len)); }
    // SAFETY: meme garantie que `index_boot_ramdisk` (plage du BootInfo).
    let brut = unsafe { core::slice::from_raw_parts(address as *const u8, byte_len) };
    let zstd = bouchaud_ramdisk_core::est_zstd(brut);
    if !zstd && (brut[0] != 0x1f || brut[1] != 0x8b) { return Some((address, byte_len)); }
    let format = if zstd { "zstd" } else { "gzip" };
    let refus = |raison: &str| {
        crate::serial_println!("BOUCHAUD_RAMDISK_REFUS format={} raison={} compresse={}", format, raison, byte_len);
        None
    };
    let debut = crate::kernel::timer::monotonic_ns();
    let Some(taille) = ramdisk_taille_annoncee(brut) else { return refus("entete") };
    if taille > MAX_ARCHIVE_DISK_SIZE { return refus("trop_grand"); }
    // La plage reservee au demarrage (physical::init) ; a defaut, le tas.
    let clair: &'static mut [u8] = match crate::kernel::memory::prends_reserve_ramdisk(taille) {
        Some(plage) => plage,
        None => {
            let mut v = alloc::vec::Vec::new();
            if v.try_reserve_exact(taille).is_err() { return refus("memoire"); }
            v.resize(taille, 0u8);
            v.leak()
        }
    };
    let resultat = if zstd {
        bouchaud_ramdisk_core::decode_dans(brut, clair)
    } else {
        crate::net::encoding::inflate::gzip_decode_dans(brut, clair).map(|_| ())
    };
    if let Err(raison) = resultat { return refus(raison); }
    crate::serial_println!(
        "BOUCHAUD_RAMDISK_CLAIR format={} compresse={} clair={} duree_ms={}", format, byte_len, taille,
        crate::kernel::timer::monotonic_ns().saturating_sub(debut) / 1_000_000,
    );
    Some((clair.as_ptr() as u64, clair.len()))
}

/// Monte le ramdisk UEFI comme source de userland Ladybird.
/// Retourne faux sans modifier MOUNTED si l'archive est invalide/tronquee.
pub fn mount_boot_ramdisk(address: u64, byte_len: usize) -> bool {
    let Some((address, byte_len)) = decompresse(address, byte_len) else { return false };
    let result = match index_boot_ramdisk(address, byte_len) {
        Some(result) if result.files > 0 && !result.truncated => result,
        Some(result) => {
            crate::kernel::dmesg::log_fmt(format_args!(
                "tar: ramdisk UEFI refuse files={} skipped={} truncated={}",
                result.files, result.skipped, result.truncated
            ));
            return false;
        }
        None => {
            crate::kernel::dmesg::log("tar: ramdisk UEFI absent ou USTAR invalide");
            return false;
        }
    };

    unsafe { MOUNTED = Some((result.files, result.directories, result.bytes)); }
    let (lazy_files, lazy_bytes, _, _) = crate::fs::backing::stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "tar: ramdisk UEFI indexe -> {} fichiers, {} repertoires, {} Kio ({} lazy, {} Kio sans copie)",
        result.files, result.directories, result.bytes / 1024,
        lazy_files, lazy_bytes / 1024,
    ));
    true
}
