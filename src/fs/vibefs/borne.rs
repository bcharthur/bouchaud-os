//! BOUCHAUD_VIBEFS_V1 -- le volume BORNE sur lequel vit vibe-fs, et la regle
//! de montage. PUR : aucun acces au noyau (`crate::` n'apparait pas ici), pour
//! etre compile tel quel par le banc hote `tools/fs/vibefs-hote`, contre le
//! vrai crate `vibe-fs` et un disque en memoire.
//!
//! # Une partition, et rien d'autre
//!
//! vibe-fs adresse ses blocs a partir de zero et ecrit ses deux superblocs au
//! DEBUT de son peripherique. Lui donner un disque entier ecraserait la table
//! GPT ; lui donner une partition sans controle laisserait une requete hors
//! bornes atteindre la partition voisine. [`VolumeBorne`] traduit chaque
//! adresse de la partition en adresse du disque et REFUSE toute requete dont
//! un seul bloc tomberait hors de `[premier, premier + blocs)` : l'erreur
//! remonte a vibe-fs comme une erreur d'entree-sortie, rien ne part au disque.
//!
//! # Pas d'ecriture sans vraie vidange
//!
//! Le protocole de commit de vibe-fs (copie sur ecriture, bascule atomique du
//! superbloc) repose sur UNE hypothese : une ecriture est durable une fois
//! qu'une vidange posterieure a rendu la main. Un peripherique qui ne sait pas
//! vider son cache rend cette hypothese fausse, et un commit « reussi » peut
//! disparaitre a la coupure. Decision prise : le montage EN ECRITURE est
//! refuse sur un tel peripherique ([`Refus::SansVidangeReelle`]) ; la lecture
//! seule reste permise.

use core::sync::atomic::{AtomicU64, Ordering};

use vibe_fs::{BlockDevice, Error, Result};

/// L'acces brut a un disque entier : ce que le noyau sait faire d'un volume
/// de la couche bloc (`drivers::bloc`).
pub trait Disque {
    /// Taille d'un secteur, en octets.
    fn taille_bloc(&self) -> usize;
    /// Secteurs du disque.
    fn blocs(&self) -> u64;
    /// Le pilote sait-il vraiment vider son cache (flush/FUA) ?
    fn vidange_reelle(&self) -> bool;
    /// Lit `blocs` secteurs a partir de `lba` ; `true` si tous sont lus.
    fn lit(&self, lba: u64, blocs: usize, sortie: &mut [u8]) -> bool;
    /// Ecrit `blocs` secteurs a partir de `lba` ; `true` si tous sont ecrits.
    fn ecrit(&self, lba: u64, blocs: usize, donnees: &[u8]) -> bool;
    /// Exige que tout ce qui precede soit durable ; `true` seulement si la
    /// vidange a eu lieu ET qu'elle est reelle.
    fn vidange(&self) -> bool;
}

/// Pourquoi un volume borne n'est pas ouvert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refus {
    /// Le disque n'annonce aucun secteur.
    DisqueAbsent,
    /// Partition vide, a l'envers, ou qui deborde du disque.
    PartitionHorsDisque,
    /// Secteur qui n'est pas une puissance de deux entre 512 et 4096.
    TailleBlocNonGeree,
    /// Ecriture demandee sur un peripherique sans vidange reelle.
    SansVidangeReelle,
}

impl Refus {
    pub const fn nom(self) -> &'static str {
        match self {
            Refus::DisqueAbsent => "disque-absent",
            Refus::PartitionHorsDisque => "partition-hors-disque",
            Refus::TailleBlocNonGeree => "taille-bloc-non-geree",
            Refus::SansVidangeReelle => "sans-vidange-reelle",
        }
    }
}

/// Une partition `[premier, dernier]` (bornes INCLUSES, comme GPT) d'un
/// disque, vue comme un peripherique vibe-fs.
pub struct VolumeBorne<D: Disque> {
    disque: D,
    premier: u64,
    blocs: u64,
    taille_bloc: usize,
    ecriture: bool,
    /// Requetes refusees parce qu'elles sortaient de la partition.
    hors_bornes: AtomicU64,
    /// Vidanges refusees ou echouees.
    vidanges_echouees: AtomicU64,
}

impl<D: Disque> VolumeBorne<D> {
    /// Ouvre la partition `[premier, dernier]` de `disque`.
    ///
    /// `ecriture` : montage en lecture-ecriture demande. Refuse si le disque
    /// ne sait pas vider reellement son cache.
    pub fn ouvre(disque: D, premier: u64, dernier: u64, ecriture: bool) -> core::result::Result<Self, Refus> {
        let total = disque.blocs();
        if total == 0 {
            return Err(Refus::DisqueAbsent);
        }
        let taille_bloc = disque.taille_bloc();
        if !taille_bloc.is_power_of_two() || !(512..=4096).contains(&taille_bloc) {
            return Err(Refus::TailleBlocNonGeree);
        }
        if premier == 0 || dernier < premier || dernier >= total {
            return Err(Refus::PartitionHorsDisque);
        }
        if ecriture && !disque.vidange_reelle() {
            return Err(Refus::SansVidangeReelle);
        }
        Ok(Self {
            disque,
            premier,
            blocs: dernier - premier + 1,
            taille_bloc,
            ecriture,
            hors_bornes: AtomicU64::new(0),
            vidanges_echouees: AtomicU64::new(0),
        })
    }

    /// Premier secteur de la partition sur le disque.
    pub fn premier(&self) -> u64 {
        self.premier
    }

