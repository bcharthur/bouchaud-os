//! Chargeur ELF64 (System V, x86-64) et construction de la pile initiale.
//!
//! Charge un executable Linux x86-64 dans un [`AddressSpace`] : segments
//! `PT_LOAD` mappes avec leurs droits reels, `.bss` mis a zero, et — si le
//! binaire est dynamique — l'editeur de liens `PT_INTERP` charge a son tour a
//! une base separee. Le noyau ne resout aucun symbole : c'est `ld.so` qui le
//! fait, en ring 3, a partir des informations du vecteur auxiliaire.
//!
//! ## Le vecteur auxiliaire n'est pas optionnel
//!
//! Une libc statique musl commence par relire ses propres `Phdr` via
//! `AT_PHDR`/`AT_PHNUM` pour initialiser le TLS ; `ld.so` a besoin en plus de
//! `AT_BASE` (sa propre base de chargement) et `AT_ENTRY` (le point d'entree du
//! programme). Un `AT_RANDOM` absent fait planter le canari de pile de toute
//! libc moderne. Ces valeurs sont donc calculees ici et empilees par
//! [`build_stack`].
//!
//! ## Ou sont charges les binaires
//!
//! Le noyau se reserve les creneaux PML4 bas ; l'espace utilisateur vit dans un
//! creneau dedie (cf. `kernel::vmm`). Un binaire PIE (`ET_DYN`), le cas normal
//! avec `musl-gcc -static-pie`, est charge a `USER_LOAD_BASE`. Un `ET_EXEC` est
//! accepte s'il a ete lie a l'interieur de ce creneau
//! (`-Wl,-Ttext-segment=0x400000000000`) ou dans la fenetre basse, quand le
//! demarrage l'a laissee au ring 3 (`memory::fenetre_basse`, UEFI). Ailleurs,
//! ses adresses fixes tomberaient sur des tables appartenant au noyau.

use alloc::string::String;
use alloc::vec::Vec;

use crate::kernel::vmm::{self, AddressSpace, PAGE_SIZE};

// --- Constantes du format ----------------------------------------------------

const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EM_X86_64: u16 = 62;

const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_PHDR: u32 = 6;
const PT_TLS: u32 = 7;
const PT_GNU_STACK: u32 = 0x6474_E551;

const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;

// --- Vecteur auxiliaire ------------------------------------------------------

pub const AT_NULL: u64 = 0;
pub const AT_IGNORE: u64 = 1;
pub const AT_PHDR: u64 = 3;
pub const AT_PHENT: u64 = 4;
pub const AT_PHNUM: u64 = 5;
pub const AT_PAGESZ: u64 = 6;
pub const AT_BASE: u64 = 7;
pub const AT_FLAGS: u64 = 8;
pub const AT_ENTRY: u64 = 9;
pub const AT_UID: u64 = 11;
pub const AT_EUID: u64 = 12;
pub const AT_GID: u64 = 13;
pub const AT_EGID: u64 = 14;
pub const AT_PLATFORM: u64 = 15;
pub const AT_HWCAP: u64 = 16;
pub const AT_CLKTCK: u64 = 17;
pub const AT_SECURE: u64 = 23;
pub const AT_RANDOM: u64 = 25;
pub const AT_HWCAP2: u64 = 26;
pub const AT_EXECFN: u64 = 31;
pub const AT_SYSINFO_EHDR: u64 = 33;

/// En-tete de programme lu depuis le fichier.
#[derive(Clone, Copy, Debug)]
pub struct ProgramHeader {
    pub kind: u32,
    pub flags: u32,
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub align: u64,
}

/// En-tete ELF utile au chargement.
#[derive(Clone, Debug)]
pub struct ElfHeader {
    pub kind: u16,
    pub entry: u64,
    pub phoff: u64,
    pub phentsize: u16,
    pub phnum: u16,
    pub headers: Vec<ProgramHeader>,
}

