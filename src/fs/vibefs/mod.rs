//! BOUCHAUD_VIBEFS_V1 -- vibe-fs (vibeOS, MIT) dans Bouchaud OS.
//!
//! Le systeme de fichiers lui-meme est le crate amont, importe tel quel dans
//! `third_party/vibeos/fs` (provenance : `third_party/vibeos/fs/PROVENANCE.md`).
//! Ce module n'en contient que l'ADAPTATION :
//!
//! * [`borne`] (pur, teste sur l'hote) : le volume borne a UNE partition et la
//!   regle « pas d'ecriture sans vidange reelle » ;
//! * ici : le disque vu par la couche bloc (`drivers::bloc`), la recherche de
//!   la partition, l'horloge du noyau, le volume monte et la commande
//!   `vibefs` du shell ;
//! * le branchement au VFS : tant qu'il est monte, le volume est servi en
//!   LECTURE sous [`POINT_VFS`] (`/donnees`) par la table de montages
//!   (`kernel::fd::montages`), a cote du RAMFS et de la persistance
//!   existante, qu'il ne remplace pas.
//!
//! # Ou vibe-fs a le droit d'ecrire
//!
//! Sur UNE partition GPT dont le TYPE est [`gpt::TYPE_VIBEFS_BOUCHAUD`], et
//! nulle part ailleurs. Aucun disque ne porte ce type par hasard : il faut
//! l'avoir pose deliberement (banc QEMU : `tools/ci/fabrique-disque-gpt.py
//! --type vibefs`). Deux partitions de ce type -- sur un ou plusieurs disques --
//! et rien n'est retenu. Formater une partition qui porte deja quelque chose
//! (vibe-fs ou autre) exige `--ecrase`.
//!
//! Les protections existantes s'appliquent en dessous, inchangees : dans une
//! image `cle-usb-test`, une ecriture vers un disque interne est refusee par
//! le pilote (`drivers::ecriture_interne`), et vibe-fs n'en voit qu'une erreur
//! d'entree-sortie.
//!
//! # Concurrence
//!
//! `Fs` n'a aucun verrou interne (contrat amont) : le volume monte vit derriere
//! UN verrou dormant ([`SleepMutex`]), le pilote pouvant attendre son
//! achevement.

pub mod borne;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use crate::drivers::bloc::{self, Volume, VOLUMES_MAX};
use crate::fs::gpt::{self, Support};
use crate::kernel::sync::SleepMutex;

use borne::{Candidate, Disque, VolumeBorne};
use vibe_fs::{FormatOptions, Fs, Kind, MountOptions, Probe};

/// Cache de blocs du volume monte (amont : 4 Mio par defaut, 128 Kio minimum).
const CACHE_OCTETS: usize = 1 << 20;

/// Point de montage dans le VFS.
pub const POINT_VFS: &str = "/donnees";

/// Plus gros fichier servi au VFS : l'ouverture rend un instantane complet
/// (semantique `Ouverture::Contenu`).
const VFS_FICHIER_MAX: u64 = 16 << 20;

/// Plus long contenu qu'une lecture affiche en clair.
const AFFICHAGE_MAX: usize = 4096;

/// Un volume de la couche bloc, vu comme un disque entier.
pub struct DisqueBloc {
    volume: Volume,
}

impl Disque for DisqueBloc {
    fn taille_bloc(&self) -> usize {
        bloc::descripteur(self.volume).taille_bloc
    }
    fn blocs(&self) -> u64 {
        bloc::descripteur(self.volume).blocs
    }
    fn vidange_reelle(&self) -> bool {
        bloc::descripteur(self.volume).vidange_reelle
    }
    fn lit(&self, lba: u64, blocs: usize, sortie: &mut [u8]) -> bool {
        bloc::lit(self.volume, lba, blocs, sortie).blocs() == blocs
    }
    fn ecrit(&self, lba: u64, blocs: usize, donnees: &[u8]) -> bool {
        bloc::ecrit(self.volume, lba, blocs, donnees).blocs() == blocs
    }
    fn vidange(&self) -> bool {
        bloc::vidange(self.volume)
    }
}

/// Lecture SEULE de la table GPT d'un volume : `ecrit` refuse toujours.
struct LecteurGpt {
    volume: Volume,
    taille_bloc: usize,
    blocs: u64,
}