    /// Secteurs de la partition.
    pub fn secteurs(&self) -> u64 {
        self.blocs
    }

    /// Monte en ecriture ?
    pub fn en_ecriture(&self) -> bool {
        self.ecriture
    }

    pub fn hors_bornes(&self) -> u64 {
        self.hors_bornes.load(Ordering::Relaxed)
    }

    pub fn vidanges_echouees(&self) -> u64 {
        self.vidanges_echouees.load(Ordering::Relaxed)
    }

    /// Le disque sous-jacent (banc hote : inspecter ce qui a ete ecrit).
    pub fn disque(&self) -> &D {
        &self.disque
    }

    /// Traduit `octets` a partir du secteur `lba` de la partition en
    /// (secteur du disque, nombre de secteurs). `None` -- et rien ne part au
    /// disque -- si la longueur n'est pas un nombre entier non nul de secteurs
    /// ou si UN SEUL secteur sortirait de la partition.
    pub fn traduit(&self, lba: u64, octets: usize) -> Option<(u64, usize)> {
        if octets == 0 || octets % self.taille_bloc != 0 {
            return None;
        }
        let n = octets / self.taille_bloc;
        let fin = lba.checked_add(n as u64)?;
        if fin > self.blocs {
            return None;
        }
        Some((self.premier.checked_add(lba)?, n))
    }

    fn refuse_hors_bornes(&self) -> Error {
        self.hors_bornes.fetch_add(1, Ordering::Relaxed);
        Error::Io
    }
}

impl<D: Disque> BlockDevice for VolumeBorne<D> {
    fn block_size(&self) -> usize {
        self.taille_bloc
    }

    fn num_blocks(&self) -> u64 {
        self.blocs
    }

    fn read_only(&self) -> bool {
        !self.ecriture
    }

    fn read_blocks(&self, lba: u64, buf: &mut [u8]) -> Result<()> {
        let Some((absolu, n)) = self.traduit(lba, buf.len()) else {
            return Err(self.refuse_hors_bornes());
        };
        if self.disque.lit(absolu, n, buf) { Ok(()) } else { Err(Error::Io) }
    }

    fn write_blocks(&self, lba: u64, buf: &[u8]) -> Result<()> {
        if !self.ecriture {
            return Err(Error::ReadOnly);
        }
        let Some((absolu, n)) = self.traduit(lba, buf.len()) else {
            return Err(self.refuse_hors_bornes());
        };
        if self.disque.ecrit(absolu, n, buf) { Ok(()) } else { Err(Error::Io) }
    }

    fn flush(&self) -> Result<()> {
        if !self.ecriture {
            // Rien n'a ete ecrit : il n'y a rien a rendre durable.
            return Ok(());
        }
        if self.disque.vidange() {
            Ok(())
        } else {
            self.vidanges_echouees.fetch_add(1, Ordering::Relaxed);
            Err(Error::Io)
        }
    }
}

// --- Le choix de la partition -----------------------------------------------

/// Le type GPT d'une partition vibe-fs de Bouchaud OS, dans l'ordre des octets
/// SUR LE DISQUE (forme mixte GPT) : `B0DC8A5D-0002-4B0D-9E21-424F55434844`,
/// voisin de `gpt::TYPE_SYSTEME_BOUCHAUD` (`...-0001-...`). Un GUID a nous :
/// aucun outil tiers ne doit croire reconnaitre -- donc proposer de reparer --
/// ce systeme de fichiers.
pub const TYPE_VIBEFS_OCTETS: [u8; 16] = [
    0x5D, 0x8A, 0xDC, 0xB0, // d1 petit-boutiste
    0x02, 0x00, // d2
    0x0D, 0x4B, // d3
    0x9E, 0x21, 0x42, 0x4F, 0x55, 0x43, 0x48, 0x44,
];

/// Une partition candidate : type GPT (octets disque), premier et dernier
/// secteurs inclus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub type_guid: [u8; 16],
    pub premier: u64,
    pub dernier: u64,
}

/// Pourquoi aucune partition n'est retenue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choix {
    /// Aucune partition de type vibe-fs.
    Aucune,
    /// Plusieurs : on ne devine pas laquelle ecrire.
    Ambigue(usize),
}

impl Choix {
    pub const fn nom(self) -> &'static str {
        match self {
            Choix::Aucune => "aucune-partition-vibefs",
            Choix::Ambigue(_) => "partitions-vibefs-ambigues",
        }
    }
}

/// La partition vibe-fs, si elle est UNIQUE parmi `candidates` (toutes les
/// partitions de tous les disques). Une partition d'un autre type n'est jamais
/// retenue, quel que soit son nom : c'est le type GPT, pose deliberement, qui
/// autorise vibe-fs a ecrire.
pub fn choisit(candidates: &[Candidate]) -> core::result::Result<usize, Choix> {
    let mut trouvee = None;
    let mut n = 0usize;
    for (i, c) in candidates.iter().enumerate() {
        if c.type_guid == TYPE_VIBEFS_OCTETS {
            n += 1;
            trouvee.get_or_insert(i);
        }
    }
    match (n, trouvee) {
        (1, Some(i)) => Ok(i),
        (0, _) => Err(Choix::Aucune),
        _ => Err(Choix::Ambigue(n)),
    }
}

/// Empreinte FNV-1a 64 bits : la ligne de verdict d'une lecture la publie, et
/// le banc la compare a celle du texte attendu sans recopier le contenu.
pub fn fnv1a(octets: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for o in octets {
        h ^= *o as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