/// Resultat du chargement d'une image ELF.
#[derive(Clone, Debug)]
pub struct LoadedImage {
    /// Decalage applique aux adresses du fichier (0 pour un `ET_EXEC`).
    pub base: u64,
    /// Point d'entree effectif (`e_entry + base`).
    pub entry: u64,
    /// Adresse des `Phdr` telle que vue par le programme (`AT_PHDR`).
    pub phdr_addr: u64,
    pub phentsize: u64,
    pub phnum: u64,
    /// Premiere adresse libre apres l'image (depart du `brk`).
    pub end: u64,
    /// Chemin de l'interpreteur (`PT_INTERP`), si le binaire est dynamique.
    pub interp: Option<String>,
    /// Segment TLS (`PT_TLS`) : (adresse, taille fichier, taille memoire, alignement).
    pub tls: Option<(u64, u64, u64, u64)>,
}

fn read_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn read_u64(data: &[u8], offset: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[offset..offset + 8]);
    u64::from_le_bytes(bytes)
}

/// Taille totale des en-tetes de programme : la limite de Linux.
const TABLE_MAX: usize = 64 * 1024;
/// Chemin d'un `PT_INTERP` : la limite de Linux (`PATH_MAX`).
const INTERP_MAX: u64 = 4096;

/// Analyse l'en-tete ELF64 x86-64, sans ses en-tetes de programme. Rend aussi
/// la place de leur table dans le fichier, de taille bornee.
fn lit_entete(data: &[u8]) -> Result<(ElfHeader, core::ops::Range<usize>), &'static str> {
    if data.len() < 64 {
        return Err("fichier trop court pour un ELF64");
    }
    if data[0..4] != ELF_MAGIC {
        return Err("signature ELF absente");
    }
    if data[4] != ELFCLASS64 {
        return Err("ELF 32 bits non supporte (ELFCLASS64 attendu)");
    }
    if data[5] != ELFDATA2LSB {
        return Err("ELF gros-boutiste non supporte");
    }
    let kind = read_u16(data, 16);
    let machine = read_u16(data, 18);
    if machine != EM_X86_64 {
        return Err("architecture non supportee (x86-64 attendu)");
    }
    if kind != ET_EXEC && kind != ET_DYN {
        return Err("type ELF non executable (ET_EXEC ou ET_DYN attendu)");
    }

    let phoff = read_u64(data, 32);
    let phentsize = read_u16(data, 54);
    let phnum = read_u16(data, 56);
    if phentsize < 56 {
        return Err("taille d'en-tete de programme invalide");
    }
    let octets = phentsize as usize * phnum as usize;
    if octets > TABLE_MAX {
        return Err("trop d'en-tetes de programme");
    }
    let fin = (phoff as usize).checked_add(octets).ok_or("en-tetes de programme hors du fichier")?;
    Ok((ElfHeader { kind, entry: read_u64(data, 24), phoff, phentsize, phnum, headers: Vec::new() }, phoff as usize..fin))
}

/// Les en-tetes de programme, depuis leur table (bornee par `lit_entete`).
fn lit_table(table: &[u8], phentsize: u16) -> Vec<ProgramHeader> {
    table.chunks_exact(phentsize as usize).map(|p| ProgramHeader {
        kind: read_u32(p, 0),
        flags: read_u32(p, 4),
        offset: read_u64(p, 8),
        vaddr: read_u64(p, 16),
        filesz: read_u64(p, 32),
        memsz: read_u64(p, 40),
        align: read_u64(p, 48),
    }).collect()
}

/// Analyse un en-tete ELF64 x86-64 et ses en-tetes de programme.
pub fn parse(data: &[u8]) -> Result<ElfHeader, &'static str> {
    let (mut entete, table) = lit_entete(data)?;
    entete.headers = lit_table(data.get(table).ok_or("en-tetes de programme hors du fichier")?, entete.phentsize);
    Ok(entete)
}

/// Analyse un ELF sans charger son fichier complet.
pub fn parse_node(node: usize) -> Result<ElfHeader, &'static str> {
    let mut ehdr = [0u8; 64];
    if crate::fs::backing::read_at(node, 0, &mut ehdr) != ehdr.len() {
        return Err("fichier trop court pour un ELF64");
    }
    let (mut entete, table) = lit_entete(&ehdr)?;
    if table.end > crate::fs::backing::logical_len(node) {
        return Err("en-tetes de programme hors du fichier");
    }
    let mut octets = alloc::vec![0u8; table.len()];
    if crate::fs::backing::read_at(node, table.start, &mut octets) != octets.len() {
        return Err("lecture metadata ELF incomplete");
    }
    entete.headers = lit_table(&octets, entete.phentsize);
    Ok(entete)
}

