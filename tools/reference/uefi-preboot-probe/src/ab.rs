//! BOUCHAUD_LOADER_AB_V1 -- the Bouchaud Loader's A/B decision.
//!
//! Order (§9 of the Atomic Platform mission), each step before the next:
//!
//!   read both META copies -> validate (CRC, structure, active slot Good)
//!   -> newest valid copy -> choose the slot (update-core)
//!   -> if a candidate attempt is consumed: WRITE the new record to the older
//!      copy, FLUSH, READ IT BACK and decode it
//!   -> only then load the second-stage loader FROM THE SLOT'S PARTITION.
//!
//! A candidate is never booted unless its consumed attempt is durable: if the
//! write, the flush or the read-back fails, the known-good active slot boots
//! instead. Two invalid copies never boot a guess: RECOVERY_REQUIRED.
//!
//! Partitions are found by Bouchaud GPT type on the disk this shim booted from
//! (same device path up to the partition node), never by number.

use alloc::vec;
use alloc::vec::Vec;

use bouchaud_update_core::echecs::{self, Avant};
use bouchaud_update_core::passage::{self, Passage, Raison};
use bouchaud_update_core::{self as uc, disque, Etat, Slot};
use uefi::proto::device_path::{DevicePath, DeviceType};
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::block::BlockIO;
use uefi::proto::media::partition::PartitionInfo;
use uefi::boot::{OpenProtocolAttributes, OpenProtocolParams, ScopedProtocol};
use uefi::proto::ProtocolPointer;
use uefi::{boot, Guid, Handle};

/// BOUCHAUD_PREBOOT_SANS_EXCLUSIF_V1 -- lire un protocole SANS deconnecter
/// personne.
///
/// `open_protocol_exclusive` demande l'attribut EXCLUSIVE : le firmware
/// DECONNECTE alors tout pilote qui tient ce protocole (DiskIo et le pilote
/// de partitions sur une partition USB, la console graphique sur le GOP...)
/// et ne le reconnecte jamais. Le prechargeur n'a besoin que de LIRE (et
/// d'ecrire META) : GET_PROTOCOL, comme un chargeur ordinaire. Premier
/// demarrage physique Trigkey : le chargeur suivant se figeait DANS
/// `ExitBootServices`, la ou le firmware demonte ses pilotes USB ; le chemin
/// historique (sans ces ouvertures) y passait.
pub fn ouvre<P: ProtocolPointer + ?Sized>(handle: Handle) -> uefi::Result<ScopedProtocol<P>> {
    unsafe {
        boot::open_protocol::<P>(
            OpenProtocolParams { handle, agent: boot::image_handle(), controller: None },
            OpenProtocolAttributes::GetProtocol,
        )
    }
}

/// The operator's choice at the boot prompt: R asks for RECOVERY.
#[derive(Clone, Copy, Default)]
pub struct Mode { pub recovery: bool }

