//! BOUCHAUD_CLE_USB_TEST_V1 -- une image de test sur cle USB n'ecrit JAMAIS
//! sur les disques internes de la machine.
//!
//! # Pourquoi au niveau du pilote
//!
//! Une machine qu'on essaie depuis une cle porte deja un systeme -- le sien,
//! ou Windows. Lui ecrire dessus pendant un essai serait irreversible. La regle
//! ne peut donc pas vivre chez les appelants (montage, persistance, caches,
//! installation, mise a jour, `disktest`, `ata-integrite`...) : il suffirait
//! d'en oublier un. Elle vit aux points ou une COMMANDE part vers un support,
//! et nulle part ailleurs :
//!   - ATA : `ata::emet_commande`, seule ecriture du registre de commande ;
//!   - NVMe : `File::pose`, seule ecriture d'une entree de file de soumission
//!     (files admin ET d'entree-sortie) ;
//!   - USB : `bot_commande_une_fois` et `blackbox_bot_en_place`, seuls
//!     codages d'un CBW.
//! `tools/verifie-ecriture-interne.py` le verifie a chaque CI, mutations
//! comprises.
//!
//! # Pourquoi a la compilation
//!
//! Option `cle-usb-test` : aucun reglage a l'execution ne peut la desarmer, et
//! une image construite sans elle ne la porte pas par accident. L'image le dit
//! au demarrage (`BOUCHAUD_DISQUES_INTERNES lecture_seule=1`), et chaque refus
//! est compte et journalise (`BOUCHAUD_ECRITURE_INTERNE_REFUSEE`).
//!
//! La regle elle-meme -- listes blanches, identite du support autorise -- est
//! PURE et testee sur l'hote : `stockage_regle.rs`.

use core::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

#[path = "stockage_regle.rs"]
pub mod regle;

pub use regle::{Identite, Support};

/// Les disques internes sont-ils en lecture seule dans cette image ?
pub const LECTURE_SEULE: bool = cfg!(feature = "cle-usb-test");

/// BOUCHAUD_LAB_NVME_V1 : ce que cette image a le droit d'ecrire.
pub const POLITIQUE: regle::Politique = if cfg!(feature = "cle-usb-test") {
    regle::Politique::CleUsb
} else if cfg!(feature = "lab-nvme") {
    regle::Politique::NvmeInstalle
} else {
    regle::Politique::Libre
};

#[cfg(all(feature = "cle-usb-test", feature = "lab-nvme"))]
compile_error!("cle-usb-test et lab-nvme sont deux profils exclusifs");

/// Le numero de serie du SEUL disque NVMe inscriptible d'une image `lab-nvme`
/// (`BOUCHAUD_NVME_SERIE`, grave a la construction).
pub const SERIE_AUTORISEE: Option<&str> = regle::serie_autorisee(option_env!("BOUCHAUD_NVME_SERIE"));

/// BOUCHAUD_CANAL_ATELIER_V1 : une image construite et publiee par GitHub ne
/// porte que le SHA-256 de ce numero (`BOUCHAUD_NVME_SERIE_SHA256`).
const SERIE_EMPREINTE: Option<[u8; 32]> = match option_env!("BOUCHAUD_NVME_SERIE_SHA256") {
    Some(h) => match bouchaud_update_core::manifeste::cle_hex(h) {
        Some(e) => Some(e),
        None => panic!("BOUCHAUD_NVME_SERIE_SHA256 : 64 chiffres hexadecimaux minuscules attendus"),
    },
    None => None,
};
const _: () = assert!(
    SERIE_EMPREINTE.is_none() || option_env!("BOUCHAUD_NVME_SERIE").is_none(),
    "un seul numero de serie autorise : en clair OU par empreinte"
);

/// L'identite du disque NVMe que le pilote est en train de mettre en service.
static NVME_IDENTITE: AtomicU8 = AtomicU8::new(0);

fn identite_nvme_courante() -> Identite {
    match NVME_IDENTITE.load(Ordering::Acquire) {
        2 => Identite::Autorisee,
        1 => Identite::Etrangere,
        _ => Identite::Inconnue,
    }
}

