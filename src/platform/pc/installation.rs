//! Poser Bouchaud OS sur le disque interne, et ne plus dependre de la cle.
//!
//! # Ce qui manquait, et pourquoi ce n'etait pas un detail
//!
//! Le systeme demarrait en LIVE : une cle USB, un runtime en RAM, et rien qui
//! survive a une coupure. Ce n'etait pas un choix, c'etait une consequence --
//! le NVMe n'avait pas de pilote, donc il n'existait aucun peripherique
//! inscriptible sur lequel poser quoi que ce soit.
//!
//! # D'ou viennent les octets qu'on ecrit
//!
//! Pas de la cle. Le systeme vivant ne peut pas se recopier depuis elle : il
//! n'y a aucun pilote de stockage de masse USB, et le micrologiciel a rendu la
//! main depuis longtemps. Ce que la machine A, c'est son ARCHIVE, chargee en
//! memoire par le chargeur d'amorcage.
//!
//! La construction depose donc dans cette archive, sous `/install/`, les
//! fichiers dont l'ESP a besoin : le chargeur, le noyau, sa configuration.
//! L'installateur les y lit et les ecrit sur le disque. C'est exactement ce
//! que fait un installateur vivant qui porte l'image du systeme qu'il pose --
//! la difference etant qu'ici l'image et le systeme vivant sont la meme chose.
//!
//! Le ramdisk, lui, n'est pas relu depuis l'archive : il EST l'archive, et le
//! noyau en a l'adresse. Le systeme installe recoit donc, octet pour octet,
//! l'archive qui vient de tourner.
//!
//! # Ce que l'installation ne fait jamais
//!
//! Elle n'ecrit pas sans qu'on le demande. Un systeme live qui partitionne le
//! disque interne au demarrage detruirait la machine sur laquelle on voulait
//! juste l'essayer -- et c'est irreversible. L'installation est donc une
//! commande, jamais une etape d'amorcage.
//!
//! Elle refuse aussi un disque qui porte deja des partitions inconnues. Un
//! utilisateur qui a Windows sur ce disque doit se voir refuser l'installation
//! avec une phrase, pas decouvrir apres coup que ses partitions ont disparu.
//! `--ecrase` existe pour le dire explicitement.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::drivers::bloc::{self, Achevement, Descripteur, Genre, PiloteBloc, Requete, Volume};
use crate::drivers::interne;
use crate::fs::fat32;
use crate::fs::gpt::{self, Partition, Support};

include!("installation/disposition.rs");

/// Ou l'archive porte les fichiers d'amorcage a recopier.
pub const DOSSIER_CHARGE: &str = "/install";

/// Le nom que le micrologiciel cherche, dans l'ordre ou il le cherche.
pub const CHEMIN_CHARGEUR: &str = "EFI/BOOT/BOOTX64.EFI";

/// Ce qui peut echouer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erreur {
    DisqueAbsent,
    DisqueTropPetit,
    /// Le disque porte des partitions qu'on n'a pas ecrites.
    DisqueOccupe,
    /// Impossible de savoir ce que le disque porte : on n'y ecrit pas.
    DisqueIllisible,
    ChargeIntrouvable,
    TableRefusee,
    FormatageRefuse,
    EcritureRefusee,
    ArchiveAbsente,
    /// Cette image n'a pas le droit d'ecrire sur un disque interne.
    DisqueProtege,
    /// Ce que le disque rend a la relecture n'est pas ce qui a ete ecrit.
    VerificationRefusee,
    /// Le disque n'a pas confirme que les ecritures sont durables.
    VidangeRefusee,
}

impl Erreur {
    pub fn phrase(self) -> &'static str {
        match self {
            Erreur::DisqueAbsent => "aucun disque interne utilisable",
            Erreur::DisqueTropPetit => "disque trop petit pour porter une ESP et un systeme",
            Erreur::DisqueOccupe => {
                "le disque porte deja des partitions ; utilisez --ecrase pour les detruire"
            }
            Erreur::DisqueIllisible => "le disque ne se lit pas : rien n'y a ete ecrit",
            Erreur::ChargeIntrouvable => {
                "/install est absent de l'archive : cette image ne sait pas s'installer"
            }
            Erreur::TableRefusee => "la table de partitions a ete refusee",
            Erreur::FormatageRefuse => "le formatage de la partition EFI a echoue",
            Erreur::EcritureRefusee => "le disque a refuse une ecriture",
            Erreur::ArchiveAbsente => "l'archive n'est pas en memoire : rien a recopier",
            Erreur::VidangeRefusee => "le disque n'a pas confirme la durabilite des ecritures : installation non validee",
            Erreur::VerificationRefusee => "la relecture du disque differe de ce qui a ete ecrit",
            Erreur::DisqueProtege => "cette image n'a pas le droit d'ecrire sur ce disque",
        }
    }
}

/// Ce que l'installation a fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rapport {
    pub esp_premier: u64,
    pub esp_blocs: u64,
    pub systeme_premier: u64,
    pub systeme_blocs: u64,
    pub fichiers: usize,
    pub octets: u64,
    /// Le disque a-t-il confirme une vraie barriere d'ecriture ?
    pub barriere_reelle: bool,
}

// ---------------------------------------------------------------------------
// Le disque interne, vu comme un support
// ---------------------------------------------------------------------------

/// Le disque interne entier.
struct DisqueInterne {
    blocs: u64,
    taille_bloc: usize,
}

impl DisqueInterne {
    fn ouvre() -> Option<Self> {
        let (blocs, taille_bloc) = interne::geometrie()?;
        Some(Self { blocs, taille_bloc })
    }
}

impl Support for DisqueInterne {
    fn taille_bloc(&self) -> usize {
        self.taille_bloc
    }
    fn blocs(&self) -> u64 {
        self.blocs
    }
    fn lit(&mut self, lba: u64, sortie: &mut [u8]) -> bool {
        let n = sortie.len() / self.taille_bloc;
        n != 0 && bloc::lit(interne::VOLUME, lba, n, sortie).blocs() == n
    }
    fn ecrit(&mut self, lba: u64, donnees: &[u8]) -> bool {
        let n = donnees.len() / self.taille_bloc;
        n != 0 && bloc::ecrit(interne::VOLUME, lba, n, donnees).blocs() == n
    }
    fn vidange(&mut self) -> bool {
        bloc::vidange(interne::VOLUME)
    }
}