/// BOUCHAUD_ELF_ABIME_V1 : tout ce que le chargement additionne ou reserve est
/// juge ici, avant la premiere allocation. Un fichier abime ou hostile est
/// refuse ; il n'arrete pas la machine. `total` : taille du fichier.
fn verifie_image(header: &ElfHeader, base: u64, total: u64) -> Result<(), &'static str> {
    for ph in &header.headers {
        let dans_le_fichier = ph.offset.checked_add(ph.filesz).is_some_and(|fin| fin <= total);
        match ph.kind {
            PT_LOAD => {
                verifie_segment(base.checked_add(ph.vaddr).ok_or("segment overflow")?, ph.memsz)?;
                if ph.filesz > ph.memsz || !dans_le_fichier {
                    return Err("segment PT_LOAD hors du fichier");
                }
            }
            PT_INTERP if ph.filesz > INTERP_MAX || !dans_le_fichier => return Err("PT_INTERP hors du fichier"),
            PT_TLS | PT_PHDR if base.checked_add(ph.vaddr).is_none() => return Err("segment overflow"),
            _ => {}
        }
    }
    // Une entree non canonique ferait fauter le retour vers le programme.
    // Jugee apres les segments, dont le refus dit quoi corriger.
    if !base.checked_add(header.entry).is_some_and(|entree| vmm::is_user_range(entree, 1)) {
        return Err("point d'entree hors de l'espace utilisateur");
    }
    Ok(())
}

/// Le segment `[start, start + memsz]` et les pages entieres qui le portent
/// sont-ils utilisateur ? (La borne de fin est incluse : le `brk` la suit.)
fn verifie_segment(start: u64, memsz: u64) -> Result<(), &'static str> {
    let page = start & !(PAGE_SIZE - 1);
    let octets = memsz.checked_add(start - page + 1).ok_or("segment overflow")?;
    if !vmm::is_user_range(page, octets) {
        return Err(if vmm::fenetre_basse_ouverte() {
            "segment hors de l'espace utilisateur"
        } else {
            "segment hors du creneau utilisateur, fenetre basse fermee (relier en PIE ou avec -Ttext-segment=0x400000000000)"
        });
    }
    Ok(())
}

/// Adresse des `Phdr` vue par le programme, sans `PT_PHDR` : celle du segment
/// qui porte `phoff`. `base + phoff` n'est juste que pour une image liee a
/// zero ; a adresse fixe, la libc lirait ses `Phdr` a 0x40.
fn adresse_phdr(header: &ElfHeader, base: u64) -> u64 {
    header.headers.iter()
        .find(|p| p.kind == PT_LOAD && p.offset <= header.phoff && header.phoff - p.offset < p.filesz)
        .map_or(base + header.phoff, |p| base + p.vaddr + (header.phoff - p.offset))
}

/// Transforme les PT_LOAD en promesses file-backed. Aucune frame n'est allouee.
pub fn load_node_lazy(
    node: usize,
    base_hint: u64,
    promises: &mut crate::kernel::vma::Carte,
) -> Result<LoadedImage, &'static str> {
    let header = parse_node(node)?;
    let base = if header.kind == ET_DYN { base_hint } else { 0 };
    let total = crate::fs::backing::logical_len(node) as u64;

    verifie_image(&header, base, total)?;

    let mut interp = None;
    let mut tls = None;
    let mut image_end = 0u64;
    let mut phdr_addr = 0u64;

    for ph in header.headers.iter() {
        match ph.kind {
            PT_INTERP => {
                let mut raw = alloc::vec![0u8; ph.filesz as usize];
                if crate::fs::backing::read_at(node, ph.offset as usize, &mut raw) != raw.len() {
                    return Err("PT_INTERP hors du fichier");
                }
                let text = raw.split(|&b| b == 0).next().unwrap_or(&raw);
                interp = Some(String::from_utf8_lossy(text).into_owned());
            }
            PT_TLS => {
                tls = Some((base + ph.vaddr, ph.filesz, ph.memsz, ph.align.max(1)));
            }
            PT_PHDR => {
                phdr_addr = base + ph.vaddr;
            }
            PT_LOAD => {
                if ph.memsz == 0 {
                    continue;
                }
                let vaddr = base + ph.vaddr;
                let page_start = vaddr & !(PAGE_SIZE - 1);
                let page_end = (vaddr + ph.memsz + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
                // Un segment inscriptible ET executable arrete le chargement.
                // Le laisser passer ici offrirait la page dont une injection a
                // besoin, avant meme que le programme demarre.
                let Some(drapeaux) = page_flags(ph.flags) else {
                    return Err("segment inscriptible et executable refuse (W^X)");
                };
                crate::kernel::vma::overlay(promises, crate::kernel::task::Promesse {
                    id: crate::kernel::vma::nouvelle_identite(),
                    debut: page_start,
                    fin: page_end,
                    drapeaux,
                    // BOUCHAUD_SERVICES_UNIQUES_V1 : le noeud CANONIQUE, pour
                    // que les noms d'un meme executable partagent ses pages.
                    backing: crate::kernel::task::PromesseBacking::File {
                        node: crate::fs::backing::canonique(node),
                        mapping_start: vaddr,
                        file_offset: ph.offset,
                        file_size: ph.filesz,
                    },
                });
                image_end = image_end.max(page_end);
            }
            PT_DYNAMIC | PT_GNU_STACK => {}
            _ => {}
        }
    }

    if image_end == 0 {
        return Err("aucun segment PT_LOAD chargeable");
    }
    if phdr_addr == 0 {
        phdr_addr = adresse_phdr(&header, base);
    }

    Ok(LoadedImage {
        base,
        entry: base + header.entry,
        phdr_addr,
        phentsize: header.phentsize as u64,
        phnum: header.phnum as u64,
        end: image_end,
        interp,
        tls,
    })
}