/// Appelee par le pilote NVMe des qu'il a lu `Identify Controller`, avant toute
/// entree-sortie sur ce disque.
pub fn etablit_identite_nvme(champ_serie: &[u8]) -> Identite {
    let id = match &SERIE_EMPREINTE {
        Some(e) => regle::identite_nvme_empreinte(champ_serie, e, crate::net::tls::sha256::sha256),
        None => regle::identite_nvme(champ_serie, SERIE_AUTORISEE),
    };
    NVME_IDENTITE.store(
        match id {
            Identite::Autorisee => 2,
            Identite::Etrangere => 1,
            Identite::Inconnue => 0,
        },
        Ordering::Release,
    );
    id
}

/// Le disque NVMe en service peut-il etre ecrit par cette image ?
pub fn disque_interne_inscriptible() -> bool {
    match POLITIQUE {
        regle::Politique::Libre => true,
        regle::Politique::CleUsb => false,
        regle::Politique::NvmeInstalle => identite_nvme_courante() == Identite::Autorisee,
    }
}

/// Le GUID de disque du support de demarrage autorise, grave a la
/// construction de l'image (`BOUCHAUD_MEDIA_AUTORISE`, voir
/// `tools/release/build_trigkey_image.sh`). Absent : aucun support n'est
/// autorise, l'image est entierement en lecture seule.
pub const GUID_AUTORISE: Option<[u8; 16]> = regle::guid_autorise(option_env!("BOUCHAUD_MEDIA_AUTORISE"));

/// BOUCHAUD_LAB_CANDIDAT_DEFAILLANT_V1 : l'image se verifie en cherchant ce
/// GUID dans le noyau. Un candidat `banc-ab-panique` n'atteint jamais le
/// stockage : sans cette ancre, le compilateur elimine le GUID (code
/// inatteignable) et l'image est refusee alors que la regle est la meme.
#[cfg(feature = "cle-usb-test")]
#[used]
static GUID_AUTORISE_ANCRE: [u8; 16] = match GUID_AUTORISE { Some(g) => g, None => [0; 16] };

static REFUSEES: AtomicU64 = AtomicU64::new(0);
static REFUSEES_PAR_SUPPORT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Les supports (controleur xHCI, emplacement) qui ont presente le GUID
/// autorise depuis le demarrage. Par support, et non par sonde : la meme cle
/// est lue par la boite noire PUIS par le pilote de volume, et ce n'est qu'UN
/// support. Le controleur compte : un `slot_id` est local a son controleur
/// (revue #299).
static SUPPORTS_AUTORISES: crate::kernel::sync::SpinLockIrq<regle::SupportsAutorises> =
    crate::kernel::sync::SpinLockIrq::new(regle::SupportsAutorises::neuf());
static AMBIGU: AtomicBool = AtomicBool::new(false);

fn indice(support: Support) -> usize {
    match support {
        Support::Ata => 0,
        Support::Nvme => 1,
        Support::Usb => 2,
    }
}

fn juge(support: Support, identite: Identite, classe: regle::Classe, code: u8, detail: u64) -> bool {
    let v = regle::verdict_politique(POLITIQUE, support, identite, AMBIGU.load(Ordering::Acquire), classe);
    let regle::Verdict::Refuse(raison) = v else { return true };
    let n = REFUSEES.fetch_add(1, Ordering::Relaxed) + 1;
    REFUSEES_PAR_SUPPORT[indice(support)].fetch_add(1, Ordering::Relaxed);
    // Les huit premiers, puis aux puissances de deux : un appelant qui
    // reessaie en boucle ne noie pas la console.
    if n <= 8 || n.is_power_of_two() {
        crate::serial_println!(
            "BOUCHAUD_ECRITURE_INTERNE_REFUSEE support={} commande={:#04x} detail={:#x} identite={} raison={} n={}",
            support.nom(), code, detail, identite.nom(), raison.nom(), n
        );
    }
    false
}

/// Une commande ATA peut-elle partir ? (registre de commande)
pub fn ata(commande: u8, lba: u64) -> bool {
    juge(Support::Ata, Identite::Inconnue, regle::classe_ata(commande), commande, lba)
}

/// Une entree de file de soumission NVMe peut-elle etre posee ?
pub fn nvme(admin: bool, sqe: &[u32; 16]) -> bool {
    let detail = ((admin as u64) << 63) | sqe[10] as u64 | ((sqe[11] as u64) << 32);
    juge(Support::Nvme, identite_nvme_courante(), regle::classe_nvme(admin, sqe), (sqe[0] & 0xFF) as u8, detail)
}