// ---------------------------------------------------------------------------
// Une partition, vue comme un volume
// ---------------------------------------------------------------------------

/// Une fenetre sur le disque interne, enregistree comme volume a part entiere.
///
/// # Pourquoi une fenetre et pas un second pilote
///
/// La persistance occupe la FIN de son volume. Lui donner le disque entier
/// ferait ecrire sa zone dans les derniers blocs du DISQUE -- c'est-a-dire
/// par-dessus la table GPT de secours. Elle doit donc voir une partition, et
/// rien d'autre : ce qui est hors de la fenetre n'existe pas pour elle.
///
/// Les bornes sont verifiees ici et pas seulement a l'ouverture : une requete
/// hors fenetre n'est pas une erreur theorique, c'est le mecanisme meme par
/// lequel un systeme de fichiers ecrit sur ses voisins.
pub struct Fenetre {
    premier: core::sync::atomic::AtomicU64,
    blocs: core::sync::atomic::AtomicU64,
}

impl Fenetre {
    pub const fn vide() -> Self {
        Self {
            premier: core::sync::atomic::AtomicU64::new(0),
            blocs: core::sync::atomic::AtomicU64::new(0),
        }
    }

    fn pose(&self, premier: u64, blocs: u64) {
        self.premier
            .store(premier, core::sync::atomic::Ordering::Release);
        self.blocs.store(blocs, core::sync::atomic::Ordering::Release);
    }

    fn bornes(&self) -> (u64, u64) {
        (
            self.premier.load(core::sync::atomic::Ordering::Acquire),
            self.blocs.load(core::sync::atomic::Ordering::Acquire),
        )
    }

    /// Traduit une adresse de la fenetre en adresse du disque.
    fn adresse(&self, lba: u64, n: usize) -> Option<u64> {
        let (premier, blocs) = self.bornes();
        if blocs == 0 {
            return None;
        }
        let fin = lba.checked_add(n as u64)?;
        if fin > blocs {
            return None;
        }
        premier.checked_add(lba)
    }
}

static SYSTEME: Fenetre = Fenetre::vide();

impl PiloteBloc for Fenetre {
    fn descripteur(&self) -> Descripteur {
        let (_, blocs) = self.bornes();
        if blocs == 0 {
            return Descripteur::absent();
        }
        let disque = bloc::descripteur(interne::VOLUME);
        Descripteur {
            taille_bloc: disque.taille_bloc,
            blocs,
            profondeur_file: disque.profondeur_file,
            vidange_reelle: disque.vidange_reelle,
            nom: "systeme",
        }
    }

    fn soumet(&self, requete: Requete, tampon: &mut [u8]) -> Achevement {
        let Some(lba) = self.adresse(requete.lba, requete.blocs) else {
            return Achevement::Erreur;
        };
        bloc::lit(interne::VOLUME, lba, requete.blocs, tampon)
    }

    fn soumet_ecriture(&self, requete: Requete, donnees: &[u8]) -> Achevement {
        if requete.genre == Genre::Vidange {
            // Une vidange porte sur le DISQUE, pas sur la fenetre : le cache
            // qu'elle vide est celui du controleur.
            return if bloc::vidange(interne::VOLUME) {
                Achevement::Fait(0)
            } else {
                Achevement::Erreur
            };
        }
        let Some(lba) = self.adresse(requete.lba, requete.blocs) else {
            return Achevement::Erreur;
        };
        bloc::ecrit(interne::VOLUME, lba, requete.blocs, donnees)
    }
}

// ---------------------------------------------------------------------------
// Lecture de la charge d'installation
// ---------------------------------------------------------------------------

/// Les fichiers d'amorcage que l'archive porte sous `/install`.
struct Charge {
    shim: Vec<u8>,
    chargeur: Vec<u8>,
    noyau: Vec<u8>,
    config: Vec<u8>,
}

impl Charge {
    fn octets(&self) -> u64 {
        (self.shim.len() + self.chargeur.len() + self.noyau.len() + self.config.len()) as u64
    }
}

fn lit_fichier(chemin: &str) -> Option<Vec<u8>> {
    let noeud = {
        let fs = crate::fs::ramfs::fs();
        fs.resolve(chemin, 0)?
    };
    let taille = crate::fs::backing::logical_len(noeud);
    if taille == 0 {
        return None;
    }
    let mut octets = vec![0u8; taille];
    let lus = crate::fs::backing::read_at(noeud, 0, &mut octets);
    if lus != taille {
        return None;
    }
    Some(octets)
}

/// Le noyau du slot demarre, si le ramdisk n'en porte que l'empreinte. Un octet
/// different, et l'on ne l'installe pas.
fn noyau_du_slot() -> Option<Vec<u8>> {
    let attendue = lit_fichier(&alloc::format!("{}/kernel-x86_64.sha256", DOSSIER_CHARGE))?;
    let resultat = crate::kernel::update::noyau_du_slot().and_then(|n| {
        let lue = crate::net::security::tls::sha256::sha256(&n);
        let texte: alloc::string::String = lue.iter().map(|o| alloc::format!("{:02x}", o)).collect();
        if attendue.get(..64) == Some(texte.as_bytes()) { Ok(n) } else { Err("empreinte_differente") }
    });
    match resultat {
        Ok(n) => {
            crate::serial_println!("BOUCHAUD_INSTALL_NOYAU source=slot octets={}", n.len());
            Some(n)
        }
        Err(cause) => {
            crate::serial_println!("BOUCHAUD_INSTALL_NOYAU source=slot refus={}", cause);
            None
        }
    }
}

fn charge_d_amorcage() -> Result<Charge, Erreur> {
    let lit = |nom: &str| {
        let chemin = alloc::format!("{}/{}", DOSSIER_CHARGE, nom);
        let contenu = lit_fichier(&chemin);
        if contenu.is_none() {
            crate::serial_println!("BOUCHAUD_INSTALL_CHARGE_ABSENTE {}", chemin);
        }
        contenu.ok_or(Erreur::ChargeIntrouvable)
    };
    Ok(Charge {
        shim: lit("bootx64.efi")?,
        chargeur: lit("bouchaud-loader.efi")?,
        noyau: noyau_du_slot().or_else(|| lit("kernel-x86_64").ok()).ok_or(Erreur::ChargeIntrouvable)?,
        config: lit("boot.json")?,
    })
}