/// Traduit les droits `PF_*` d'un segment en drapeaux de table de pages.
///
/// Rend `None` pour un segment declare a la fois INSCRIPTIBLE et EXECUTABLE.
/// Aucune chaine de compilation moderne n'en emet : un binaire qui en porte
/// un a ete fabrique pour cela, et le charger reviendrait a offrir la page
/// dont une injection de code a besoin, avant meme que le programme demarre.
fn page_flags(flags: u32) -> Option<u64> {
    if crate::kernel::security::wx::segment_viole_wx(flags, PF_W, PF_X) {
        crate::serial_println!(
            "BOUCHAUD_WX_REFUSE_SEGMENT flags={:#x} raison=segment-inscriptible-et-executable",
            flags
        );
        return None;
    }
    let mut value = vmm::PTE_PRESENT | vmm::PTE_USER;
    if flags & PF_W != 0 {
        value |= vmm::PTE_WRITE;
    }
    if flags & PF_X == 0 {
        value |= vmm::PTE_NO_EXEC;
    }
    Some(value)
}

/// Charge une image ELF dans `space`.
///
/// `base_hint` sert de base de chargement pour un binaire PIE ; il est ignore
/// pour un `ET_EXEC`, qui impose ses adresses.
pub fn load(
    space: &mut AddressSpace,
    data: &[u8],
    base_hint: u64,
) -> Result<LoadedImage, &'static str> {
    let header = parse(data)?;
    let base = if header.kind == ET_DYN { base_hint } else { 0 };

    // Verifie que l'image tient dans le creneau utilisateur : un ET_EXEC lie
    // pour Linux (0x400000) tomberait sinon dans les tables du noyau.
    verifie_image(&header, base, data.len() as u64)?;

    let mut interp = None;
    let mut tls = None;
    let mut image_end = 0u64;
    let mut phdr_addr = 0u64;

    for ph in header.headers.iter() {
        match ph.kind {
            PT_INTERP => {
                let raw = &data[ph.offset as usize..][..ph.filesz as usize];
                let text = raw.split(|&b| b == 0).next().unwrap_or(raw);
                interp = Some(String::from_utf8_lossy(text).into_owned());
            }
            PT_TLS => {
                tls = Some((base + ph.vaddr, ph.filesz, ph.memsz, ph.align.max(1)));
            }
            PT_PHDR => {
                phdr_addr = base + ph.vaddr;
            }
            PT_LOAD => {
                if ph.memsz == 0 {
                    continue;
                }
                let vaddr = base + ph.vaddr;
                let page_start = vaddr & !(PAGE_SIZE - 1);
                let page_end = (vaddr + ph.memsz + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);

                // On mappe d'abord en ecriture pour pouvoir recopier le contenu,
                // les droits definitifs sont appliques ensuite.
                let writable = vmm::PTE_PRESENT | vmm::PTE_USER | vmm::PTE_WRITE;
                if !space.map_alloc_accounted(
                    page_start,
                    page_end - page_start,
                    writable,
                    vmm::ResidentKind::FilePrivate,
                ) {
                    return Err("memoire physique insuffisante pour le segment");
                }

                let file_start = ph.offset as usize;
                let file_end = file_start + ph.filesz as usize;
                if !space.write(vaddr, &data[file_start..file_end]) {
                    return Err("ecriture du segment impossible");
                }
                // `.bss` : la difference memsz - filesz doit etre a zero. Les
                // frames fraiches le sont deja, mais une page partiellement
                // recouverte par un autre segment ne l'est pas forcement.
                let bss_start = vaddr + ph.filesz;
                let bss_len = ph.memsz - ph.filesz;
                if bss_len > 0 {
                    let zeros = alloc::vec![0u8; core::cmp::min(bss_len as usize, 1 << 20)];
                    let mut written = 0u64;
                    while written < bss_len {
                        let chunk = core::cmp::min(zeros.len() as u64, bss_len - written);
                        space.write(bss_start + written, &zeros[..chunk as usize]);
                        written += chunk;
                        // POINT SUR DE PREEMPTION.
                        //
                        // Un `.bss` de plusieurs dizaines de mebioctets --
                        // Ladybird en a un -- se met a zero mebioctet par
                        // mebioctet, a l'interieur d'un seul `execve`. Sans ce
                        // point, la tache tient son coeur pendant toute la
                        // remise a zero : c'est precisement l'instant ou
                        // l'utilisateur vient de double-cliquer, donc celui ou
                        // le bureau doit rester vivant.
                        //
                        // L'espace d'adressage construit ici est celui du
                        // FUTUR processus, pas du notre : personne d'autre ne
                        // le regarde. Et `safe_point()` refuse de commuter si
                        // un verrou est tenu -- il ne peut rendre la main qu'a
                        // un moment ou elle etait deja rendable.
                        let _ = crate::kernel::scheduler::preempt::safe_point();
                    }
                }

                let Some(drapeaux) = page_flags(ph.flags) else {
                    return Err("segment inscriptible et executable refuse (W^X)");
                };
                if let Some(invalidation) = space.prepare_protect(
                    page_start,
                    page_end - page_start,
                    drapeaux,
                ) {
                    // L'espace ELF est encore inactif: execute() ne cible
                    // aucun CPU et n'attend donc jamais sous le borrow appelant.
                    invalidation.execute();
                }
                image_end = image_end.max(page_end);
            }
            PT_DYNAMIC | PT_GNU_STACK => {}
            _ => {}
        }
    }

    if image_end == 0 {
        return Err("aucun segment PT_LOAD chargeable");
    }

    if phdr_addr == 0 {
        phdr_addr = adresse_phdr(&header, base);
    }

    Ok(LoadedImage {
        base,
        entry: base + header.entry,
        phdr_addr,
        phentsize: header.phentsize as u64,
        phnum: header.phnum as u64,
        end: image_end,
        interp,
        tls,
    })
}