impl Support for LecteurGpt {
    fn taille_bloc(&self) -> usize {
        self.taille_bloc
    }
    fn blocs(&self) -> u64 {
        self.blocs
    }
    fn lit(&mut self, lba: u64, sortie: &mut [u8]) -> bool {
        let n = sortie.len() / self.taille_bloc;
        n != 0 && bloc::lit(self.volume, lba, n, sortie).blocs() == n
    }
    fn ecrit(&mut self, _lba: u64, _donnees: &[u8]) -> bool {
        false
    }
}

/// La partition vibe-fs retenue.
#[derive(Clone, Copy, Debug)]
pub struct Emplacement {
    pub volume: Volume,
    pub premier: u64,
    pub dernier: u64,
}

/// Toutes les partitions de tous les volumes presents, avec leur volume.
fn partitions() -> Vec<(Volume, Candidate)> {
    let mut sortie = Vec::new();
    for i in 0..VOLUMES_MAX {
        let volume = Volume(i as u8);
        let d = bloc::descripteur(volume);
        if d.blocs < 3 || d.taille_bloc < 512 {
            continue;
        }
        let mut lecteur = LecteurGpt { volume, taille_bloc: d.taille_bloc, blocs: d.blocs };
        if let Ok((table, _degradee)) = gpt::lit_table(&mut lecteur) {
            for p in table {
                sortie.push((volume, Candidate {
                    type_guid: p.type_guid.octets(),
                    premier: p.premier,
                    dernier: p.dernier,
                }));
            }
        }
    }
    sortie
}

/// La partition vibe-fs, si elle est unique sur l'ensemble des disques.
pub fn trouve() -> Result<Emplacement, &'static str> {
    debug_assert_eq!(gpt::TYPE_VIBEFS_BOUCHAUD.octets(), borne::TYPE_VIBEFS_OCTETS);
    let toutes = partitions();
    let candidates: Vec<Candidate> = toutes.iter().map(|(_, c)| *c).collect();
    let i = borne::choisit(&candidates).map_err(|c| c.nom())?;
    let (volume, c) = toutes[i];
    Ok(Emplacement { volume, premier: c.premier, dernier: c.dernier })
}

fn ouvre(e: Emplacement, ecriture: bool) -> Result<VolumeBorne<DisqueBloc>, &'static str> {
    VolumeBorne::ouvre(DisqueBloc { volume: e.volume }, e.premier, e.dernier, ecriture)
        .map_err(|r| r.nom())
}

fn horloge() -> vibe_fs::Clock {
    Box::new(crate::kernel::abi::realtime_ns)
}

// --- Le volume monte ----------------------------------------------------------

struct Monte {
    fs: Fs<VolumeBorne<DisqueBloc>>,
    emplacement: Emplacement,
}

static MONTE: SleepMutex<Option<Monte>> = SleepMutex::new(None);

fn nom_erreur(e: vibe_fs::Error) -> &'static str {
    use vibe_fs::Error as E;
    match e {
        E::NotFound => "introuvable",
        E::Exists => "existe",
        E::NotDir => "pas-un-dossier",
        E::IsDir => "est-un-dossier",
        E::NotEmpty => "dossier-non-vide",
        E::NoSpace => "plus-de-place",
        E::NameTooLong => "nom-trop-long",
        E::InvalidName => "nom-invalide",
        E::Invalid => "argument-invalide",
        E::FileTooLarge => "fichier-trop-grand",
        E::Corrupt => "corrompu",
        E::ReadOnly => "lecture-seule",
        E::Io => "entree-sortie",
        E::Unsupported => "non-gere",
        E::Poisoned => "transaction-empoisonnee",
    }
}

fn echec(op: &str, raison: &str) -> i32 {
    println!("VIBEFS_ECHEC op={} raison={}", op, raison);
    1
}

/// Formate la partition vibe-fs. Refuse si un volume est monte, si la
/// partition porte deja quelque chose sans `--ecrase`, ou si le peripherique
/// ne sait pas vider son cache.
pub fn formate(ecrase: bool) -> Result<Emplacement, &'static str> {
    if MONTE.lock().is_some() {
        return Err("deja-monte");
    }
    let e = trouve()?;
    let dev = ouvre(e, true)?;
    match vibe_fs::probe(&dev).map_err(nom_erreur)? {
        Probe::Blank => {}
        Probe::VibeFs | Probe::Other if ecrase => {}
        Probe::VibeFs => return Err("deja-formate-sans---ecrase"),
        Probe::Other => return Err("partition-non-vide-sans---ecrase"),
    }
    let mut graine = [0u8; 8];
    crate::net::security::tls::rng::fill(&mut graine);
    let opts = FormatOptions {
        blocks: None,
        uuid: u64::from_le_bytes(graine),
        time: crate::kernel::abi::realtime_ns(),
    };
    vibe_fs::format(&dev, &opts).map_err(nom_erreur)?;
    Ok(e)
}