static ARCHIVE_ADRESSE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static ARCHIVE_OCTETS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// Note ou le chargeur a depose l'archive.
///
/// `BootInfo` n'est pas accessible depuis le shell : il est normalise une fois
/// au demarrage et personne ne le republie. Plutot que de rendre toute la
/// structure globale pour deux nombres, on note les deux nombres -- et
/// l'installateur ne peut donc pas lire autre chose que ce qu'on a decide de
/// lui donner.
pub fn note_archive(adresse: u64, octets: usize) {
    ARCHIVE_ADRESSE.store(adresse, core::sync::atomic::Ordering::Release);
    ARCHIVE_OCTETS.store(octets, core::sync::atomic::Ordering::Release);
}

/// L'archive qui tourne, telle que le chargeur l'a mise en memoire.
fn archive_vivante() -> Result<&'static [u8], Erreur> {
    let adresse = ARCHIVE_ADRESSE.load(core::sync::atomic::Ordering::Acquire);
    let octets = ARCHIVE_OCTETS.load(core::sync::atomic::Ordering::Acquire);
    if adresse == 0 || octets == 0 {
        return Err(Erreur::ArchiveAbsente);
    }
    Ok(unsafe { core::slice::from_raw_parts(adresse as *const u8, octets) })
}

// ---------------------------------------------------------------------------
// L'etat du disque
// ---------------------------------------------------------------------------

/// Ce que le disque interne porte aujourd'hui.
#[derive(Clone, Debug, Default)]
pub struct Etat {
    pub present: bool,
    pub blocs: u64,
    pub taille_bloc: usize,
    pub partitions: Vec<(String, u64, u64)>,
    /// Le disque porte-t-il deja une installation Bouchaud ?
    pub bouchaud: bool,
    /// La table n'a pu etre lue que par sa copie de secours.
    pub degradee: bool,
    /// Le disque refuse les lectures : personne ne sait ce qu'il porte.
    pub illisible: bool,
}

/// Ce que porte un disque sans table GPT. L'absence de table n'est PAS un disque
/// vierge : un ancien Windows partitionne en MBR, un volume chiffre ou un
/// systeme de fichiers pose a meme le disque n'en ont pas non plus. `None` :
/// chaque bloc a ete lu et ne contient que des zeros.
fn sans_table(disque: &mut DisqueInterne) -> Result<Option<&'static str>, Erreur> {
    let taille = disque.taille_bloc;
    if !matches!(taille, 512 | 4096) || disque.blocs == 0 {
        return Err(Erreur::DisqueIllisible);
    }
    let mut lu = alloc::vec::Vec::new();
    lu.try_reserve_exact(1 << 20).map_err(|_| Erreur::DisqueIllisible)?;
    lu.resize(1 << 20, 0u8);
    // Une GPT dont le CRC est faux peut aussi donner TableAbsente.
    // Ne jamais proposer de la remplacer, meme avec EFFACER.
    if disque.blocs < 2 { return Err(Erreur::DisqueIllisible); }
    for lba in [1, disque.blocs - 1] {
        if !disque.lit(lba, &mut lu[..taille]) || &lu[..8] == b"EFI PART" {
            return Err(Erreur::DisqueIllisible);
        }
    }
    let mut lba = 0;
    while lba < disque.blocs {
        let n = (disque.blocs - lba).min((lu.len() / taille) as u64);
        let tranche = &mut lu[..n as usize * taille];
        if !disque.lit(lba, tranche) {
            return Err(Erreur::DisqueIllisible);
        }
        if lba == 0 && tranche[510..512] == [0x55, 0xAA]
            && (0..4).any(|i| !matches!(tranche[446 + i * 16 + 4], 0 | 0xEE))
        {
            return Ok(Some("Partitions d'un autre syst\u{e8}me"));
        }
        if tranche.iter().any(|o| *o != 0) {
            return Ok(Some("Donn\u{e9}es d'un autre syst\u{e8}me"));
        }
        lba += n;
    }
    Ok(None)
}

/// Regarde le disque sans rien y ecrire.
pub fn examine() -> Etat {
    let Some(mut disque) = DisqueInterne::ouvre() else {
        return Etat::default();
    };
    let mut etat = Etat {
        present: true,
        blocs: disque.blocs,
        taille_bloc: disque.taille_bloc,
        ..Etat::default()
    };
    let table = gpt::lit_table(&mut disque);
    if let Ok((partitions, degradee)) = table {
        if degradee || partitions.is_empty() {
            etat.illisible = true;
        }
        etat.degradee = degradee;
        let complete = installation_complete(&mut disque, &partitions);
        for p in partitions {
            let nom = String::from_utf8_lossy(&p.nom)
                .trim_end_matches('\0')
                .trim()
                .into();
            if p.type_guid == gpt::TYPE_SYSTEME_BOUCHAUD && complete {
                etat.bouchaud = true;
            }
            etat.partitions.push((nom, p.premier, p.blocs()));
        }
    } else if matches!(table, Err(gpt::Erreur::TableAbsente)) {
        match sans_table(&mut disque) {
            Ok(Some(nom)) => etat.partitions.push((nom.into(), 0, disque.blocs)),
            Ok(None) => {}
            Err(_) => etat.illisible = true,
        }
    } else {
        etat.illisible = true;
    }
    etat
}

// ---------------------------------------------------------------------------
// L'installation
// ---------------------------------------------------------------------------

/// Les etapes de l'installation, dans l'ordre ou elles s'executent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etape {
    Verification,
    Table,
    Esp,
    SlotA,
    SlotB,
    Recovery,
    Etat,
    Meta,
    Vidange,
}

impl Etape {
    pub const TOTAL: usize = 9;

    pub fn rang(self) -> usize {
        self as usize
    }