/// Description de la pile initiale a construire.
pub struct StackLayout<'a> {
    pub argv: &'a [String],
    pub envp: &'a [String],
    pub image: &'a LoadedImage,
    /// Base de chargement de `ld.so` (`AT_BASE`), 0 si binaire statique.
    pub interp_base: u64,
    pub uid: u32,
    pub gid: u32,
}

/// Construit la pile initiale du processus et renvoie le RSP de depart.
///
/// Disposition exigee par l'ABI System V a l'entree de `_start` :
///
/// ```text
///   [rsp]        argc
///   [rsp+8]      argv[0..argc]
///   ...          NULL
///   ...          envp[0..], NULL
///   ...          auxv (paires cle/valeur), AT_NULL
///   ...          chaines pointees ci-dessus
/// ```
pub fn build_stack(
    space: &mut AddressSpace,
    promesses: &mut crate::kernel::vma::Carte,
    layout: &StackLayout,
) -> Result<u64, &'static str> {
    let top = vmm::user_stack_top();
    let size = vmm::USER_STACK_SIZE;
    let flags = vmm::PTE_PRESENT | vmm::PTE_USER | vmm::PTE_WRITE | vmm::PTE_NO_EXEC;
    // BOUCHAUD_C24_LA_PILE_EST_PROMISE_ET_NON_ALLOUEE
    //
    // # Ce qui se passait, mesure
    //
    // Cette fonction allouait, projetait et mettait a zero les HUIT
    // MEBIOCTETS de la pile utilisateur, d'avance, a chaque `exec` :
    //
    //     SONDE_PILE alloc_us=52878 taille_kio=8192
    //     PERF_EXEC_PRET image=/toucher pid=9 duree_us=71769
    //                    espace_us=114 image_us=2852 pile_us=68801
    //
    // Cinquante-trois millisecondes sur les cinquante-quatre que coutait
    // l'exec d'un binaire de treize kibioctets. Le portage lance six
    // processus par navigateur : plus de trois cents millisecondes de
    // demarrage, entierement passees a mettre a zero de la memoire que
    // presque aucun programme ne touchera.
    //
    // # Pourquoi c'etait invisible
    //
    // Deux mille quarante-huit pages allouees d'un coup ne produisent ni
    // erreur, ni faute, ni ligne de journal. La seule trace etait un
    // demarrage lent -- que l'on attribuait au navigateur.
    //
    // # Ce qui se passe maintenant
    //
    // La pile est une PROMESSE `Zero`, comme tout `mmap` anonyme de ce noyau,
    // et le peuplement a la demande la sert page par page. Seule la fenetre
    // que CETTE fonction ecrit est projetee d'avance, parce que
    // `space.write()` ecrit par la vue noyau des tables et ne declenche donc
    // aucune faute : une page qu'elle toucherait sans qu'elle soit presente
    // serait une ecriture perdue, pas une faute reparable.
    //
    // La fenetre est CALCULEE et non devinee. Une constante genereuse serait
    // juste jusqu'au jour ou un environnement plus gros la depasserait -- et
    // ce jour-la, le defaut serait une pile silencieusement tronquee.
    // BOUCHAUD_C25_FENETRE_DE_PILE
    //
    // Le budget etait DEVINE : « 64 paires auxv » en dur, dans un calcul local.
    // Il est maintenant derive de la structure reellement ecrite -- les
    // longueurs des chaines et le nombre d'entrees auxv -- et le depassement
    // de `AUXV_MAX` est REFUSE plutot que silencieusement deborde.
    let argv_longueurs: Vec<usize> = layout.argv.iter().map(|a| a.len()).collect();
    let envp_longueurs: Vec<usize> = layout.envp.iter().map(|e| e.len()).collect();
    let besoin = crate::kernel::pile_initiale::fenetre(
        &argv_longueurs,
        &envp_longueurs,
        crate::kernel::pile_initiale::AUXV_MAX,
    );
    if !crate::kernel::pile_initiale::tient_dans(besoin, size) {
        return Err("arguments et environnement trop volumineux pour la pile");
    }
    if !space.map_alloc_accounted(
        top - besoin,
        besoin,
        flags,
        vmm::ResidentKind::Anonymous,
    ) {
        return Err("memoire physique insuffisante pour la pile utilisateur");
    }
    // La promesse couvre la pile ENTIERE, fenetre comprise. Les pages deja
    // projetees ne fauteront pas ; celles d'en dessous le feront, et
    // `mapping_token` doit alors trouver une region -- sans quoi la premiere
    // faute de pile tuerait le processus.
    crate::kernel::vma::remplace(
        promesses,
        crate::kernel::vma::Vma {
            id: crate::kernel::vma::nouvelle_identite(),
            debut: top - size,
            fin: top,
            drapeaux: flags,
            backing: crate::kernel::vma::Backing::Zero,
        },
    );

    // 1. Les chaines, en haut de la pile.
    //
    // `plus_basse` suit l'adresse la plus basse REELLEMENT ecrite. C'est elle
    // que la postcondition compare a la fenetre, en fin de fonction : le
    // calcul du budget est une majoration faite a la main, et le jour ou cette
    // fonction ecrira quelque chose que `pile_initiale` ne connait pas, c'est
    // cette comparaison-la qui le dira.
    let mut cursor = top - 16;
    let mut plus_basse = top;
    let push_bytes = |space: &mut AddressSpace, data: &[u8], cursor: &mut u64,
                      plus_basse: &mut u64| -> u64 {
        *cursor -= data.len() as u64;
        *cursor &= !0x7;
        space.write(*cursor, data);
        if *cursor < *plus_basse {
            *plus_basse = *cursor;
        }
        *cursor
    };

    // Comme Linux, placer les chaines contigues par adresses croissantes :
    // argv[0..argc], puis envp. libuv reecrit le titre du processus dans
    // cette plage. Des pointeurs decroissants font deborder son memset.
    // Les pointeurs restent alignes, seules les chaines perdent le bourrage.
    let mut chaines = |liste: &[String]| {
        let mut ptrs = Vec::with_capacity(liste.len());
        for chaine in liste.iter().rev() {
            cursor -= chaine.len() as u64 + 1;
            space.write(cursor, chaine.as_bytes());
            space.write(cursor + chaine.len() as u64, &[0]);
            ptrs.push(cursor);
        }
        ptrs.reverse();
        ptrs
    };
    let envp_ptrs = chaines(layout.envp);
    let argv_ptrs = chaines(layout.argv);
    plus_basse = plus_basse.min(cursor);

    // 16 octets aleatoires pour AT_RANDOM : la libc y puise son canari de pile
    // et la graine de son allocateur.
    let mut random = [0u8; 16];
    crate::net::security::tls::rng::fill(&mut random);
    let random_addr = push_bytes(space, &random, &mut cursor, &mut plus_basse);
    let platform_addr = push_bytes(space, b"x86_64\0", &mut cursor, &mut plus_basse);
    let execfn_addr = if let Some(first) = layout.argv.first() {
        let mut bytes = first.as_bytes().to_vec();
        bytes.push(0);
        push_bytes(space, &bytes, &mut cursor, &mut plus_basse)
    } else {
        platform_addr
    };

    let vdso_ehdr = crate::kernel::vdso::projette(space, promesses);

    // 2. Le vecteur auxiliaire.
    let mut auxv: Vec<(u64, u64)> = Vec::new();
    auxv.push((AT_PHDR, layout.image.phdr_addr));
    auxv.push((AT_PHENT, layout.image.phentsize));
    auxv.push((AT_PHNUM, layout.image.phnum));
    auxv.push((AT_PAGESZ, PAGE_SIZE));
    auxv.push((AT_BASE, layout.interp_base));
    auxv.push((AT_FLAGS, 0));
    auxv.push((AT_ENTRY, layout.image.entry));
    auxv.push((AT_UID, layout.uid as u64));
    auxv.push((AT_EUID, layout.uid as u64));
    auxv.push((AT_GID, layout.gid as u64));
    auxv.push((AT_EGID, layout.gid as u64));
    auxv.push((AT_SECURE, 0));
    auxv.push((AT_CLKTCK, crate::kernel::timer::TICKS_PER_SECOND));
    // CPUID leaf 1 EDX : les bits FPU/TSC/CMOV/MMX/FXSR/SSE/SSE2 que toute
    // libc x86-64 suppose presents.
    auxv.push((AT_HWCAP, 0x0783_FBFF));
    auxv.push((AT_HWCAP2, 0));
    auxv.push((AT_RANDOM, random_addr));
    auxv.push((AT_PLATFORM, platform_addr));
    auxv.push((AT_EXECFN, execfn_addr));
    // BOUCHAUD_VDSO_V1 : l'en-tete ELF du vDSO (0 s'il est absent : la libc
    // passe alors par l'instruction `syscall`).
    auxv.push((AT_SYSINFO_EHDR, vdso_ehdr));
    auxv.push((AT_NULL, 0));

    // BOUCHAUD_C25_FENETRE_DE_PILE : la liste auxv ne depasse pas son budget.
    //
    // REFUSER, et non tronquer. La fenetre a ete dimensionnee pour `AUXV_MAX`
    // entrees ; en ecrire davantage deborderait sous elle, et `space.write()`
    // ne fauterait pas -- il perdrait les octets. Le jour ou la liste grandit,
    // c'est ici qu'on l'apprend, et non en cherchant pourquoi une libc lit un
    // AT_RANDOM nul.
    if auxv.len() as u64 > crate::kernel::pile_initiale::AUXV_MAX {
        return Err("le vecteur auxiliaire depasse le budget de la fenetre de pile");
    }

    // 3. Le bloc argc/argv/envp/auxv, aligne sur 16 octets a l'entree de _start.
    let words = 1                       // argc
        + argv_ptrs.len() + 1           // argv + NULL
        + envp_ptrs.len() + 1           // envp + NULL
        + auxv.len() * 2; // auxv
    let mut rsp = cursor - (words as u64) * 8;
    rsp &= !0xF;

    let mut offset = rsp;
    let push_word = |space: &mut AddressSpace, value: u64, offset: &mut u64| {
        space.write(*offset, &value.to_le_bytes());
        *offset += 8;
    };

    push_word(space, argv_ptrs.len() as u64, &mut offset);
    for &ptr in argv_ptrs.iter() {
        push_word(space, ptr, &mut offset);
    }
    push_word(space, 0, &mut offset);
    for &ptr in envp_ptrs.iter() {
        push_word(space, ptr, &mut offset);
    }
    push_word(space, 0, &mut offset);
    for &(key, value) in auxv.iter() {
        push_word(space, key, &mut offset);
        push_word(space, value, &mut offset);
    }
    if rsp < plus_basse {
        plus_basse = rsp;
    }

    // LA POSTCONDITION.
    //
    // Le budget est une majoration faite a la main dans `pile_initiale`. Cette
    // comparaison est ce qui la rend sure : si cette fonction ecrit un jour
    // quelque chose que le calcul ne connait pas, l'exec ECHOUE au lieu de
    // rendre un processus dont l'environnement est silencieusement tronque.
    //
    // Elle arrive apres les ecritures et non avant, et c'est deliberé : la
    // seule facon de connaitre l'adresse la plus basse reellement ecrite est
    // de l'avoir ecrite. L'exec echoue alors proprement -- le processus n'a
    // pas encore commence -- la ou un environnement tronque tournerait.
    if !crate::kernel::pile_initiale::ecriture_dans_la_fenetre(plus_basse, top, besoin) {
        crate::kernel::dmesg::log_fmt(format_args!(
            "PILE_FENETRE_DEPASSEE besoin={} ecrit={} manque={}",
            besoin,
            top.saturating_sub(plus_basse),
            top.saturating_sub(plus_basse).saturating_sub(besoin),
        ));
        return Err("la pile initiale a debordé de la fenetre projetee");
    }

    Ok(rsp)
}