/// Monte la partition vibe-fs (en ecriture sauf `lecture_seule`).
pub fn monte(lecture_seule: bool) -> Result<(), &'static str> {
    let mut garde = MONTE.lock();
    if garde.is_some() {
        return Err("deja-monte");
    }
    let e = trouve()?;
    let dev = ouvre(e, !lecture_seule)?;
    let opts = MountOptions { read_only: lecture_seule, cache_bytes: CACHE_OCTETS, clock: Some(horloge()) };
    let fs = Fs::mount(dev, opts).map_err(nom_erreur)?;
    *garde = Some(Monte { fs, emplacement: e });
    crate::kernel::fd::montages().monte(POINT_VFS, &VFS);
    Ok(())
}

/// Retire le volume monte, et son point du VFS.
fn retire() -> Option<Monte> {
    let m = MONTE.lock().take()?;
    crate::kernel::fd::montages().demonte(POINT_VFS);
    Some(m)
}

/// Demonte : commit (sync) puis rend le peripherique.
pub fn demonte() -> Result<u64, &'static str> {
    let Some(m) = retire() else { return Err("non-monte") };
    let seq = m.fs.statfs().seq;
    let dev = m.fs.unmount().map_err(nom_erreur)?;
    if dev.hors_bornes() != 0 {
        return Err("requete-hors-partition");
    }
    Ok(seq)
}

/// Execute `f` sur le volume monte.
pub fn avec<R>(f: impl FnOnce(&mut Fs<VolumeBorne<DisqueBloc>>) -> Result<R, &'static str>) -> Result<R, &'static str> {
    let mut garde = MONTE.lock();
    let Some(m) = garde.as_mut() else { return Err("non-monte") };
    f(&mut m.fs)
}

// --- Le branchement au VFS ----------------------------------------------------

/// vibe-fs vu par la table de montages : lecture seule, fichiers servis en
/// instantane, repertoires listes a l'ouverture. Rien monte : `None`, et la
/// resolution retombe sur le RAMFS.
struct VfsVibe;
static VFS: VfsVibe = VfsVibe;

fn chemin_absolu(relatif: &str) -> String {
    let mut c = String::from("/");
    c.push_str(relatif.trim_start_matches('/'));
    c
}

impl<O> crate::fs::vfs::SystemeFichiers<O> for VfsVibe {
    fn nom(&self) -> &'static str {
        "vibefs"
    }

    fn ouvre(&self, relatif: &str) -> Option<crate::fs::vfs::Ouverture<O>> {
        let chemin = chemin_absolu(relatif);
        avec(|fs| {
            let ino = fs.resolve(&chemin).map_err(nom_erreur)?;
            let s = fs.stat(ino).map_err(nom_erreur)?;
            if s.kind == Kind::Dir || s.size > VFS_FICHIER_MAX {
                // Un repertoire : `liste` le sert.
                return Err("pas-un-fichier-servi");
            }
            fs.read_file(&chemin).map_err(nom_erreur)
        })
        .ok()
        .map(crate::fs::vfs::Ouverture::Contenu)
    }

    fn liste(&self, relatif: &str) -> Option<Vec<crate::fs::vfs::Entree>> {
        let chemin = chemin_absolu(relatif);
        avec(|fs| {
            let ino = fs.resolve(&chemin).map_err(nom_erreur)?;
            let entrees = fs.read_dir(ino).map_err(nom_erreur)?;
            Ok(entrees
                .iter()
                .map(|e| match e.kind {
                    Kind::Dir => crate::fs::vfs::Entree::dossier(e.name()),
                    Kind::File => crate::fs::vfs::Entree::fichier(e.name()),
                })
                .collect())
        })
        .ok()
    }
}

// --- La commande du shell -----------------------------------------------------