    pub fn libelle(self) -> &'static str {
        match self {
            Etape::Verification => "Verification du disque et de la charge",
            Etape::Table => "Ecriture de la table de partitions",
            Etape::Esp => "Partition d'amorcage",
            Etape::Meta => "Metadonnees A/B",
            Etape::SlotA => "Systeme A",
            Etape::SlotB => "Systeme B",
            Etape::Recovery => "Recuperation",
            Etape::Etat => "Donnees utilisateur",
            Etape::Vidange => "Vidange du cache du disque",
        }
    }
}

/// Installe le systeme sur le disque interne, en disposition A/B : ESP (shim),
/// META, deux slots complets, recovery, puis la partition d'etat.
///
/// `ecrase` autorise la destruction de partitions qui ne sont pas les notres.
/// Sans lui, un disque qui porte deja autre chose est refuse.
pub fn installe(
    ecrase: bool,
    progres: &mut dyn FnMut(Etape),
) -> Result<Rapport, Erreur> {
    // BOUCHAUD_LAB_NVME_V1 : une image `lab-nvme` n'installe que sur le disque
    // dont le pilote a reconnu le numero de serie.
    if !crate::drivers::ecriture_interne::disque_interne_inscriptible() {
        return Err(Erreur::DisqueProtege);
    }
    progres(Etape::Verification);
    let charge = charge_d_amorcage()?;
    let archive = archive_vivante()?;
    let Some(mut disque) = DisqueInterne::ouvre() else {
        return Err(Erreur::DisqueAbsent);
    };
    let taille_bloc = disque.taille_bloc;

    let etrangere = match gpt::lit_table(&mut disque) {
        // Une ESP et les noms de partitions ne prouvent pas leur origine.
        Ok((partitions, false)) if !partitions.is_empty() => true,
        Err(gpt::Erreur::TableAbsente) => sans_table(&mut disque)?.is_some(),
        _ => return Err(Erreur::DisqueIllisible),
    };
    if !ecrase && etrangere {
        return Err(Erreur::DisqueOccupe);
    }

    let table = gpt::disposition(disque.blocs, taille_bloc).ok_or(Erreur::DisqueTropPetit)?;
    let octets_slot = charge.octets() + archive.len() as u64;
    let pose = plan_ab(
        table.premier_utilisable,
        table.dernier_utilisable,
        taille_bloc,
        octets_slot,
    )
    .ok_or(Erreur::DisqueTropPetit)?;
    if plan_ab_se_recouvre(&pose) {
        return Err(Erreur::TableRefusee);
    }

    let meta = meta_initiale();

    progres(Etape::Table);
    let mut graine = {
        let mut octets = [0u8; 8];
        crate::net::security::tls::rng::fill(&mut octets);
        u64::from_le_bytes(octets)
    };
    let disque_guid = gpt::guid_aleatoire(&mut graine);
    let type_bouchaud = |n: u16| {
        gpt::Guid::depuis(
            0xB0DC_8A5D,
            n,
            0x4B0D,
            [0x9E, 0x21, 0x42, 0x4F, 0x55, 0x43, 0x48, 0x44],
        )
    };
    let mut partie = |type_guid: gpt::Guid, bornes: (u64, u64), nom: &str| {
        Partition::neuve(type_guid, gpt::guid_aleatoire(&mut graine), bornes.0, bornes.1, nom)
    };
    let partitions = [
        partie(gpt::TYPE_ESP, pose.esp, "BOUCHAUD-ESP"),
        partie(type_bouchaud(2), pose.meta, "BOUCHAUD-META"),
        partie(type_bouchaud(3), pose.slot_a, "BOUCHAUD-SYS-A"),
        partie(type_bouchaud(4), pose.slot_b, "BOUCHAUD-SYS-B"),
        partie(type_bouchaud(5), pose.recovery, "BOUCHAUD-RECOVERY"),
        partie(type_bouchaud(6), pose.boite_noire, "BOUCHAUD-BLACKBOX"),
        partie(gpt::TYPE_SYSTEME_BOUCHAUD, pose.etat, "BOUCHAUD-STATE"),
    ];
    // Les anciennes structures sont effacees AVANT la table : un disque
    // interrompu ici n'a plus de table du tout plutot qu'une table qui designe
    // des partitions a moitie ecrites.
    efface_blocs(&mut disque, 0, 34.max(table.premier_utilisable))?;
    // BOUCHAUD_INSTALLATION_COMPLETE_V1 : les metadonnees A/B sont la marque
    // d'une installation terminee. Celles d'avant sont effacees ici, les
    // neuves ne sont ecrites qu'apres tout le reste (voir `installation_complete`).
    efface_blocs(&mut disque, pose.meta.0, blocs_par_mio(taille_bloc))?;
    gpt::ecrit_table(&mut disque, disque_guid, &partitions).map_err(|erreur| {
        crate::serial_println!("BOUCHAUD_INSTALL_TABLE_REFUSEE {:?}", erreur);
        Erreur::TableRefusee
    })?;
    crate::serial_println!("BOUCHAUD_INSTALL_TABLE_OK partitions={}", partitions.len());

    let blocs_de = |b: (u64, u64)| b.1 - b.0 + 1;
    let serie = graine as u32;

    progres(Etape::Esp);
    {
        let mut volume = fat32::formate(&mut disque, pose.esp.0, blocs_de(pose.esp), "BOUCHAUDESP", serie)
            .map_err(|_| Erreur::FormatageRefuse)?;
        let racine = volume.racine();
        let efi = volume.cree_repertoire(racine, "EFI").map_err(|_| Erreur::EcritureRefusee)?;
        let amorce = volume.cree_repertoire(efi, "BOOT").map_err(|_| Erreur::EcritureRefusee)?;
        volume
            .ecrit_fichier(amorce, "BOOTX64.EFI", &charge.shim)
            .map_err(|_| Erreur::EcritureRefusee)?;
        verifie(&mut volume, &charge.shim)?;
        volume.termine().map_err(|_| Erreur::EcritureRefusee)?;
    }

    progres(Etape::SlotA);
    ecrit_systeme(&mut disque, pose.slot_a, &charge, Some(archive), "BOUCHAUDOS_A", serie ^ 0xA)?;
    progres(Etape::SlotB);
    ecrit_systeme(&mut disque, pose.slot_b, &charge, Some(archive), "BOUCHAUDOS_B", serie ^ 0xB)?;
    progres(Etape::Recovery);
    ecrit_systeme(&mut disque, pose.recovery, &charge, None, "BOUCHAUDREC", serie ^ 0xC)?;

    // L'ancien contenu du disque ne doit pas passer pour un enregistrement.
    efface_blocs(&mut disque, pose.boite_noire.0, pose.boite_noire.1 - pose.boite_noire.0 + 1)?;

    progres(Etape::Etat);
    efface_debut_etat(&mut disque, pose.etat, taille_bloc)?;

    // En dernier, et apres une barriere : tant que ce secteur n'est pas sur le
    // disque, l'ecran d'installation revient au demarrage suivant.
    disque.vidange();
    if !bloc::vidange_aboutie(interne::VOLUME) {
        crate::serial_println!("BOUCHAUD_INSTALL_VIDANGE_REFUSEE");
        return Err(Erreur::VidangeRefusee);
    }
    progres(Etape::Meta);
    ecrit_meta(&mut disque, pose.meta.0, taille_bloc, &meta)?;

    progres(Etape::Vidange);
    let barriere_reelle = disque.vidange();
    if !bloc::vidange_aboutie(interne::VOLUME) {
        crate::serial_println!("BOUCHAUD_INSTALL_VIDANGE_REFUSEE");
        return Err(Erreur::VidangeRefusee);
    }

    let fichiers = 1 + 2 * 4 + 3;
    let amorcage_slot = (charge.chargeur.len() + charge.noyau.len() + charge.config.len()) as u64;
    let octets = charge.shim.len() as u64 + 3 * amorcage_slot + 2 * archive.len() as u64;
    crate::serial_println!(
        "BOUCHAUD_INSTALL_GREEN fichiers={} octets={} esp={}+{} slot_a={}+{} slot_b={}+{} etat={}+{} barriere={}",
        fichiers,
        octets,
        pose.esp.0,
        blocs_de(pose.esp),
        pose.slot_a.0,
        blocs_de(pose.slot_a),
        pose.slot_b.0,
        blocs_de(pose.slot_b),
        pose.etat.0,
        blocs_de(pose.etat),
        barriere_reelle as u8
    );

    Ok(Rapport {
        esp_premier: pose.esp.0,
        esp_blocs: blocs_de(pose.esp),
        systeme_premier: pose.etat.0,
        systeme_blocs: blocs_de(pose.etat),
        fichiers,
        octets,
        barriere_reelle,
    })
}