/// Resume lisible d'un binaire ELF (commande `elfinfo`).
pub fn describe(data: &[u8]) {
    match parse(data) {
        Err(message) => crate::println!("elfinfo: {}", message),
        Ok(header) => {
            crate::println!(
                "ELF64 x86-64, type {}",
                match header.kind {
                    ET_EXEC => "ET_EXEC (adresses fixes)",
                    ET_DYN => "ET_DYN (PIE / bibliotheque)",
                    _ => "?",
                }
            );
            crate::println!("  point d'entree : {:#x}", header.entry);
            crate::println!(
                "  {} en-tetes de programme ({} octets chacun)",
                header.phnum,
                header.phentsize
            );
            for ph in header.headers.iter() {
                let kind = match ph.kind {
                    PT_LOAD => "LOAD",
                    PT_DYNAMIC => "DYNAMIC",
                    PT_INTERP => "INTERP",
                    PT_PHDR => "PHDR",
                    PT_TLS => "TLS",
                    PT_GNU_STACK => "GNU_STACK",
                    _ => "autre",
                };
                let r = if ph.flags & PF_R != 0 { 'r' } else { '-' };
                let w = if ph.flags & PF_W != 0 { 'w' } else { '-' };
                let x = if ph.flags & PF_X != 0 { 'x' } else { '-' };
                crate::println!(
                    "  {:<9} {}{}{} vaddr={:#x} filesz={} memsz={}",
                    kind,
                    r,
                    w,
                    x,
                    ph.vaddr,
                    ph.filesz,
                    ph.memsz
                );
            }
            let interp = header.headers.iter().find(|p| p.kind == PT_INTERP);
            match interp {
                Some(ph) => {
                    let start = ph.offset as usize;
                    let end = (start + ph.filesz as usize).min(data.len());
                    let raw = &data[start..end];
                    let text = raw.split(|&b| b == 0).next().unwrap_or(raw);
                    crate::println!("  interpreteur : {}", String::from_utf8_lossy(text));
                    crate::println!("  -> binaire dynamique : necessite ld.so dans le RAMFS");
                }
                None => crate::println!("  binaire statique (aucun interpreteur requis)"),
            }
        }
    }
}