const AIDE: &str = "\
vibefs etat | partitions
vibefs formate [--ecrase]        formate la partition GPT de type vibe-fs
vibefs monte [lecture]           monte (ecriture par defaut)
vibefs demonte | sync | fsck
vibefs mkdir <chemin>
vibefs ecris <chemin> <texte>    cree ou remplace le fichier
vibefs ajoute <chemin> <texte>   ecrit a la fin du fichier
vibefs modifie <chemin> <decalage> <texte>
vibefs motif <chemin> <octets>   fichier de <octets> octets ((i*7) mod 256)
vibefs lis <chemin> | ls [chemin] | rm <chemin>
vibefs vfs <chemin>              lit /donnees/<chemin> par le chemin d'open(2)";

/// `vibefs <sous-commande> ...` : `line` est la ligne complete (pour le texte
/// a ecrire, qui peut contenir des espaces).
pub fn commande(line: &str, argc: usize, argv: &[&str; 12]) -> i32 {
    let sous = if argc >= 2 { argv[1] } else { "aide" };
    let arg = |i: usize| if argc > i { Some(argv[i]) } else { None };
    match sous {
        "aide" | "help" => {
            println!("{}", AIDE);
            0
        }
        "etat" => etat(),
        "partitions" => {
            let toutes = partitions();
            for (v, c) in &toutes {
                let vibe = c.type_guid == borne::TYPE_VIBEFS_OCTETS;
                println!(
                    "VIBEFS_PARTITION volume={} premier={} dernier={} vibefs={}",
                    v.0, c.premier, c.dernier, vibe as u8
                );
            }
            match trouve() {
                Ok(e) => println!("VIBEFS_PARTITION_RETENUE volume={} premier={} dernier={}", e.volume.0, e.premier, e.dernier),
                Err(r) => println!("VIBEFS_PARTITION_RETENUE aucune raison={}", r),
            }
            0
        }
        "formate" => {
            let ecrase = arg(2) == Some("--ecrase");
            match formate(ecrase) {
                Ok(e) => {
                    let d = bloc::descripteur(e.volume);
                    println!(
                        "VIBEFS_FORMATE_OK volume={} pilote={} premier={} dernier={} secteurs={} vidange_reelle={}",
                        e.volume.0, d.nom, e.premier, e.dernier, e.dernier - e.premier + 1, d.vidange_reelle as u8
                    );
                    0
                }
                Err(r) => echec("formate", r),
            }
        }
        "monte" => {
            let lecture = arg(2) == Some("lecture");
            match monte(lecture) {
                Ok(()) => {
                    let _ = avec(|fs| {
                        let s = fs.statfs();
                        println!(
                            "VIBEFS_MONTE_OK mode={} seq={} blocs={} libres={} uuid={:#x}",
                            if fs.is_read_only() { "lecture" } else { "ecriture" },
                            s.seq, s.total_blocks, s.free_blocks, s.uuid
                        );
                        Ok(())
                    });
                    0
                }
                Err(r) => echec("monte", r),
            }
        }
        "demonte" => match demonte() {
            Ok(seq) => {
                println!("VIBEFS_DEMONTE_OK seq={}", seq);
                0
            }
            Err(r) => echec("demonte", r),
        },
        "sync" => match avec(|fs| {
            fs.sync().map_err(nom_erreur)?;
            Ok(fs.statfs().seq)
        }) {
            Ok(seq) => {
                println!("VIBEFS_SYNC_OK seq={}", seq);
                0
            }
            Err(r) => echec("sync", r),
        },
        "fsck" => fsck(),
        "mkdir" => {
            let Some(chemin) = arg(2) else { return echec("mkdir", "usage") };
            match avec(|fs| fs.mkdir_all(chemin).map_err(nom_erreur)) {
                Ok(ino) => {
                    println!("VIBEFS_MKDIR_OK chemin={} ino={}", chemin, ino);
                    0
                }
                Err(r) => echec("mkdir", r),
            }
        }
        "ecris" | "ajoute" => {
            let Some(chemin) = arg(2) else { return echec(sous, "usage") };
            let texte = crate::shell::remainder_after_tokens(line, 3);
            let ajout = sous == "ajoute";
            match avec(|fs| ecrit(fs, chemin, None, ajout, texte.as_bytes())) {
                Ok((taille, ino)) => {
                    println!("VIBEFS_ECRIT_OK op={} chemin={} ino={} taille={}", sous, chemin, ino, taille);
                    0
                }
                Err(r) => echec(sous, r),
            }
        }
        "modifie" => {
            let (Some(chemin), Some(decalage)) = (arg(2), arg(3).and_then(|d| d.parse::<u64>().ok())) else {
                return echec("modifie", "usage");
            };
            let texte = crate::shell::remainder_after_tokens(line, 4);
            match avec(|fs| ecrit(fs, chemin, Some(decalage), false, texte.as_bytes())) {
                Ok((taille, ino)) => {
                    println!("VIBEFS_ECRIT_OK op=modifie chemin={} ino={} taille={}", chemin, ino, taille);
                    0
                }
                Err(r) => echec("modifie", r),
            }
        }
        // Un fichier assez gros pour sortir du stockage en ligne (1 Kio) et
        // exercer les extents de donnees ; le banc connait le motif.
        "motif" => {
            let (Some(chemin), Some(octets)) = (arg(2), arg(3).and_then(|d| d.parse::<usize>().ok())) else {
                return echec("motif", "usage");
            };
            if octets > 64 << 20 {
                return echec("motif", "trop-grand");
            }
            let donnees: Vec<u8> = (0..octets).map(|i| (i * 7 % 256) as u8).collect();
            match avec(|fs| ecrit(fs, chemin, None, false, &donnees)) {
                Ok((taille, ino)) => {
                    println!("VIBEFS_ECRIT_OK op=motif chemin={} ino={} taille={}", chemin, ino, taille);
                    0
                }
                Err(r) => echec("motif", r),
            }
        }
        "lis" => {
            let Some(chemin) = arg(2) else { return echec("lis", "usage") };
            match avec(|fs| fs.read_file(chemin).map_err(nom_erreur)) {
                Ok(octets) => {
                    println!(
                        "VIBEFS_LU chemin={} octets={} fnv={:016x}",
                        chemin, octets.len(), borne::fnv1a(&octets)
                    );
                    if octets.len() <= AFFICHAGE_MAX {
                        if let Ok(t) = core::str::from_utf8(&octets) {
                            println!("VIBEFS_CONTENU {}", t);
                        }
                    }
                    0
                }
                Err(r) => echec("lis", r),
            }
        }
        "ls" => {
            let chemin = arg(2).unwrap_or("/");
            match avec(|fs| liste(fs, chemin)) {
                Ok(lignes) => {
                    println!("VIBEFS_LS chemin={} entrees={}", chemin, lignes.len());
                    for l in lignes {
                        println!("  {}", l);
                    }
                    0
                }
                Err(r) => echec("ls", r),
            }
        }
        // Lecture par la resolution du VFS, celle d'`open(2)`
        // (`kernel::fd::device_for_path`), et non par vibe-fs directement.
        "vfs" => {
            let Some(chemin) = arg(2) else { return echec("vfs", "usage") };
            let complet = alloc::format!("{}{}", POINT_VFS, chemin_absolu(chemin));
            match crate::kernel::fd::device_for_path(&complet) {
                Some(crate::kernel::fd::FdKind::Instantane(octets)) => {
                    println!(
                        "VIBEFS_VFS_LU chemin={} octets={} fnv={:016x}",
                        complet, octets.len(), borne::fnv1a(&octets)
                    );
                    0
                }
                Some(crate::kernel::fd::FdKind::DossierMonte(entrees)) => {
                    println!("VIBEFS_VFS_DOSSIER chemin={} entrees={}", complet, entrees.len());
                    for (_, nom, dossier) in entrees.iter() {
                        println!("  {} {}", if *dossier { 'd' } else { 'f' }, nom);
                    }
                    0
                }
                Some(_) => echec("vfs", "objet-inattendu"),
                None => echec("vfs", "introuvable"),
            }
        }
        "rm" => {
            let Some(chemin) = arg(2) else { return echec("rm", "usage") };
            match avec(|fs| fs.remove(chemin).map_err(nom_erreur)) {
                Ok(()) => {
                    println!("VIBEFS_RM_OK chemin={}", chemin);
                    0
                }
                Err(r) => echec("rm", r),
            }
        }
        autre => {
            println!("vibefs: sous-commande inconnue « {} »", autre);
            println!("{}", AIDE);
            2
        }
    }
}