/// L'installation est-elle allee au bout ?
///
/// La table des partitions est ecrite en premier : seule, elle ne prouve rien.
/// Un disque sans partition de metadonnees (installation d'avant le schema A/B)
/// est tenu pour complet.
fn installation_complete(disque: &mut DisqueInterne, partitions: &[Partition]) -> bool {
    let Some(meta) = partitions.iter().find(|p| p.nom.starts_with(b"BOUCHAUD-META")) else {
        return true;
    };
    let taille = disque.taille_bloc;
    let mut tampon = vec![0u8; taille.max(1024)];
    if !disque.lit(meta.premier, &mut tampon[..taille]) {
        return false;
    }
    use bouchaud_update_core::{decode, OCTETS};
    let premiere = decode(&tampon[..OCTETS]).is_some();
    // La seconde copie est au secteur 1 (octet 512).
    if taille < 1024 && !disque.lit(meta.premier + 1, &mut tampon[taille..taille * 2]) {
        return premiere;
    }
    premiere || decode(&tampon[512..512 + OCTETS]).is_some()
}

/// Le bloc META d'une installation neuve : slot A actif et bon, empreinte et
/// registre anti-retour repris du systeme qui tourne.
fn meta_initiale() -> [[u8; 512]; 5] {
    use bouchaud_update_core::{self as ab, anti_retour};
    let (empreinte, release) = match crate::kernel::update::meta_lecture() {
        Ok((enregistrement, _)) => {
            let (_, courante, _) = crate::kernel::update::etat_anti_retour();
            let slot = enregistrement.actif;
            (enregistrement.slot(slot).image, courante)
        }
        Err(_) => ([0xA1u8; 32], 0),
    };
    let enregistrement = ab::Enregistrement::initial(ab::Slot::A, empreinte);
    let mut blocs = [[0u8; 512]; 5];
    let octets = ab::encode(&enregistrement);
    blocs[0][..octets.len()].copy_from_slice(&octets);
    blocs[1][..octets.len()].copy_from_slice(&octets);
    if release > 0 {
        let registre = anti_retour::Registre { sequence: 1, plancher: release, slots: [release, 0] };
        let octets = anti_retour::encode(&registre);
        blocs[3][..octets.len()].copy_from_slice(&octets);
    }
    blocs
}

fn ecrit_meta<S: Support>(
    disque: &mut S,
    premier: u64,
    taille_bloc: usize,
    meta: &[[u8; 512]; 5],
) -> Result<(), Erreur> {
    let mut tampon = vec![0u8; 1024 * 1024];
    for (i, secteur) in meta.iter().enumerate() {
        tampon[i * 512..(i + 1) * 512].copy_from_slice(secteur);
    }
    if disque.ecrit(premier, &tampon) {
        Ok(())
    } else {
        Err(Erreur::EcritureRefusee)
    }
}