/// Un bloc de commande SCSI peut-il partir vers ce stockage USB ?
pub fn scsi(identite: Identite, cdb: &[u8]) -> bool {
    let lba = if cdb.len() >= 6 { u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]]) as u64 } else { 0 };
    juge(Support::Usb, identite, regle::classe_scsi(cdb), cdb.first().copied().unwrap_or(0), lba)
}

/// L'identite d'un stockage USB d'apres son bloc LBA 1, ETABLIE ET JOURNALISEE.
///
/// Un second support (autre controleur ou autre emplacement) qui presente le
/// GUID autorise rend la situation
/// AMBIGUE pour le reste de la session : plus aucune ecriture USB n'est
/// permise, sur aucun des supports. Une cle autorisee retiree puis rebranchee
/// sur un autre emplacement compte donc pour deux : le refus est le repli.
///
/// LIMITE (mesuree par `run_cle_usb_test.sh`, scenario `ambigu`) :
/// l'enumeration est sequentielle. Tant que la seconde cle n'est pas
/// arrivee, la premiere EST la seule autorisee, et sa sonde de montage lui
/// envoie `SYNCHRONIZE CACHE` (sans donnees, apres aucune ecriture : rien n'est
/// modifie). Aucun peripherique ne peut savoir qu'un autre arrivera.
pub fn etablit_identite(controleur: u64, slot: u8, bloc_lba1: Option<&[u8]>) -> Identite {
    let id = regle::identite(bloc_lba1, GUID_AUTORISE);
    if id == Identite::Autorisee && SUPPORTS_AUTORISES.lock().note(controleur, slot) {
        AMBIGU.store(true, Ordering::Release);
    }
    if LECTURE_SEULE {
        crate::serial_println!(
            "BOUCHAUD_MEDIA_IDENTITE support=usb controleur={:#x} slot={} identite={} ambigu={}",
            controleur, slot, id.nom(), AMBIGU.load(Ordering::Acquire) as u8
        );
    }
    id
}

/// (refus, refus ATA, refus NVMe, refus USB).
pub fn refusees() -> (u64, u64, u64, u64) {
    (
        REFUSEES.load(Ordering::Relaxed),
        REFUSEES_PAR_SUPPORT[0].load(Ordering::Relaxed),
        REFUSEES_PAR_SUPPORT[1].load(Ordering::Relaxed),
        REFUSEES_PAR_SUPPORT[2].load(Ordering::Relaxed),
    )
}

/// Une ligne, au demarrage, avant le premier pilote de stockage.
pub fn annonce() {
    if matches!(POLITIQUE, regle::Politique::NvmeInstalle) {
        crate::serial_println!(
            "BOUCHAUD_DISQUES_INTERNES lecture_seule=0 image=lab-nvme nvme_autorise={}",
            if SERIE_AUTORISEE.is_some() { "numero-de-serie" }
            else if SERIE_EMPREINTE.is_some() { "empreinte" } else { "aucun" },
        );
        return;
    }
    crate::serial_println!(
        "BOUCHAUD_DISQUES_INTERNES lecture_seule={} image={} media_autorise={}",
        LECTURE_SEULE as u8,
        if LECTURE_SEULE { "cle-usb-test" } else { "standard" },
        if GUID_AUTORISE.is_some() { "guid-gpt" } else { "aucun" },
    );
}

/// Le bilan, a la demande (commande `disques-internes`) ou en fin de banc.
pub fn bilan() {
    let (n, ata, nvme, usb) = refusees();
    crate::println!(
        "disques internes : lecture_seule={} refus={} (ata={} nvme={} usb={}) ambigu={}",
        LECTURE_SEULE as u8, n, ata, nvme, usb, AMBIGU.load(Ordering::Acquire) as u8
    );
    crate::serial_println!(
        "BOUCHAUD_DISQUES_INTERNES_BILAN lecture_seule={} refus={} ata={} nvme={} usb={} ambigu={}",
        LECTURE_SEULE as u8, n, ata, nvme, usb, AMBIGU.load(Ordering::Acquire) as u8
    );
}