pub enum Decision {
    /// No META partition on this disk: the pre-A/B layout, unchanged.
    Legacy,
    /// `passage` is what the kernel receives (BOUCHAUD_BOOT_HANDOFF_V1).
    /// `recovery`: the partition is the RECOVERY system, not a slot.
    Boot { slot: Slot, partition: Handle, raison: &'static str, passage: Passage, recovery: bool },
    RecoveryRequired(&'static str),
}

type Prefixe = Vec<(u8, u8, Vec<u8>)>;

/// The device path of a partition handle without its MEDIA nodes: the disk.
fn disque_de(handle: Handle) -> Option<Prefixe> {
    let dp = ouvre::<DevicePath>(handle).ok()?;
    let mut out = Vec::new();
    for node in dp.node_iter() {
        if node.device_type() == DeviceType::MEDIA { break; }
        out.push((node.device_type().0, node.sub_type().0, node.data().to_vec()));
    }
    Some(out)
}

fn type_gpt(handle: Handle) -> Option<Guid> {
    let info = ouvre::<PartitionInfo>(handle).ok()?;
    info.gpt_partition_entry().map(|e| e.partition_type_guid.0)
}

/// Unique partition GUID, in GPT on-disk byte order.
fn unique_gpt(handle: Handle) -> [u8; 16] {
    let Ok(info) = ouvre::<PartitionInfo>(handle) else { return [0; 16] };
    info.gpt_partition_entry().map(|e| e.unique_partition_guid.to_bytes()).unwrap_or([0; 16])
}

fn guid(t: disque::TypeGuid) -> Option<Guid> { Guid::try_parse(t.texte).ok() }

struct Partitions { meta: Option<Handle>, a: Option<Handle>, b: Option<Handle>, recovery: Option<Handle> }

fn trouve_partitions() -> Option<Partitions> {
    let moi = ouvre::<LoadedImage>(boot::image_handle()).ok()?;
    let disque = disque_de(moi.device()?)?;
    drop(moi);
    let (gm, ga, gb) = (guid(disque::TYPE_META)?, guid(disque::TYPE_SLOT_A)?, guid(disque::TYPE_SLOT_B)?);
    let gr = guid(disque::TYPE_RECOVERY)?;
    let mut p = Partitions { meta: None, a: None, b: None, recovery: None };
    for h in boot::find_handles::<PartitionInfo>().ok()? {
        if disque_de(h).as_ref() != Some(&disque) { continue; }
        match type_gpt(h) {
            Some(t) if t == gm => p.meta = Some(h),
            Some(t) if t == ga => p.a = Some(h),
            Some(t) if t == gb => p.b = Some(h),
            Some(t) if t == gr => p.recovery = Some(h),
            _ => {}
        }
    }
    Some(p)
}

/// Reads the two copies: (block size, copy0 block, copy1 block).
fn lit_copies(meta: Handle) -> Option<(usize, Vec<u8>, Vec<u8>)> {
    let bio = ouvre::<BlockIO>(meta).ok()?;
    let media = bio.media();
    let taille = media.block_size() as usize;
    if taille < uc::OCTETS || media.last_block() < 1 { return None; }
    let mut c0 = vec![0u8; taille];
    let mut c1 = vec![0u8; taille];
    bio.read_blocks(media.media_id(), 0, &mut c0).ok()?;
    bio.read_blocks(media.media_id(), 1, &mut c1).ok()?;
    Some((taille, c0, c1))
}

/// Persist `e` into the older copy, flush, read back. True only if the
/// re-read record is exactly `e`.
fn persiste(meta: Handle, e: &uc::Enregistrement) -> bool {
    let Some((_, c0, c1)) = lit_copies(meta) else { return false };
    let i = uc::copie_a_ecrire(&c0[..uc::OCTETS], &c1[..uc::OCTETS]);
    let mut bloc = if i == 0 { c0 } else { c1 };
    bloc[..uc::OCTETS].copy_from_slice(&uc::encode(e));
    {
        let Ok(mut bio) = ouvre::<BlockIO>(meta) else { return false };
        let media_id = bio.media().media_id();
        if bio.write_blocks(media_id, i as u64, &bloc).is_err() { return false; }
        if bio.flush_blocks().is_err() { return false; }
    }
    let Some((_, r0, r1)) = lit_copies(meta) else { return false };
    let relu = if i == 0 { r0 } else { r1 };
    uc::decode(&relu[..uc::OCTETS]).as_ref() == Some(e)
}

/// Unconfirmed boots of the active slot (META block 2). Unreadable -> 0.
fn lit_compteur(meta: Handle) -> u32 {
    let Ok(bio) = ouvre::<BlockIO>(meta) else { return 0 };
    let media = bio.media();
    if media.last_block() < echecs::BLOC { return 0; }
    let mut b = vec![0u8; media.block_size() as usize];
    if bio.read_blocks(media.media_id(), echecs::BLOC, &mut b).is_err() { return 0; }
    echecs::decode(&b)
}

/// Write the counter durably (write + flush). Best effort: failing to count
/// must not stop a good system from booting.
fn ecrit_compteur(meta: Handle, n: u32) -> bool {
    let Ok(mut bio) = ouvre::<BlockIO>(meta) else { return false };
    let media_id = bio.media().media_id();
    if bio.media().last_block() < echecs::BLOC { return false; }
    let mut b = vec![0u8; bio.media().block_size() as usize];
    b[..echecs::OCTETS].copy_from_slice(&echecs::encode(n));
    bio.write_blocks(media_id, echecs::BLOC, &b).is_ok() && bio.flush_blocks().is_ok()
}

/// The operator's key within the boot window (BOUCHAUD_RECOVERY_FENETRE_MS,
/// 1 s): R or r asks for RECOVERY.
pub fn lit_mode() -> Mode {
    use uefi::proto::console::text::Key;
    let mut m = Mode::default();
    for _ in 0..20 {
        let k = uefi::system::with_stdin(|stdin| stdin.read_key());
        if let Ok(Some(Key::Printable(c))) = k {
            if matches!(char::from(c), 'r' | 'R') { m.recovery = true; }
        }
        boot::stall(core::time::Duration::from_millis(50));
    }
    m
}

fn boot_id(sequence: u64) -> u64 {
    // Per-boot identity, not a secret: TSC mixed with the record sequence.
    let tsc = unsafe { core::arch::x86_64::_rdtsc() };
    tsc ^ sequence.rotate_left(32) ^ 0xB0AB_0000_0000_0000
}

pub fn decide(journal: &mut alloc::string::String, mode: Mode) -> Decision {
    use core::fmt::Write as _;
    let Some(p) = trouve_partitions() else { return Decision::Legacy };
    let Some(meta) = p.meta else { return Decision::Legacy };
    let handle_de = |s: Slot| match s { Slot::A => p.a, Slot::B => p.b };
    let unique = unique_gpt(meta);
    // RECOVERY when it exists; otherwise stop (fail closed, never a guess).
    let recovery = |raison: Raison, motif: &'static str, e: Option<&uc::Enregistrement>| -> Decision {
        match p.recovery {
            Some(h) => {
                let slot = e.map(|e| e.actif).unwrap_or(Slot::A);
                let sequence = e.map(|e| e.sequence).unwrap_or(0);
                let passage = Passage { slot, raison, essais_restants: 0, sequence_meta: sequence,
                                        boot_id: boot_id(sequence), meta_unique: unique };
                Decision::Boot { slot, partition: h, raison: motif, passage, recovery: true }
            }
            None => Decision::RecoveryRequired(motif),
        }
    };
    let demande = mode.recovery;
    let lu = lit_copies(meta);
    let e = lu.as_ref().and_then(|(_, c0, c1)| uc::selectionne(&c0[..uc::OCTETS], &c1[..uc::OCTETS]));
    if demande {
        let _ = writeln!(journal, "ab.recovery demandee=touche");
        return recovery(Raison::RecoveryDemandee, "demandee", e.as_ref());
    }
    let Some(e) = e else {
        return recovery(Raison::RecoveryRequise,
                        if lu.is_none() { "meta_illisible" } else { "deux_copies_invalides" }, None);
    };
    let _ = writeln!(journal, "ab.lu sequence={} actif={:?} a={:?} b={:?}",
                     e.sequence, e.actif, e.slot(Slot::A).etat, e.slot(Slot::B).etat);
    let (slot, apres) = e.choisit_boot();
    let mut raison = Raison::Actif;
    let mut choisi = slot;
    let mut sur_disque = e;
    if apres != e {
        if persiste(meta, &apres) {
            sur_disque = apres;
            raison = if slot != e.actif { Raison::CandidatEssaiConsomme } else { Raison::RollbackCandidatEpuise };
        } else if slot != e.actif {
            // Never boot a candidate whose consumed attempt is not durable.
            choisi = e.actif;
            raison = Raison::PersistanceImpossibleReplieActif;
        } else {
            raison = Raison::RollbackNonPersiste;
        }
    }
    // BOUCHAUD_ECHECS_REPETES_V1: a broken ACTIVE slot is not booted forever.
    let compteur = lit_compteur(meta);
    match echecs::avant_boot(compteur, raison == Raison::Actif, raison == Raison::RollbackCandidatEpuise) {
        Avant::Recovery => {
            let _ = writeln!(journal, "ab.echecs_repetes compteur={}", compteur);
            return recovery(Raison::RecoveryEchecsRepetes, "echecs_repetes", Some(&sur_disque));
        }
        Avant::Ecrire(n) => {
            if n != compteur { let _ = ecrit_compteur(meta, n); }
            let _ = writeln!(journal, "ab.echecs compteur={}", n);
        }
    }
    let essais_restants = match sur_disque.slot(choisi).etat { Etat::Candidat { essais } => essais, _ => 0 };
    let passage = Passage { slot: choisi, raison, essais_restants, sequence_meta: sur_disque.sequence,
                            boot_id: boot_id(sur_disque.sequence), meta_unique: unique };
    match handle_de(choisi) {
        Some(h) => Decision::Boot { slot: choisi, partition: h, raison: raison.texte(), passage, recovery: false },
        None => recovery(Raison::RecoveryRequise, "partition_du_slot_absente", Some(&sur_disque)),
    }
}

/// Leaves the handoff in one page of EfiACPIReclaimMemory (passage::TYPE_MEMOIRE,
/// BOUCHAUD_PASSAGE_TYPE_STANDARD_V1). The page survives ExitBootServices and
/// is reported to the kernel as an unknown UEFI region, which the kernel scans
/// for exactly one valid record. Every valid record already present in that
/// memory (a previous boot's, kept across a warm reset) is erased first.
/// Best effort: a kernel that finds no handoff never commits health.
// Le type deposé ici est celui que le noyau cherche (update-core) : une
// divergence ne compile pas.
const _: () = assert!(uefi::boot::MemoryType::ACPI_RECLAIM.0 == passage::TYPE_MEMOIRE);
pub fn depose_passage(p: &Passage) -> bool {
    efface_passages_perimes();
    let Ok(page) = boot::allocate_pages(
        boot::AllocateType::AnyPages,
        uefi::boot::MemoryType::ACPI_RECLAIM,
        1,
    ) else { return false };
    let o = passage::encode(p);
    // UEFI identity-maps memory while boot services run.
    unsafe {
        core::ptr::write_bytes(page.as_ptr(), 0, 4096);
        core::ptr::copy_nonoverlapping(o.as_ptr(), page.as_ptr(), o.len());
    }
    true
}

/// Erases the first bytes of every page of handoff-type memory that holds a
/// VALID record (magic + CRC + zero padding): only a previous boot's handoff
/// can match, never a firmware ACPI table. Nothing else is written.
fn efface_passages_perimes() {
    use uefi::mem::memory_map::MemoryMap as _;
    let Ok(carte) = boot::memory_map(uefi::boot::MemoryType::LOADER_DATA) else { return };
    for d in carte.entries() {
        if d.ty.0 != passage::TYPE_MEMOIRE { continue; }
        for i in 0..d.page_count {
            let adresse = d.phys_start + i * passage::PAGE;
            let octets = unsafe { core::slice::from_raw_parts_mut(adresse as *mut u8, passage::OCTETS) };
            if passage::decode(octets).is_some() {
                octets.fill(0);
            }
        }
    }
}