fn ecrit_systeme<S: Support>(
    disque: &mut S,
    bornes: (u64, u64),
    charge: &Charge,
    ramdisk: Option<&[u8]>,
    etiquette: &str,
    serie: u32,
) -> Result<(), Erreur> {
    let mut volume = fat32::formate(disque, bornes.0, bornes.1 - bornes.0 + 1, etiquette, serie)
        .map_err(|_| Erreur::FormatageRefuse)?;
    let racine = volume.racine();
    let efi = volume.cree_repertoire(racine, "EFI").map_err(|_| Erreur::EcritureRefusee)?;
    let amorce = volume.cree_repertoire(efi, "BOOT").map_err(|_| Erreur::EcritureRefusee)?;
    volume
        .ecrit_fichier(amorce, "BOUCHAUD-LOADER.EFI", &charge.chargeur)
        .map_err(|_| Erreur::EcritureRefusee)?;
    volume
        .ecrit_fichier(racine, "kernel-x86_64", &charge.noyau)
        .map_err(|_| Erreur::EcritureRefusee)?;
    verifie(&mut volume, &charge.noyau)?;
    volume
        .ecrit_fichier(racine, "boot.json", &charge.config)
        .map_err(|_| Erreur::EcritureRefusee)?;
    if let Some(ramdisk) = ramdisk {
        volume
            .ecrit_fichier(racine, "ramdisk", ramdisk)
            .map_err(|_| Erreur::EcritureRefusee)?;
        verifie(&mut volume, ramdisk)?;
    }
    volume.termine().map_err(|_| Erreur::EcritureRefusee)
}

fn verifie<S: Support>(volume: &mut fat32::Volume<'_, S>, donnees: &[u8]) -> Result<(), Erreur> {
    match volume.verifie_dernier(donnees) {
        Ok(true) => Ok(()),
        _ => {
            crate::serial_println!("BOUCHAUD_INSTALL_VERIFICATION_REFUSEE");
            Err(Erreur::VerificationRefusee)
        }
    }
}

fn efface_blocs<S: Support>(disque: &mut S, premier: u64, blocs: u64) -> Result<(), Erreur> {
    let vide = vec![0u8; disque.taille_bloc()];
    for i in 0..blocs {
        if !disque.ecrit(premier + i, &vide) {
            return Err(Erreur::EcritureRefusee);
        }
    }
    Ok(())
}

/// La persistance cherche son superbloc au debut de sa zone, a la fin de la
/// partition : l'ancien contenu d'un disque ne doit pas pouvoir y ressembler.
fn efface_debut_etat<S: Support>(
    disque: &mut S,
    etat: (u64, u64),
    taille_bloc: usize,
) -> Result<(), Erreur> {
    let par_mio = blocs_par_mio(taille_bloc);
    efface_blocs(disque, etat.0, par_mio)?;
    let zone = SECTEURS_PERSISTANCE * 512 / taille_bloc as u64;
    let debut_zone = (etat.1 + 1).saturating_sub(zone).max(etat.0);
    efface_blocs(disque, debut_zone, par_mio)
}

// ---------------------------------------------------------------------------
// Le montage au demarrage
// ---------------------------------------------------------------------------

/// Cherche une partition systeme Bouchaud et l'expose comme volume de donnees.
///
/// Rend `true` quand elle existe. C'est ce qui distingue un demarrage INSTALLE
/// d'un demarrage live : la persistance ecrit alors sur un disque, et ce
/// qu'elle ecrit survit a l'extinction.
///
/// La fenetre est POSEE avant l'enregistrement. Un volume enregistre sur une
/// fenetre encore vide rendrait un descripteur absent au premier appelant qui
/// regarde, et la persistance conclurait qu'il n'y a pas de disque.
pub fn monte_le_systeme_installe() -> bool {
    let Some(mut disque) = DisqueInterne::ouvre() else {
        return false;
    };
    let Ok((partitions, degradee)) = gpt::lit_table(&mut disque) else {
        return false;
    };
    if degradee {
        crate::serial_println!("BOUCHAUD_INSTALL_TABLE_DEGRADEE");
    }
    let Some(systeme) = partitions
        .iter()
        .find(|p| p.type_guid == gpt::TYPE_SYSTEME_BOUCHAUD)
    else {
        return false;
    };
    if !installation_complete(&mut disque, &partitions) {
        crate::serial_println!("BOUCHAUD_INSTALL_INCOMPLETE");
        return false;
    }
    // BOUCHAUD_BLACKBOX_NVME_V1 : l'enregistreur de vol du systeme installe.
    if disque.taille_bloc == 512 && crate::drivers::ecriture_interne::disque_interne_inscriptible() {
        if let Some(b) = partitions.iter().find(|p| p.nom.starts_with(b"BOUCHAUD-BLACKBOX")) {
            crate::drivers::xhci_active::blackbox_pose_nvme(b.premier, b.blocs());
        }
    }
    SYSTEME.pose(systeme.premier, systeme.blocs());
    bloc::enregistre(Volume::DONNEES, &SYSTEME);
    SYSTEME_MONTE.store(true, core::sync::atomic::Ordering::Release);
    crate::serial_println!(
        "BOUCHAUD_INSTALL_SYSTEME_MONTE premier={} blocs={}",
        systeme.premier,
        systeme.blocs()
    );
    true
}

// ---------------------------------------------------------------------------
// Le montage DIFFERE
// ---------------------------------------------------------------------------

/// La partition Bouchaud est-elle montee sur `Volume::DONNEES` ?
///
/// # Pourquoi la question ne peut pas se poser autrement
///
/// `bloc::present(Volume::DONNEES)` ne repond PAS a cette question. Le pilote
/// ATA enregistre lui aussi son disque esclave sur ce meme volume, a
/// l'amorcage et sans condition. Un volume present ne dit donc rien de ce
/// qu'il porte.
///
/// La distinction n'est pas academique : une commande d'ecriture qui se fierait
/// a `present()` ecrirait sur le disque de la machine en croyant ecrire dans
/// une partition dediee. Le scenario H10 l'a montre sur un disque vierge --
/// l'ecriture avait lieu, a un LBA calcule sur une partition qui n'existait
/// pas.
///
/// Ce drapeau n'est pose que par le montage reussi d'une partition portant le
/// GUID de type Bouchaud.
static SYSTEME_MONTE: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// La partition Bouchaud est-elle montee ?
pub fn systeme_monte() -> bool {
    SYSTEME_MONTE.load(core::sync::atomic::Ordering::Acquire)
}

/// Un montage a-t-il ete demande, et pas encore tente ?
static MONTAGE_DEMANDE: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
/// Le montage differe a-t-il deja ete tente ? Il ne l'est qu'une fois.
static MONTAGE_TENTE: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

static MONTAGE_FINI: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Le fil de montage est-il encore attendu ? Qui prefere STATE au reseau
/// patiente, avec sa propre borne.
pub fn montage_en_cours() -> bool {
    use core::sync::atomic::Ordering::Acquire;
    MONTAGE_DEMANDE.load(Acquire) && !MONTAGE_FINI.load(Acquire)
}