/// Ecrit `donnees` dans le fichier `chemin` (cree s'il manque) : au
/// `decalage` donne, a la fin (`ajout`), ou en remplacant tout le contenu.
/// Rend (taille finale, inode).
fn ecrit(
    fs: &mut Fs<VolumeBorne<DisqueBloc>>,
    chemin: &str,
    decalage: Option<u64>,
    ajout: bool,
    donnees: &[u8],
) -> Result<(u64, u64), &'static str> {
    if decalage.is_none() && !ajout {
        let ino = fs.write_file(chemin, donnees).map_err(nom_erreur)?;
        return Ok((fs.stat(ino).map_err(nom_erreur)?.size, ino));
    }
    let ino = match fs.resolve(chemin) {
        Ok(i) => i,
        Err(vibe_fs::Error::NotFound) => {
            let (dossier, nom) = fs.resolve_parent(chemin).map_err(nom_erreur)?;
            fs.create(dossier, nom, Kind::File).map_err(nom_erreur)?
        }
        Err(e) => return Err(nom_erreur(e)),
    };
    let mut off = match decalage {
        Some(d) => d,
        None => fs.stat(ino).map_err(nom_erreur)?.size,
    };
    let mut reste = donnees;
    while !reste.is_empty() {
        let n = fs.write_at(ino, off, reste).map_err(nom_erreur)?;
        if n == 0 {
            return Err("ecriture-nulle");
        }
        off += n as u64;
        reste = &reste[n..];
    }
    Ok((fs.stat(ino).map_err(nom_erreur)?.size, ino))
}