/// Demande le montage du systeme installe SANS le faire maintenant.
///
/// # Pourquoi la persistance ne peut plus etre une etape d'amorcage
///
/// Sonder le disque interne au demarrage, c'est faire dependre l'arrivee au
/// bureau d'un peripherique dont on ne sait rien. Un NVMe muet -- un modele
/// que le pilote ne mene pas jusqu'a l'achevement, un controleur laisse dans
/// un etat batard par le micrologiciel -- n'echouait pas : il faisait ATTENDRE.
/// Et une attente placee avant le premier affichage est, vue de l'utilisateur,
/// un ecran fige, sans clavier ni souris, sans rien qui dise pourquoi.
///
/// Or rien de ce que le bureau affiche ne vient de ce disque. L'archive
/// Ladybird voyage dans l'image UEFI et vit en RAM ; la persistance n'ajoute
/// que la survie des fichiers a une coupure. C'est un CONFORT, et un confort
/// ne prend pas le systeme en otage.
///
/// Le montage est donc demande ici et execute apres le premier rendu du
/// bureau, par [`execute_le_montage_differe`]. Le pire cas devient : le bureau
/// apparait, la souris bouge, et la persistance reste absente -- ce qui se lit
/// dans le journal au lieu de se deviner devant un ecran arrete.
pub fn differe_le_montage() {
    MONTAGE_DEMANDE.store(true, core::sync::atomic::Ordering::Release);
    crate::serial_println!(
        "BOUCHAUD_NVME_PERSISTENCE_DEFERRED raison=arrivee-au-bureau-prioritaire"
    );
}

/// Le montage differe reste-t-il a faire ?
pub fn montage_differe_en_attente() -> bool {
    MONTAGE_DEMANDE.load(core::sync::atomic::Ordering::Acquire)
        && !MONTAGE_TENTE.load(core::sync::atomic::Ordering::Acquire)
}

/// Lance le montage differe DANS SON PROPRE FIL, et rend la main aussitot.
///
/// # Ce que l'appel en ligne coutait au bureau
///
/// Le montage etait appele depuis la boucle de trames du compositeur, sur SA
/// pile et dans SON quantum. Tout ce que fait le disque, le bureau le subissait
/// donc : une commande lente est une trame perdue, et la profondeur de pile du
/// montage s'ajoutait a celle du compositeur -- qui est deja la plus longue
/// chaine du systeme.
///
/// Rien de tout cela n'est necessaire. Le montage n'a aucun resultat que la
/// trame en cours attende : il enregistre un volume, et le systeme de fichiers
/// le trouvera quand il regardera.
///
/// # IL N'Y A PAS DE REPLI EN LIGNE, ET C'EST DELIBERE
///
/// La premiere version retombait sur un montage SYNCHRONE quand le fil ne
/// pouvait pas etre cree. C'etait exactement le mauvais echange.
///
/// Ne pas pouvoir creer une tache veut dire : memoire sous pression, table des
/// processus pleine, systeme deja degrade. C'est le PIRE moment pour remettre
/// une operation disque potentiellement longue sur le fil graphique -- celui
/// qui doit continuer a repondre justement parce que le reste va mal.
///
/// Le comportement est donc : le compositeur continue, la persistance reste
/// non montee, et l'etat degrade est DIT. Un montage qu'on n'a pas fait se
/// rattrape ; un bureau qu'on a fige pendant que la machine manquait de
/// memoire, non.
///
/// # Ce que cette separation protege, et ce qu'elle ne protege PAS
///
/// Elle protege la LATENCE et la PILE du compositeur. Elle ne protege pas le
/// noyau d'une faute fatale : un `#DF` en anneau zero dans le fil de montage
/// tue le systeme entier, exactement comme dans le bureau. Deplacer une faute
/// noyau d'un fil vers un autre ne l'isole pas.
pub fn lance_le_montage_differe() -> bool {
    if !montage_differe_en_attente() {
        return false;
    }
    if crate::kernel::task::spawn_noyau(fil_de_montage, "montage") {
        crate::serial_println!("BOUCHAUD_NVME_PERSISTENCE_FIL_LANCE");
        return true;
    }
    // Le drapeau n'est PAS consomme : `execute_le_montage_differe` ne l'a pas
    // vu. Une reprise ulterieure depuis un service reste donc possible, et
    // c'est ce que dit `montage_differe_en_attente()`.
    MONTAGES_REFUSES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    crate::serial_println!(
        "BOUCHAUD_NVME_PERSISTENCE_FIL_REFUSE raison=tache-non-creee \
         consequence=persistance-non-montee etat=degrade"
    );
    false
}

/// Tentatives de lancement du fil de montage refusees.
///
/// Non nul veut dire que la persistance n'est pas montee ALORS QU'ELLE ETAIT
/// DEMANDEE. Sans ce compteur, un systeme sous pression perdrait sa
/// persistance en silence.
static MONTAGES_REFUSES: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// Lancements du fil de montage refuses, pour le diagnostic.
pub fn montages_refuses() -> u64 {
    MONTAGES_REFUSES.load(core::sync::atomic::Ordering::Relaxed)
}

/// Le corps du fil de montage.
fn fil_de_montage() -> ! {
    execute_le_montage_differe();
    MONTAGE_FINI.store(true, core::sync::atomic::Ordering::Release);
    crate::kernel::task::exit_current(0)
}

/// Execute le montage differe, une seule fois.
///
/// Rend `true` quand une partition systeme a ete montee. Rend `false` dans
/// tous les autres cas -- y compris quand il n'y avait rien a faire --, et
/// n'attend jamais plus que ce que le pilote bloc s'autorise.
///
/// L'appelant est le bureau, pas l'amorcage : voir [`differe_le_montage`].
pub fn execute_le_montage_differe() -> bool {
    if !MONTAGE_DEMANDE.load(core::sync::atomic::Ordering::Acquire) {
        return false;
    }
    if MONTAGE_TENTE.swap(true, core::sync::atomic::Ordering::AcqRel) {
        return false;
    }

    if !interne::present() {
        crate::serial_println!(
            "BOUCHAUD_NVME_PERSISTENCE_ABSENTE raison={}",
            if interne::hors_service() { "disque-hors-service" } else { "aucun-disque" }
        );
        return false;
    }

    crate::serial_println!("BOUCHAUD_NVME_PERSISTENCE_PROBE_BEGIN");
    if !monte_le_systeme_installe() {
        crate::serial_println!(
            "BOUCHAUD_NVME_PERSISTENCE_ABSENTE raison=aucune-partition-bouchaud hors_service={}",
            interne::hors_service() as u8
        );
        return false;
    }
    let restaures = crate::fs::persistance::monte();
    crate::serial_println!(
        "BOUCHAUD_STAGE2_PERSIST_NVME fichiers={} (differe)",
        restaures
    );
    crate::kernel::dmesg::log("nvme: persistance montee apres l'arrivee au bureau");
    // BOUCHAUD_MONTAGE_SAIN_V1 : on ne touche a /persist (ni compteur, ni
    // synchronisation) qu'apres un montage FIDELE -- volume neuf ou
    // restauration complete. Sinon le disque reste tel quel, en lecture seule
    // pour ce demarrage (persistance::synchronise le refuse aussi).
    use crate::fs::persistance::EtatMontage;
    match crate::fs::persistance::etat_montage() {
        e @ (EtatMontage::Neuf | EtatMontage::Restaure) => {
            crate::serial_println!("BOUCHAUD_PERSIST_MONTAGE etat={} fichiers={}",
                if e == EtatMontage::Neuf { "neuf" } else { "restaure" }, restaures);
            compte_le_demarrage();
        }
        EtatMontage::Echec(raison) => crate::serial_println!(
            "BOUCHAUD_PERSIST_MONTAGE etat=echec raison={} fichiers={} consequence=lecture_seule compteur=non",
            raison, restaures),
        autre => crate::serial_println!("BOUCHAUD_PERSIST_MONTAGE etat={:?} compteur=non", autre),
    }
    // L'atelier aussi attend sa suppression : ni ouvert, ni reecrit.
    if crate::fs::persistance::donnees_fermees() { return true; }
    crate::fs::ecriture_differee::demarre();
    crate::fs::atelier::demarre();
    repose_les_applications();
    true
}

/// BOUCHAUD_APPLICATIONS_DURABLES_V1 : les logiciels installes vivent sur le
/// disque ; `bopkg` en refait les liens dans la racine, qui est en memoire.
fn repose_les_applications() {
    const BOPKG: &str = "/bin/bopkg";
    {
        let systeme = crate::fs::ramfs::fs();
        if systeme.resolve("/home/atelier/.logiciels/etat", 0).is_none() || systeme.resolve(BOPKG, 0).is_none() {
            return;
        }
    }
    let argv = [alloc::string::String::from(BOPKG), alloc::string::String::from("repose")];
    let env = [alloc::string::String::from("PATH=/bin:/usr/bin"), alloc::string::String::from("HOME=/home/atelier")];
    if let Err(e) = crate::kernel::exec::lance_detache(BOPKG, &argv, &env, 0, &mut |_| alloc::vec::Vec::new()) {
        crate::serial_println!("BOPKG_REPOSE lance=non raison={}", e);
    }
}

/// Chemin du compteur de demarrages d'un systeme installe.
pub const COMPTEUR_DEMARRAGES: &str = "/persist/.bouchaud/demarrages";

/// BOUCHAUD_STATE_AB_V1 : chaque demarrage d'un systeme INSTALLE incremente
/// un compteur persistant, puis le synchronise.
///
/// C'est un historique utile en soi (combien de demarrages ce disque a-t-il
/// vus, depuis quel slot), et c'est surtout le TEMOIN que la partition des
/// donnees survit : a l'extinction, a une coupure, et a un changement de slot
/// A/B -- une mise a jour reecrit un slot, jamais STATE. Un compteur qui
/// repart a 1 apres une mise a jour est une perte de donnees, et elle se lit
/// dans le journal (`tools/ci/run_state_ab.sh` l'exige).
fn compte_le_demarrage() {
    // Sous le verrou du RAMFS : aucune E/S, aucune sortie console.
    let lu: Result<(u64, bool), &'static str> = (|| {
        let mut fs = crate::fs::ramfs::fs();
        let racine = fs.resolve("/persist", 0).ok_or("persist-absent")?;
        let dossier = match fs.find_child(racine, ".bouchaud") {
            Some(d) => d,
            None => fs.mkdir_at(racine, ".bouchaud")?,
        };
        let fichier = fs.touch_at(dossier, "demarrages")?;
        // Illisible -> 0 et on le DIT : jamais un compteur invente.
        let lu = core::str::from_utf8(&fs.nodes[fichier].content).ok()
            .and_then(|t| t.trim().parse::<u64>().ok());
        let illisible = lu.is_none() && !fs.nodes[fichier].content.is_empty();
        let n = lu.unwrap_or(0).saturating_add(1);
        fs.write_node(fichier, &alloc::format!("{}\n", n));
        Ok((n, illisible))
    })();
    let n = match lu {
        Ok((n, illisible)) => {
            if illisible {
                crate::serial_println!("BOUCHAUD_PERSIST_DEMARRAGES avertissement=compteur-illisible");
            }
            n
        }
        Err(e) => {
            crate::serial_println!("BOUCHAUD_PERSIST_DEMARRAGES erreur={}", e);
            return;
        }
    };
    let rc = crate::fs::durabilite::code(&crate::fs::persistance::synchronise());
    let slot = match crate::kernel::update::passage().map(|p| p.slot) {
        Some(bouchaud_update_core::Slot::A) => "A",
        Some(bouchaud_update_core::Slot::B) => "B",
        None => "-",
    };
    crate::serial_println!("BOUCHAUD_PERSIST_DEMARRAGES n={} slot={} sync={}", n, slot, rc);
}

/// Le disque interne porte-t-il un GUID de partition ESP a nous ?
pub fn esp_installee() -> bool {
    examine()
        .partitions
        .iter()
        .any(|(nom, _, _)| nom.starts_with("BOUCHAUD"))
}