fn liste(fs: &mut Fs<VolumeBorne<DisqueBloc>>, chemin: &str) -> Result<Vec<String>, &'static str> {
    let ino = fs.resolve(chemin).map_err(nom_erreur)?;
    let mut lignes = Vec::new();
    for e in fs.read_dir(ino).map_err(nom_erreur)? {
        let taille = fs.stat(e.ino).map(|s| s.size).unwrap_or(0);
        let genre = match e.kind {
            Kind::Dir => 'd',
            Kind::File => 'f',
        };
        lignes.push(alloc::format!("{} {} {} ino={}", genre, e.name(), taille, e.ino));
    }
    Ok(lignes)
}

fn fsck() -> i32 {
    // Monte en lecture seule le temps du controle si rien n'est monte : un
    // fsck ne doit pas exiger d'ecrire.
    let temporaire = MONTE.lock().is_none();
    if temporaire {
        if let Err(r) = monte(true) {
            return echec("fsck", r);
        }
    }
    let rapport = avec(|fs| fs.fsck().map_err(nom_erreur));
    if temporaire {
        let _ = retire();
    }
    match rapport {
        Ok(r) if r.is_clean() => {
            println!(
                "VIBEFS_FSCK_OK fichiers={} dossiers={} noeuds={} hauteur={} blocs_donnees={} blocs_utilises={} blocs={}",
                r.files, r.dirs, r.nodes, r.height, r.data_blocks, r.used_blocks, r.total_blocks
            );
            0
        }
        Ok(r) => {
            println!("VIBEFS_FSCK_ECHEC erreurs={}", r.errors.len());
            for e in r.errors.iter().take(16) {
                println!("  {}", e);
            }
            1
        }
        Err(r) => echec("fsck", r),
    }
}

fn etat() -> i32 {
    let garde = MONTE.lock();
    match garde.as_ref() {
        None => {
            match trouve() {
                Ok(e) => println!(
                    "VIBEFS_ETAT monte=0 partition=volume{}:{}..{}",
                    e.volume.0, e.premier, e.dernier
                ),
                Err(r) => println!("VIBEFS_ETAT monte=0 partition=aucune raison={}", r),
            }
        }
        Some(m) => {
            let s = m.fs.statfs();
            let dev = m.fs.device();
            println!(
                "VIBEFS_ETAT monte=1 mode={} volume={} premier={} secteurs={} seq={} blocs={} libres={} non_synchronise={} empoisonne={} hors_bornes={} vidanges_echouees={}",
                if m.fs.is_read_only() { "lecture" } else { "ecriture" },
                m.emplacement.volume.0, dev.premier(), dev.secteurs(), s.seq, s.total_blocks,
                s.free_blocks, m.fs.has_unsynced_changes() as u8, m.fs.is_poisoned() as u8,
                dev.hors_bornes(), dev.vidanges_echouees()
            );
        }
    }
    0
}

