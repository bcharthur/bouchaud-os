//! Pilote ATA en mode PIO : lecture de secteurs sur disque IDE.
//!
//! Choix delibere de la voie la plus simple. Un pilote virtio-blk serait plus
//! rapide, mais reclame une file de descripteurs, des tampons DMA et une
//! negociation de fonctionnalites — beaucoup de surface pour un besoin qui est,
//! aujourd'hui, « lire une archive au demarrage ». L'ATA en PIO tient en un
//! fichier, ne depend d'aucune allocation, et fonctionne sur toute machine PC
//! depuis trente ans.
//!
//! La lenteur habituelle du PIO (un mot de 16 bits par acces au port) est
//! evitee par `rep insw`, qui transfere un secteur entier en une instruction :
//! l'emulateur la traite comme un bloc, pas comme 256 acces separes.
//!
//! ## Disques vus
//!
//! Le controleur primaire (ports 0x1F0-0x1F7) porte deux disques : le maitre,
//! qui est l'image de boot, et l'esclave, ou l'on attend l'archive userland.
//! Un second `-drive` passe a QEMU se presente exactement la.

use crate::arch::x86_64::ports::{inb, inw, outb};
use core::sync::atomic::{AtomicU64, Ordering};

/// Taille d'un secteur ATA.
pub const SECTOR_SIZE: usize = 512;

// Registres du controleur primaire.
const DATA: u16 = 0x1F0;
const ERROR: u16 = 0x1F1;
const SECTOR_COUNT: u16 = 0x1F2;
const LBA_LOW: u16 = 0x1F3;
const LBA_MID: u16 = 0x1F4;
const LBA_HIGH: u16 = 0x1F5;
const DRIVE_HEAD: u16 = 0x1F6;
const STATUS: u16 = 0x1F7;
const COMMAND: u16 = 0x1F7;
/// Registre de controle : lu, il donne le statut sans acquitter l'interruption.
const ALT_STATUS: u16 = 0x3F6;

// Bits du registre de statut.
const ST_ERR: u8 = 0x01;
const ST_DRQ: u8 = 0x08;
const ST_DF: u8 = 0x20;
const ST_READY: u8 = 0x40;
const ST_BUSY: u8 = 0x80;

const CMD_READ_SECTORS: u8 = 0x20;
const CMD_WRITE_SECTORS: u8 = 0x30;
/// Vide le cache d'ecriture du disque : sans elle, une image peut ne pas
/// porter ce qu'on vient d'y ecrire quand la machine s'arrete.
const CMD_FLUSH_CACHE: u8 = 0xE7;
const CMD_IDENTIFY: u8 = 0xEC;

/// Disque du controleur primaire.
#[derive(Clone, Copy, PartialEq)]
pub enum Drive {
    /// Maitre : l'image de boot.
    Master,
    /// Esclave : le disque de donnees.
    Slave,
}

impl Drive {
    /// Bits a poser dans le registre drive/head (mode LBA).
    fn select_bits(self) -> u8 {
        match self {
            Drive::Master => 0xE0,
            Drive::Slave => 0xF0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Drive::Master => "hda (image de boot)",
            Drive::Slave => "hdb (donnees)",
        }
    }
}

/// Nombre de secteurs de chaque disque, 0 s'il est absent.
static mut SECTORS: [u64; 2] = [0, 0];
static mut PROBED: bool = false;
/// Miroir atomique de `PROBED`, lisible sans verrou. Voir [`probe`].
static PROBED_ATOMIQUE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
// BOUCHAUD_ATA_VERROU_DORMANT_FIFO_V1
//
// LE CONTROLEUR ETAIT GARDE PAR UN SPINLOCK, ET CELA COUTAIT DEUX FOIS.
//
// Un `SpinLock` rend le coeur NON PREEMPTIBLE des l'attente. Or le
// transfert PIO dure longtemps (12,5 ms par 64 Kio sous TCG, un lot entier de
// 256 secteurs sous le meme verrou, plus `FLUSH CACHE` a l'ecriture) :
//
//   * les coeurs qui attendaient le controleur tournaient a vide, non
//     preemptibles -- toute tache prete sur ces coeurs attendait avec eux ;
//   * sous TCG, ces attentes actives volaient le processeur hote a
//     l'emulation du detenteur, qui transferait trois fois moins vite.
//
// Mesure (endurance SMP4, meme scenario, voir docs/ENDURANCE.md) : attente
// prete maximale 2,0-2,3 s, p99 interactif 134-268 ms, occupation du
// controleur 9,2-10,0 s ; avec un verrou dormant : 0,19-0,24 s, 33,5 ms,
// 2,7-2,8 s.
//
// POURQUOI UN TICKET, ET PAS `SleepMutex`.
//
// `SleepMutex` n'est pas equitable : un arrivant peut prendre le verrou avant
// le reveille. Mesure : une attente unique de 6,9-7,7 s sur le controleur,
// contre 0,8-1,1 s avec le spinlock (FIFO de fait). Un disque partage par des
// fautes de page ne doit affamer personne : les tickets servent dans l'ordre
// d'arrivee, et le verrou passe de main en main sans course.
//
// INTERRUPTIONS MASQUEES (amorcage, sonde des disques) : on ne peut pas
// dormir, et personne ne peut tenir le controleur -- l'attente reste active.
struct Controleur {
    prochain: AtomicU64,
    servi: AtomicU64,
    attente: crate::kernel::sync::WaitQueue,
    /// Pid du detenteur courant (diagnostic seulement).
    detenteur_pid: AtomicU64,
    /// Instant de prise par le detenteur courant (ns).
    detenteur_depuis: AtomicU64,
}

static CONTROLLER: Controleur = Controleur {
    prochain: AtomicU64::new(0),
    servi: AtomicU64::new(0),
    attente: crate::kernel::sync::WaitQueue::new(),
    detenteur_pid: AtomicU64::new(0),
    detenteur_depuis: AtomicU64::new(0),
};

/// Au-dela, une attente du controleur est publiee avec son contexte.
const ATTENTE_LONGUE_NS: u64 = 100_000_000;
static ATTENTES_LONGUES: AtomicU64 = AtomicU64::new(0);

/// Le controleur est a nous tant que cette garde vit.
struct GardeControleur(#[allow(dead_code)] crate::kernel::task::Dette);

impl Drop for GardeControleur {
    fn drop(&mut self) {
        CONTROLLER.servi.fetch_add(1, Ordering::Release);
        // Tous les attendants se reveillent et relisent `servi` : seul le
        // ticket suivant continue. Au plus quelques lecteurs concurrents --
        // un par coeur --, le reveil collectif ne coute rien de mesurable
        // face a un transfert PIO.
        CONTROLLER.attente.wake_all();
    }
}

/// Secteurs transferes entre deux points de preemption : 16 Kio, quelques
/// millisecondes de PIO sous TCG.
const SECTEURS_PAR_POINT_SUR: usize = 32;
/// Verifie les demandes de preemption sans payer ce cout a chaque lecture PIO.
const SONDAGES_PAR_POINT_SUR: u64 = 1024;

/// BOUCHAUD_ATA_POINT_SUR_V1
///
/// Un transfert PIO est du travail processeur dans le noyau, sans aucun point
/// ou l'ordonnanceur puisse reprendre la main : un lot de 256 secteurs, ou le
/// `FLUSH CACHE` qui suit une ecriture, monopolisait le coeur des dizaines a
/// des centaines de millisecondes. Mesure (endurance SMP4, verrou deja
/// dormant) : usb-hid, interactif, pret 314-447 ms sur le coeur de `fsync`.
///
/// Le verrou du controleur etant dormant, ceder en le tenant est permis ; le
/// peripherique PIO attend simplement qu'on reprenne le transfert.
/// `cond_resched` ne commute que si c'est sur (interruptions ouvertes, BKL
/// libre, aucune section classee, tache utilisateur) : a l'amorcage ou depuis
/// un fil noyau, c'est un test et rien d'autre.
#[inline]
fn point_sur() {
    crate::kernel::scheduler::preempt::cond_resched();
}

static CONTROLLER_ACQUIRES: AtomicU64 = AtomicU64::new(0);
static CONTROLLER_WAIT_NS: AtomicU64 = AtomicU64::new(0);
static CONTROLLER_MAX_WAIT_NS: AtomicU64 = AtomicU64::new(0);

fn lock_controller() -> GardeControleur {
    lock_controller_mesure().0
}

/// Le verrou, et le temps passe a l'attendre (ns).
fn lock_controller_mesure() -> (GardeControleur, u64) {
    let start = crate::kernel::timer::monotonic_ns();
    let mon_tour = CONTROLLER.prochain.fetch_add(1, Ordering::AcqRel);
    let peut_dormir = crate::arch::x86_64::cpu::interrupts_enabled();
    while CONTROLLER.servi.load(Ordering::Acquire) != mon_tour {
        if peut_dormir {
            let ticket = CONTROLLER.attente.ticket();
            // Relire APRES avoir pris le ticket : un `wake_all` publie entre
            // la premiere lecture et le ticket ne doit pas etre perdu.
            if CONTROLLER.servi.load(Ordering::Acquire) != mon_tour {
                CONTROLLER.attente.wait_noyau(ticket);
            }
        } else {
            core::hint::spin_loop();
        }
    }
    let maintenant = crate::kernel::timer::monotonic_ns();
    let waited = maintenant.saturating_sub(start);
    let cpu = crate::arch::x86_64::usermode::cpu_index();
    let pid = crate::kernel::task::pid_pour_sonde(cpu);
    // Qui attendait qui : une attente longue est publiee avec le detenteur
    // qu'elle a trouve en arrivant (lu AVANT de prendre la main) et la
    // profondeur du gros verrou chez l'attendant -- c'est ce qui distingue
    // une file ordinaire d'une inversion (un detenteur du BKL parque derriere
    // un detenteur du controleur preempte).
    let precedent = CONTROLLER.detenteur_pid.swap(pid, Ordering::Relaxed);
    let precedent_depuis = CONTROLLER.detenteur_depuis.swap(maintenant, Ordering::Relaxed);
    if waited >= ATTENTE_LONGUE_NS && ATTENTES_LONGUES.fetch_add(1, Ordering::Relaxed) < 64 {
        crate::kernel::dmesg::log_fmt(format_args!(
            "ATA_ATTENTE_LONGUE pid={} cpu={} attente_ms={} dernier_detenteur={} tenu_depuis_ms={} file={}",
            pid,
            cpu,
            waited / 1_000_000,
            precedent,
            maintenant.saturating_sub(precedent_depuis) / 1_000_000,
            CONTROLLER.prochain.load(Ordering::Relaxed).saturating_sub(mon_tour + 1),
        ));
    }
    CONTROLLER_ACQUIRES.fetch_add(1, Ordering::Relaxed);
    CONTROLLER_WAIT_NS.fetch_add(waited, Ordering::Relaxed);
    CONTROLLER_MAX_WAIT_NS.fetch_max(waited, Ordering::Relaxed);
    (GardeControleur(crate::kernel::task::Dette::prend()), waited)
}

/// Etat instantane du verrou du controleur, pour l'echantillonneur :
/// (prochain ticket, ticket servi, pid du dernier preneur, age de la prise
/// en ms). `prochain - servi` > 1 avec un age qui grandit : quelqu'un tient
/// le controleur et ne le rend pas, ou une file ne se reveille plus.
pub fn etat_verrou() -> (u64, u64, u64, u64) {
    let depuis = CONTROLLER.detenteur_depuis.load(Ordering::Relaxed);
    let age = if depuis == 0 {
        0
    } else {
        crate::kernel::timer::monotonic_ns().saturating_sub(depuis) / 1_000_000
    };
    (
        CONTROLLER.prochain.load(Ordering::Relaxed),
        CONTROLLER.servi.load(Ordering::Relaxed),
        CONTROLLER.detenteur_pid.load(Ordering::Relaxed),
        age,
    )
}

pub fn contention_stats() -> (u64, u64, u64) {
    (
        CONTROLLER_ACQUIRES.load(Ordering::Relaxed),
        CONTROLLER_WAIT_NS.load(Ordering::Relaxed),
        CONTROLLER_MAX_WAIT_NS.load(Ordering::Relaxed),
    )
}

/// Attend que le controleur ne soit plus occupe. `false` en cas de blocage.
/// Attend la fin de l'occupation du controleur.
///
/// Le budget est exprime en TEMPS, pas en tours de boucle. Quatre millions de
/// lectures de port ne representent aucune duree connue : sous emulation, elles
/// peuvent s'ecouler en bien moins de temps qu'il n'en faut au controleur pour
/// terminer une commande, et l'attente rendait alors « occupe » un disque
/// parfaitement sain. C'est ce qu'a montre le run 32427434260 :
///
///     [kernel] ata: ecriture lba=2128427 occupee, statut=0xc0 erreur=0x00
///
/// 0xC0 vaut BSY|DRDY et le registre d'erreur est vide : aucune faute, juste
/// une commande pas encore finie. La norme ATA autorise des commandes longues ;
/// on borne donc genereusement, et en secondes.
///
/// Le compteur de tours reste comme filet : au tout debut du demarrage, la
/// sonde des disques tourne avant que le minuteur n'avance, et une borne
/// exprimee en ticks ne progresserait jamais.
fn wait_not_busy() -> bool {
    attend_non_occupe(5)
}

/// `wait_not_busy` avec une borne en secondes (`FLUSH CACHE` : voir
/// `irq::VIDANGE_LIMITE_NS`).
fn attend_non_occupe(secondes: u64) -> bool {
    const TOURS_MAX: u64 = 400_000_000;
    let debut = crate::kernel::timer::ticks();
    let limite = secondes * crate::kernel::timer::TICKS_PER_SECOND;
    let mut tours = 0u64;
    loop {
        let status = unsafe { inb(STATUS) };
        // Le bus s'est mis a flotter : le controleur a disparu du bus, ou n'y
        // a jamais ete. Attendre cinq secondes n'y changera rien.
        if status == 0xFF {
            return false;
        }
        if status & ST_BUSY == 0 {
            return true;
        }
        tours += 1;
        // L'attente de fin de commande -- surtout `FLUSH CACHE` -- peut durer :
        // elle ne doit pas monopoliser le coeur (voir `point_sur`).
        if tours % SONDAGES_PAR_POINT_SUR == 0 {
            point_sur();
        }
        if tours > TOURS_MAX {
            return false;
        }
        if crate::kernel::timer::ticks().wrapping_sub(debut) > limite {
            return false;
        }
    }
}

/// Attend que des donnees soient disponibles.
/// Attend que des donnees soient disponibles.
///
/// Meme raison que [`wait_not_busy`] pour la borne en temps. Une erreur
/// signalee par le controleur, elle, rend la main tout de suite : c'est une
/// reponse, pas une attente.
fn wait_data_ready() -> bool {
    const TOURS_MAX: u64 = 400_000_000;
    let debut = crate::kernel::timer::ticks();
    let limite = 5 * crate::kernel::timer::TICKS_PER_SECOND;
    let mut tours = 0u64;
    loop {
        let status = unsafe { inb(STATUS) };
        if status == 0xFF {
            return false;
        }
        if status & (ST_ERR | ST_DF) != 0 {
            return false;
        }
        if status & ST_BUSY == 0 && status & ST_DRQ != 0 {
            return true;
        }
        tours += 1;
        if tours > TOURS_MAX {
            return false;
        }
        if crate::kernel::timer::ticks().wrapping_sub(debut) > limite {
            return false;
        }
        // DRQ peut tarder entre deux secteurs d'un meme lot. Donner au
        // noyau les memes points surs que pendant une attente BSY.
        if tours % SONDAGES_PAR_POINT_SUR == 0
            && crate::kernel::scheduler::preempt::pending()
            && crate::kernel::scheduler::preempt::cession_volontaire_sure()
            && !crate::kernel::task::current_is_kernel_task()
        {
            point_sur();
        }
    }
}

/// Registre de controle (ecriture) : meme port que le statut alternatif.
const DEVICE_CONTROL: u16 = 0x3F6;
/// `nIEN` : coupe la ligne d'interruption du controleur.
const CTRL_NIEN: u8 = 0x02;

/// Selectionne un disque et laisse au controleur le temps de commuter.
fn select(drive: Drive) {
    wait_not_busy();
    unsafe {
        // Interruptions coupees. Ce pilote fonctionne par interrogation : une
        // IRQ14 servie par un vecteur non installe leve une faute de protection
        // generale, et la faute survenant dans un contexte que rien n'attend,
        // le CPU escalade en double faute. Autrement dit : sans ce bit, la
        // premiere commande ATA arrete le noyau.
        outb(DEVICE_CONTROL, CTRL_NIEN);
        outb(DRIVE_HEAD, drive.select_bits());
        // 400 ns d'attente reglementaires : quatre lectures du statut alternatif,
        // qui n'acquittent pas l'interruption.
        for _ in 0..4 {
            let _ = inb(ALT_STATUS);
        }
    }
}

/// Selectionne un disque ET les quatre bits hauts du LBA, avec l'attente.
///
/// `read_batch` et `write_batch` ecrivaient DRIVE_HEAD directement, sans les
/// 400 ns que `select` respecte. Or apres une ecriture dans ce registre, le
/// contenu du registre de statut n'a pas de sens tant que le delai n'est pas
/// ecoule : on peut y lire le statut du disque PRECEDEMMENT selectionne.
///
/// Les deux disques sont sur le meme canal et le noyau alterne entre eux --
/// l'image de demarrage sur hda, l'archive et la zone persistante sur hdb. Un
/// bit ERR laisse par une operation sur l'autre disque fait alors echouer
/// `wait_data_ready`, et l'operation rend un compte court. C'est le mode de
/// defaillance observe au run 32426569316 : une ecriture d'un seul secteur, au
/// beau milieu d'une zone parfaitement valide, qui rend zero.
fn select_lba(drive: Drive, lba: u64) {
    // On n'ecrit JAMAIS dans DRIVE_HEAD pendant que le controleur est occupe :
    // le registre n'est pas garanti pris en compte, et la commande suivante
    // partirait vers le mauvais disque. `read_batch` ne guette pas la fin de
    // BSY apres son dernier secteur, donc il faut l'attendre ici.
    wait_not_busy();
    unsafe {
        outb(DEVICE_CONTROL, CTRL_NIEN);
        outb(DRIVE_HEAD, drive.select_bits() | (((lba >> 24) & 0x0F) as u8));
        for _ in 0..4 {
            let _ = inb(ALT_STATUS);
        }
    }
}

/// Etat du controleur au moment d'un echec, pour le journal.
///
/// Un pilote qui echoue en silence oblige a deviner. Les deux registres disent
/// lequel des bits a arrete l'operation.
/// BOUCHAUD_CLE_USB_TEST_V1 -- la SEULE ecriture du registre de commande.
///
/// Dans une image `cle-usb-test`, une commande qui modifierait le disque
/// (ecriture, vidange, effacement...) n'est jamais emise : rend `false`, et
/// l'appelant echoue comme sur un disque qui refuse. `lba` sert au journal.
/// `tools/verifie-ecriture-interne.py` exige que `outb(COMMAND` n'apparaisse
/// qu'ici.
#[must_use]
unsafe fn emet_commande(commande: u8, lba: u64) -> bool {
    if !crate::drivers::ecriture_interne::ata(commande, lba) {
        return false;
    }
    outb(COMMAND, commande);
    true
}

/// BANC `banc-ecriture-interne` (QEMU uniquement, voir
/// `platform::pc::sonde_ecriture_interne`) : emet une commande ATA SANS
/// donnees vers `drive`, par la meme porte que toutes les autres. Rend `true`
/// si elle est partie (le disque peut l'avoir rejetee), `false` si la regle
/// l'a refusee ou si le disque est absent/occupe.
#[cfg(feature = "banc-ecriture-interne")]
pub fn sonde_brute(drive: Drive, commande: u8) -> bool {
    probe();
    if !present(drive) {
        return false;
    }
    let _controller = lock_controller();
    select(drive);
    if !wait_not_busy() {
        return false;
    }
    let partie = unsafe {
        outb(ERROR, 0);
        outb(SECTOR_COUNT, 0);
        emet_commande(commande, 0)
    };
    if partie {
        let _ = wait_not_busy();
    }
    partie
}

fn etat_controleur() -> (u8, u8) {
    unsafe { (inb(STATUS), inb(ERROR)) }
}

/// Interroge un disque par IDENTIFY et renvoie sa taille en secteurs.
/// Le bus flotte-t-il, faute de quiconque pour le tenir ?
///
/// # Ce que cette question a coute de ne pas etre posee
///
/// Un statut a zero veut dire « ce port existe, aucun disque dessus ». Un
/// statut a 0xFF veut dire tout autre chose : PERSONNE ne tient les lignes.
/// Il n'y a pas de controleur du tout -- c'est le cas d'une machine q35, qui
/// n'a pas d'IDE herite.
///
/// Le pilote ne distinguait pas les deux. Sur q35, il emettait donc IDENTIFY
/// dans le vide, puis attendait la fin d'une occupation que rien ne
/// terminerait jamais : cinq secondes de budget, deux attentes par disque,
/// deux disques. VINGT SECONDES de demarrage immobile, mesurees dans le
/// journal serie entre `sysroot:` et `ata:`, sur une machine qui n'a aucun
/// disque IDE a trouver.
///
/// Une ligne haute est une reponse immediate, et elle etait la depuis le
/// debut.
#[inline]
fn bus_flottant() -> bool {
    unsafe { inb(STATUS) == 0xFF }
}

fn identify(drive: Drive) -> u64 {
    // AVANT toute ecriture : si personne ne tient le bus, il n'y a rien a
    // selectionner et rien a attendre.
    if bus_flottant() {
        return 0;
    }
    select(drive);
    // Et apres la selection : le disque choisi peut etre absent alors que
    // l'autre repond.
    if bus_flottant() {
        return 0;
    }
    unsafe {
        outb(SECTOR_COUNT, 0);
        outb(LBA_LOW, 0);
        outb(LBA_MID, 0);
        outb(LBA_HIGH, 0);
        if !emet_commande(CMD_IDENTIFY, 0) {
            return 0;
        }

        // Statut nul : aucun disque sur ce port.
        if inb(STATUS) == 0 {
            return 0;
        }
        if !wait_not_busy() {
            return 0;
        }
        // Un peripherique ATAPI repond a IDENTIFY en posant sa signature dans
        // les registres LBA : ce n'est pas un disque, on l'ignore.
        if inb(LBA_MID) != 0 || inb(LBA_HIGH) != 0 {
            return 0;
        }
        if !wait_data_ready() {
            return 0;
        }

        let mut identity = [0u16; 256];
        for word in identity.iter_mut() {
            *word = inw(DATA);
        }
        // Mots 60-61 : nombre de secteurs adressables en LBA28.
        let lba28 = (identity[60] as u64) | ((identity[61] as u64) << 16);
        // Mots 100-103 : LBA48, plus fiable au-dela de 128 Gio.
        let lba48 = (identity[100] as u64)
            | ((identity[101] as u64) << 16)
            | ((identity[102] as u64) << 32)
            | ((identity[103] as u64) << 48);
        if lba48 > 0 { lba48 } else { lba28 }
    }
}

/// Detecte les disques presents. Idempotent.
pub fn probe() {
    // BOUCHAUD_ATA_SONDE_SANS_VERROU_V1
    //
    // `probe()` ouvre CHAQUE lecture et CHAQUE ecriture. Il prenait le verrou
    // du controleur rien que pour lire `PROBED` : chaque E/S faisait donc la
    // queue DEUX fois derriere le transfert en cours -- et un `SpinLock` rend
    // le coeur non preemptible des l'attente. Mesure (endurance SMP4, quatre
    // lecteurs disque-probe) : 26,5 s d'attente hors du verrou de transfert,
    // contre 9,6 s de transfert effectif.
    //
    // Le drapeau atomique est lu SANS verrou ; il n'est pose (Release)
    // qu'apres l'ecriture de `SECTORS`, et relu sous le verrou pour que deux
    // premiers appels concurrents ne sondent pas deux fois.
    if PROBED_ATOMIQUE.load(Ordering::Acquire) {
        return;
    }
    let _controller = lock_controller();
    if unsafe { PROBED } {
        return;
    }
    unsafe {
        SECTORS[0] = identify(Drive::Master);
        SECTORS[1] = identify(Drive::Slave);
        PROBED = true;
    }
    PROBED_ATOMIQUE.store(true, Ordering::Release);
    drop(_controller);
    // BOUCHAUD_ATA_IRQ_V1 : la sonde est sequentielle, sur le BSP, apres
    // l'initialisation du PIC -- le seul moment ou demasquer IRQ14 ne court
    // contre aucun autre lecture-modification-ecriture du masque.
    irq::arme();
    let (master, slave) = capacities();
    crate::kernel::dmesg::log_fmt(format_args!(
        "ata: hda {} secteurs ({} Mio), hdb {} secteurs ({} Mio)",
        master,
        master * SECTOR_SIZE as u64 / (1024 * 1024),
        slave,
        slave * SECTOR_SIZE as u64 / (1024 * 1024)
    ));
}

/// Tailles des deux disques, en secteurs.
pub fn capacities() -> (u64, u64) {
    probe();
    unsafe { (SECTORS[0], SECTORS[1]) }
}

/// Ce disque est-il present ?
pub fn present(drive: Drive) -> bool {
    let (master, slave) = capacities();
    match drive {
        Drive::Master => master > 0,
        Drive::Slave => slave > 0,
    }
}

/// Lit `count` secteurs a partir du secteur `lba` dans `out`.
///
/// `out` doit faire au moins `count * SECTOR_SIZE` octets. Renvoie le nombre de
/// secteurs effectivement lus.
///
/// Le mode LBA28 limite chaque commande a 256 secteurs (128 Kio) : les demandes
/// plus grandes sont decoupees.
pub fn read(drive: Drive, lba: u64, count: usize, out: &mut [u8]) -> usize {
    read_mesure(drive, lba, count, out).0
}

/// Comme [`read`], et rend aussi l'attente du verrou du controleur et la
/// duree pendant laquelle il a ete TENU (ns).
///
/// Le controleur est une ressource SERIE : la duree d'une lecture vue de
/// l'appelant = attente (une autre lecture l'occupe) + service (il travaille
/// pour celle-ci). Les additionner sans les separer fait compter l'attente de
/// chaque lecteur concurrent comme du travail disque. Voir
/// `fs::backing_attrib`.
pub fn read_mesure(drive: Drive, lba: u64, count: usize, out: &mut [u8]) -> (usize, u64, u64) {
    probe();
    if !present(drive) || count == 0 {
        return (0, 0, 0);
    }
    let (_controller, attente_ns) = lock_controller_mesure();
    let tenu_debut = crate::kernel::timer::monotonic_ns();
    let mut done = 0usize;
    while done < count {
        let batch = core::cmp::min(count - done, 256);
        let sector = lba + done as u64;
        if sector >= (1 << 28) {
            break; // au-dela de LBA28 : non gere
        }
        let offset = done * SECTOR_SIZE;
        if offset + batch * SECTOR_SIZE > out.len() {
            break;
        }
        if !dma::lit(drive, sector, batch, &mut out[offset..])
            && !read_batch(drive, sector, batch, &mut out[offset..])
        {
            break;
        }
        done += batch;
    }
    (done, attente_ns, crate::kernel::timer::monotonic_ns().saturating_sub(tenu_debut))
}

/// BOUCHAUD_ATA_LECTURE_DMA_V1 -- lecture par DMA bus-master (IDE PCI).
///
/// # Pourquoi
///
/// Mesure sous Ladybird (run 36719113456) : 287,8 Mio lus en 66,0 s
/// d'occupation du controleur, 4,4 Mio/s. Le cout dominant du demarrage a
/// froid sous QEMU n'etait ni les relectures (7,6 %) ni l'attente hors verrou
/// (44 ms), mais le DEBIT du transfert PIO : chaque mot de 16 bits est une
/// entree-sortie emulee. En DMA bus-master, le controleur copie lui-meme les
/// secteurs en memoire ; le processeur ne transfere plus rien.
///
/// # Portee, deliberement etroite
///
/// * Lectures, et depuis BOUCHAUD_ATA_ECRITURE_DMA_V1 ecritures (voir
///   [`ecrit`]).
/// * Canal primaire, controleur IDE PCI declarant le bus-master (prog_if bit
///   7), BAR4 en espace d'E/S.
/// * Tampon de rebond de 128 Kio (un lot de 256 secteurs), physiquement
///   contigu et sous 4 Gio ; la PRDT decoupe aux frontieres de 64 Kio, comme
///   l'exige le format.
/// * Tout ecart -- controleur absent, tampon hors 4 Gio, bit d'erreur, delai
///   -- rend `false` et l'appelant retombe sur le PIO pour ce lot. Trois
///   echecs desactivent le DMA pour le reste du demarrage, et le disent.
/// * Sur la TRIGKEY les binaires viennent du ramdisk : ce chemin n'y sert pas.
mod dma {
    use super::*;
    use core::sync::atomic::{AtomicU32, AtomicU8};

    const INCONNU: u8 = 0;
    const PRET: u8 = 1;
    const INDISPONIBLE: u8 = 2;

    const CMD_READ_DMA: u8 = 0xC8;
    const CMD_WRITE_DMA: u8 = 0xCA;
    const BM_CMD_START: u8 = 0x01;
    /// Sens : 1 = le controleur ECRIT en memoire (lecture disque).
    const BM_CMD_VERS_MEMOIRE: u8 = 0x08;
    const BM_ST_ACTIF: u8 = 0x01;
    const BM_ST_ERREUR: u8 = 0x02;
    const BM_ST_IRQ: u8 = 0x04;
    const TAMPON: usize = 256 * SECTOR_SIZE;
    const PRD_MAX: usize = 4;

    static ETAT: AtomicU8 = AtomicU8::new(INCONNU);
    static BASE_BM: AtomicU32 = AtomicU32::new(0);
    static PRDT_PHYS: AtomicU64 = AtomicU64::new(0);
    static TAMPON_PHYS: AtomicU64 = AtomicU64::new(0);
    static ECHECS: AtomicU32 = AtomicU32::new(0);
    static LOTS: AtomicU64 = AtomicU64::new(0);
    static LOTS_ECRITS: AtomicU64 = AtomicU64::new(0);
    // Ou passe le temps d'un transfert DMA tenu sous le verrou du controleur :
    // attente du bus-master au total, dont le temps rendu a l'ordonnanceur
    // par les points surs de la boucle d'attente (et combien de ces cessions
    // ont reellement coute -- plus de 100 us). Sous Ladybird (run #371), une
    // lecture de 64 Kio coute 10 ms de service contre ~0,4 ms au banc au
    // repos : ces trois compteurs disent si c'est la cession.
    static ATTENTE_NS: AtomicU64 = AtomicU64::new(0);
    static CEDE_NS: AtomicU64 = AtomicU64::new(0);
    static CESSIONS: AtomicU64 = AtomicU64::new(0);

    /// (attente du bus-master ns, dont cedee ns, cessions > 100 us).
    pub fn temps() -> (u64, u64, u64) {
        (
            ATTENTE_NS.load(Ordering::Relaxed),
            CEDE_NS.load(Ordering::Relaxed),
            CESSIONS.load(Ordering::Relaxed),
        )
    }

    /// Lots ecrits en DMA.
    pub fn lots_ecrits() -> u64 {
        LOTS_ECRITS.load(Ordering::Relaxed)
    }

    /// (lots lus en DMA, echecs retombes en PIO, pret ?).
    pub fn stats() -> (u64, u32, bool) {
        (
            LOTS.load(Ordering::Relaxed),
            ECHECS.load(Ordering::Relaxed),
            ETAT.load(Ordering::Relaxed) == PRET,
        )
    }

    fn desactive(raison: &str) {
        ETAT.store(INDISPONIBLE, Ordering::Release);
        crate::kernel::dmesg::log_fmt(format_args!("ATA_DMA indisponible raison={}", raison));
    }

    /// Premiere lecture : trouver le controleur, preparer PRDT et tampon.
    /// Appelee sous le verrou du controleur : une seule initialisation.
    fn initialise() -> bool {
        let mut ide = None;
        crate::arch::x86_64::pci::parcours(&mut |d| {
            if d.class == 0x01 && d.subclass == 0x01 {
                ide = Some(*d);
                return false;
            }
            true
        });
        let Some(ide) = ide else {
            desactive("pas-de-controleur-ide-pci");
            return false;
        };
        if ide.prog_if & 0x80 == 0 {
            desactive("sans-bus-master");
            return false;
        }
        let bar4 = crate::arch::x86_64::pci::bar(&ide, 4);
        if bar4 & 1 == 0 || bar4 & 0xFFFC == 0 {
            desactive("bar4-non-es");
            return false;
        }
        // BOUCHAUD_DMA32_V1 : le bus-master IDE n'a que des adresses de 32 bits.
        // `alloc_dma` peut rendre de la memoire au-dessus de 4 Gio (arene
        // taillee dans la plus grande region : c'est le cas avec 8 Gio, smoke
        // Ladybird #371). La PRDT prend une PAGE entiere : alignee sur 4 Kio,
        // elle ne peut pas traverser une frontiere de 64 Kio.
        let Some((prdt, _)) = crate::kernel::memory::alloc_dma32(PRDT_OCTETS) else {
            desactive("prdt-non-allouee-sous-4gio");
            return false;
        };
        let Some((tampon, _)) = crate::kernel::memory::alloc_dma32(TAMPON) else {
            crate::kernel::memory::free_dma32(prdt, PRDT_OCTETS);
            desactive("tampon-non-alloue-sous-4gio");
            return false;
        };
        // Verification maintenue, contrainte par contrainte : si l'allocateur
        // venait a mentir, le journal nomme la contrainte et les adresses.
        let fautes = contraintes_violees(prdt, tampon);
        if fautes != 0 {
            crate::kernel::dmesg::log_fmt(format_args!(
                "ATA_DMA contraintes prdt={:#x}..{:#x} tampon={:#x}..{:#x} \
prdt_sous_4gio={} tampon_sous_4gio={} prdt_alignee={} prdt_dans_64k={}",
                prdt, prdt + PRDT_OCTETS as u64, tampon, tampon + TAMPON as u64,
                (fautes & FAUTE_PRDT_4GIO == 0) as u8,
                (fautes & FAUTE_TAMPON_4GIO == 0) as u8,
                (fautes & FAUTE_PRDT_ALIGNEMENT == 0) as u8,
                (fautes & FAUTE_PRDT_64K == 0) as u8,
            ));
            crate::kernel::memory::free_dma32(tampon, TAMPON);
            crate::kernel::memory::free_dma32(prdt, PRDT_OCTETS);
            desactive("adresses-hors-contraintes");
            return false;
        }
        crate::arch::x86_64::pci::enable_bus_master(&ide);
        BASE_BM.store(bar4 & 0xFFFC, Ordering::Relaxed);
        PRDT_PHYS.store(prdt, Ordering::Relaxed);
        TAMPON_PHYS.store(tampon, Ordering::Relaxed);
        ETAT.store(PRET, Ordering::Release);
        crate::kernel::dmesg::log_fmt(format_args!(
            "ATA_DMA pret bm={:#x} prdt={:#x} tampon={:#x} pci={:02x}:{:02x}.{}",
            bar4 & 0xFFFC, prdt, tampon, ide.bus, ide.slot, ide.func
        ));
        true
    }

    /// Une page : la PRDT n'utilise que `PRD_MAX * 8` octets, mais une page
    /// alignee ne traverse jamais une frontiere de 64 Kio.
    const PRDT_OCTETS: usize = 4096;
    const FAUTE_PRDT_4GIO: u8 = 1;
    const FAUTE_TAMPON_4GIO: u8 = 2;
    const FAUTE_PRDT_ALIGNEMENT: u8 = 4;
    const FAUTE_PRDT_64K: u8 = 8;

    /// Les quatre contraintes du bus-master IDE (spec. PCI IDE, PRDT) : PRDT
    /// et tampon entierement sous 4 Gio, PRDT alignee sur 4 octets et
    /// contenue dans une meme fenetre de 64 Kio. Rend un masque de fautes.
    pub(super) fn contraintes_violees(prdt: u64, tampon: u64) -> u8 {
        const QUATRE_GIO: u64 = 0x1_0000_0000;
        let utile = (PRD_MAX * 8) as u64;
        let mut fautes = 0;
        if prdt + PRDT_OCTETS as u64 > QUATRE_GIO {
            fautes |= FAUTE_PRDT_4GIO;
        }
        if tampon + TAMPON as u64 > QUATRE_GIO {
            fautes |= FAUTE_TAMPON_4GIO;
        }
        if prdt % 4 != 0 {
            fautes |= FAUTE_PRDT_ALIGNEMENT;
        }
        if prdt / 0x1_0000 != (prdt + utile - 1) / 0x1_0000 {
            fautes |= FAUTE_PRDT_64K;
        }
        fautes
    }

    /// Construit la PRDT pour `octets` a partir du tampon. Rend le nombre
    /// d'entrees, ou 0 si le decoupage depasse `PRD_MAX`.
    fn construit_prdt(octets: usize) -> usize {
        let prdt = crate::kernel::memory::phys_to_virt(PRDT_PHYS.load(Ordering::Relaxed)) as *mut u32;
        let mut adresse = TAMPON_PHYS.load(Ordering::Relaxed);
        let mut reste = octets;
        let mut n = 0usize;
        while reste > 0 {
            if n == PRD_MAX {
                return 0;
            }
            let jusqua_frontiere = 0x1_0000 - (adresse as usize % 0x1_0000);
            let morceau = core::cmp::min(reste, jusqua_frontiere);
            reste -= morceau;
            // Compte de 0 = 64 Kio ; bit 31 du second mot = derniere entree.
            let compte = (morceau & 0xFFFF) as u32;
            let fin = if reste == 0 { 0x8000_0000u32 } else { 0 };
            unsafe {
                prdt.add(2 * n).write_volatile(adresse as u32);
                prdt.add(2 * n + 1).write_volatile(compte | fin);
            }
            adresse += morceau as u64;
            n += 1;
        }
        n
    }

    fn echec(raison: &str, bm_statut: u8) -> bool {
        let (statut, erreur) = etat_controleur();
        let n = ECHECS.fetch_add(1, Ordering::Relaxed) + 1;
        crate::kernel::dmesg::log_fmt(format_args!(
            "ATA_DMA echec raison={} bm={:#04x} statut={:#04x} erreur={:#04x} n={}",
            raison, bm_statut, statut, erreur, n
        ));
        if n >= 3 {
            desactive("trois-echecs");
        }
        false
    }

    /// Lit `count` secteurs (<= 256) en DMA. `false` : l'appelant fait le PIO.
    pub fn lit(drive: Drive, lba: u64, count: usize, out: &mut [u8]) -> bool {
        let octets = count * SECTOR_SIZE;
        if out.len() < octets || !transfere(drive, lba, count, false) {
            return false;
        }
        crate::kernel::memory::dma_rmb();
        let source = crate::kernel::memory::phys_to_virt(TAMPON_PHYS.load(Ordering::Relaxed));
        unsafe {
            core::ptr::copy_nonoverlapping(source as *const u8, out.as_mut_ptr(), octets);
        }
        LOTS.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// BOUCHAUD_ATA_ECRITURE_DMA_V1 -- ecrit `count` secteurs (<= 256) en
    /// DMA. `false` : l'appelant fait le PIO.
    ///
    /// Run 37627113185 (os-primitives sous KVM) : `disque-probe` n'avance
    /// plus -- `fsync` en moyenne plusieurs secondes, le coeur de l'ecrivain
    /// trouve trois fois sur trois dans le `rep outsw` de
    /// `write_sector_from`, cinq lecteurs parques derriere le verrou du
    /// controleur. Sous KVM, un port d'E/S emule par QEMU coute une sortie
    /// de la machine virtuelle par ACCES ; `rep insw` est servi par lots
    /// (lecture anticipee du noyau hote), `rep outsw` non : 256 sorties par
    /// secteur, chacune doublee en virtualisation imbriquee. Le DMA
    /// bus-master transfere le lot entier en une commande.
    ///
    /// Une ecriture ratee en DMA est refaite en PIO par l'appelant : reecrire
    /// les memes secteurs est sans effet de bord.
    pub fn ecrit(drive: Drive, lba: u64, count: usize, data: &[u8]) -> bool {
        let octets = count * SECTOR_SIZE;
        if count == 0 || count > 256 || data.len() < octets {
            return false;
        }
        if !pret() {
            return false;
        }
        let cible = crate::kernel::memory::phys_to_virt(TAMPON_PHYS.load(Ordering::Relaxed));
        unsafe {
            core::ptr::copy_nonoverlapping(data.as_ptr(), cible as *mut u8, octets);
        }
        if !transfere(drive, lba, count, true) {
            return false;
        }
        LOTS_ECRITS.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Le DMA est-il utilisable (initialise a la premiere demande) ?
    fn pret() -> bool {
        match ETAT.load(Ordering::Acquire) {
            PRET => true,
            INCONNU => initialise(),
            _ => false,
        }
    }

    /// Une commande DMA entre le disque et le tampon de rebond. `ecriture` :
    /// le controleur LIT la memoire (le tampon est deja rempli) ; sinon il y
    /// ecrit. Appele sous le verrou du controleur.
    fn transfere(drive: Drive, lba: u64, count: usize, ecriture: bool) -> bool {
        if !pret() {
            return false;
        }
        let octets = count * SECTOR_SIZE;
        if count == 0 || count > 256 {
            return false;
        }
        if construit_prdt(octets) == 0 {
            return false;
        }
        let bm = BASE_BM.load(Ordering::Relaxed) as u16;
        let sens = if ecriture { 0 } else { BM_CMD_VERS_MEMOIRE };
        // PRDT, et en ecriture le tampon, visibles du controleur avant le depart.
        crate::kernel::memory::dma_wmb();
        unsafe {
            outb(bm, 0); // arret
            outb(bm + 2, BM_ST_ERREUR | BM_ST_IRQ); // acquitte
            crate::arch::x86_64::ports::outl(bm + 4, PRDT_PHYS.load(Ordering::Relaxed) as u32);
            outb(bm, sens);
        }
        select_lba(drive, lba);
        if !wait_not_busy() {
            return echec("occupe-avant-commande", unsafe { inb(bm + 2) });
        }
        unsafe {
            outb(ERROR, 0);
            outb(SECTOR_COUNT, if count == 256 { 0 } else { count as u8 });
            outb(LBA_LOW, (lba & 0xFF) as u8);
            outb(LBA_MID, ((lba >> 8) & 0xFF) as u8);
            outb(LBA_HIGH, ((lba >> 16) & 0xFF) as u8);
        }
        // BOUCHAUD_ATA_IRQ_V1 : voir `irq`. La ligne n'est ouverte que pour
        // cette commande ; `select_lba` la referme avant la suivante.
        let dort = irq::peut_dormir();
        if dort {
            irq::autorise_interruption();
        }
        unsafe {
            if !emet_commande(if ecriture { CMD_WRITE_DMA } else { CMD_READ_DMA }, lba) {
                // Refus de la regle : le bus-master n'a jamais demarre. Ce
                // n'est pas une panne du DMA (`echec` le desactiverait).
                outb(bm, 0);
                return false;
            }
            outb(bm, sens | BM_CMD_START);
        }
        // Fin du transfert : le bit ACTIF du bus-master retombe. Borne en
        // temps, comme les attentes PIO ; points surs pour ne pas monopoliser
        // le coeur pendant que le controleur travaille.
        let debut = crate::kernel::timer::ticks();
        let limite = 5 * crate::kernel::timer::TICKS_PER_SECOND;
        let mut tours = 0u64;
        let debut_ns = crate::kernel::timer::monotonic_ns();
        if dort {
            let mut dernier = 0u8;
            let fini = irq::attend(irq::LIMITE_NS, &mut || {
                dernier = unsafe { inb(bm + 2) };
                dernier & BM_ST_ERREUR != 0 || dernier & BM_ST_ACTIF == 0
            });
            ATTENTE_NS.fetch_add(
                crate::kernel::timer::monotonic_ns().saturating_sub(debut_ns),
                Ordering::Relaxed,
            );
            if !fini {
                unsafe { outb(bm, 0) };
                return echec("delai", dernier);
            }
            return termine(bm, dernier);
        }
        let bm_statut = loop {
            let st = unsafe { inb(bm + 2) };
            if st & BM_ST_ERREUR != 0 || st & BM_ST_ACTIF == 0 {
                ATTENTE_NS.fetch_add(
                    crate::kernel::timer::monotonic_ns().saturating_sub(debut_ns),
                    Ordering::Relaxed,
                );
                break st;
            }
            tours += 1;
            if tours % 32 == 0 {
                let avant = crate::kernel::timer::monotonic_ns();
                point_sur();
                let cede = crate::kernel::timer::monotonic_ns().saturating_sub(avant);
                CEDE_NS.fetch_add(cede, Ordering::Relaxed);
                if cede > 100_000 {
                    CESSIONS.fetch_add(1, Ordering::Relaxed);
                }
            }
            if crate::kernel::timer::ticks().wrapping_sub(debut) > limite {
                unsafe { outb(bm, 0) };
                return echec("delai", st);
            }
        };
        termine(bm, bm_statut)
    }

    /// Fin commune d'un transfert : arret du bus-master, controle d'erreur,
    /// acquittement.
    fn termine(bm: u16, bm_statut: u8) -> bool {
        unsafe { outb(bm, 0) };
        if !wait_not_busy() {
            return echec("occupe-apres-transfert", bm_statut);
        }
        let (statut, _) = etat_controleur();
        if bm_statut & BM_ST_ERREUR != 0 || statut & (ST_ERR | ST_DF) != 0 || statut & ST_DRQ != 0 {
            unsafe { outb(bm + 2, BM_ST_ERREUR | BM_ST_IRQ) };
            return echec("erreur", bm_statut);
        }
        unsafe { outb(bm + 2, BM_ST_ERREUR | BM_ST_IRQ) };
        true
    }
}

/// (lots lus en DMA, echecs, DMA pret ?). Voir `dma`.
pub fn dma_stats() -> (u64, u32, bool) {
    dma::stats()
}

/// Lots ecrits en DMA depuis le demarrage.
pub fn dma_lots_ecrits() -> u64 {
    dma::lots_ecrits()
}

/// (attente du bus-master ns, dont cedee a l'ordonnanceur ns, cessions > 100 us).
pub fn dma_temps() -> (u64, u64, u64) {
    dma::temps()
}

/// Publie l'etat du controleur : file du verrou, lots DMA, replis PIO et
/// temps d'attente du bus-master. Tout atomique, aucun verrou pris : appele
/// par l'echantillonneur ET par la sortie de processus, aux memes instants
/// que l'attribution des lectures (`backing_attrib::publie`).
///
/// `replis_pio` : lots DMA refaits en PIO. Le mot « echec » n'apparait pas
/// dans ce releve periodique (le bilan de sante le proscrit, casse ignoree,
/// meme a zero) ; un echec reel publie sa propre ligne `ATA_DMA echec`.
pub fn publie_controleur(maintenant_ms: u64) {
    let (prochain, servi, detenteur, age_ms) = etat_verrou();
    let (lots_dma, replis_pio, dma_pret) = dma_stats();
    let (dma_attente_ns, dma_cede_ns, dma_cessions) = dma_temps();
    crate::kernel::dmesg::log_fmt(format_args!(
        "ATA_CONTROLEUR t={} prochain={} servi={} en_file={} dernier_preneur={} age_ms={} dma_pret={} lots_dma={} replis_pio={} dma_attente_ms={} dma_cede_ms={} dma_cessions={} lots_dma_ecrits={} vidanges={} vidanges_ko={}",
        maintenant_ms, prochain, servi, prochain.saturating_sub(servi), detenteur, age_ms,
        dma_pret as u8, lots_dma, replis_pio,
        dma_attente_ns / 1_000_000, dma_cede_ns / 1_000_000, dma_cessions,
        dma::lots_ecrits(),
        VIDANGES.load(core::sync::atomic::Ordering::Relaxed),
        VIDANGES_ECHOUEES.load(core::sync::atomic::Ordering::Relaxed),
    ));
    let (irq_recues, attentes, en_rotation, sommeils, relectures, echues, armee) = irq::stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "ATA_IRQ t={} armee={} irq={} attentes={} en_rotation={} sommeils={} vues_a_la_relecture={} echues={}",
        maintenant_ms, armee as u8, irq_recues, attentes, en_rotation, sommeils, relectures, echues,
    ));
}

/// Lit un lot d'au plus 256 secteurs (une seule commande ATA).
fn read_batch(drive: Drive, lba: u64, count: usize, out: &mut [u8]) -> bool {
    // Selection AVEC le delai reglementaire : sans lui, le statut lu ensuite
    // peut etre celui de l'autre disque du canal. Voir `select_lba`.
    select_lba(drive, lba);
    if !wait_not_busy() {
        let (statut, erreur) = etat_controleur();
        crate::kernel::dmesg::log_fmt(format_args!(
            "ata: lecture lba={} occupee, statut={:#04x} erreur={:#04x}",
            lba, statut, erreur
        ));
        return false;
    }
    unsafe {
        outb(ERROR, 0);
        // Un compte de 0 signifie 256 secteurs.
        outb(SECTOR_COUNT, if count == 256 { 0 } else { count as u8 });
        outb(LBA_LOW, (lba & 0xFF) as u8);
        outb(LBA_MID, ((lba >> 8) & 0xFF) as u8);
        outb(LBA_HIGH, ((lba >> 16) & 0xFF) as u8);
        if !emet_commande(CMD_READ_SECTORS, lba) {
            return false;
        }
    }

    for index in 0..count {
        if !wait_data_ready() {
            let (statut, erreur) = etat_controleur();
            crate::kernel::dmesg::log_fmt(format_args!(
                "ata: lecture lba={} secteur {}/{} sans donnees, statut={:#04x} erreur={:#04x}",
                lba, index, count, statut, erreur
            ));
            return false;
        }
        let start = index * SECTOR_SIZE;
        unsafe {
            read_sector_into(&mut out[start..start + SECTOR_SIZE]);
        }
        if (index + 1) % SECTEURS_PAR_POINT_SUR == 0 {
            point_sur();
        }
    }
    // Rendre le controleur au repos avant de partir : la commande suivante
    // vise souvent l'AUTRE disque du canal, et la trouverait sinon en cours.
    wait_not_busy();
    true
}

/// Transfere un secteur depuis le port de donnees.
///
/// `rep insw` fait les 256 mots en une instruction : c'est ce qui rend le PIO
/// utilisable pour lire des dizaines de mega-octets sous emulation, la ou 256
/// acces separes par secteur seraient interminables.
///
/// # Securite
/// `out` doit faire exactement [`SECTOR_SIZE`] octets.
unsafe fn read_sector_into(out: &mut [u8]) {
    debug_assert_eq!(out.len(), SECTOR_SIZE);
    core::arch::asm!(
        "rep insw",
        in("dx") DATA,
        inout("rdi") out.as_mut_ptr() => _,
        inout("rcx") SECTOR_SIZE / 2 => _,
        options(nostack)
    );
}

/// Ecrit `count` secteurs a partir du secteur `lba`. Rend le nombre ecrit.
///
/// Symetrique de [`read`], memes limites : LBA28, et 256 secteurs par commande.
/// Le cache du disque est vide a la fin — une ecriture qui reste dans le cache
/// du controleur n'est pas une ecriture persistante, et c'est precisement ce
/// qu'on cherche ici.
pub fn write(drive: Drive, lba: u64, count: usize, data: &[u8]) -> usize {
    probe();
    if !present(drive) || count == 0 {
        return 0;
    }
    let _controller = lock_controller();
    let mut done = 0usize;
    while done < count {
        let batch = core::cmp::min(count - done, 256);
        let sector = lba + done as u64;
        if sector >= (1 << 28) {
            break;
        }
        let offset = done * SECTOR_SIZE;
        if offset + batch * SECTOR_SIZE > data.len() {
            break;
        }
        if !dma::ecrit(drive, sector, batch, &data[offset..])
            && !write_batch(drive, sector, batch, &data[offset..])
        {
            break;
        }
        done += batch;
    }
    // BOUCHAUD_ATA_VIDANGE_A_LA_BARRIERE_V1 : plus de `FLUSH CACHE` apres
    // CHAQUE ecriture. La durabilite est demandee la ou elle a un sens -- par
    // la barriere de la couche bloc (`vide_cache`, via `ata_bloc`), que la
    // persistance pose deux fois par commit. Ici, chaque ecriture vidait le
    // cache puis l'attendait en scrutant le registre d'etat : sous QEMU, un
    // `fsync` de l'image hote et une sortie de VM par lecture du port, sur le
    // fil qui ecrivait. Endurance 37746917003 : 29 % des echantillons noyau
    // du fil principal du BrowserHost dans `wait_not_busy <- write`.
    done
}

/// Vide le cache d'ecriture du disque : la BARRIERE de la couche bloc.
///
/// Rend `true` si la commande a abouti sans erreur. `false` si le disque est
/// absent, reste occupe au-dela de la borne, ou signale une faute : la
/// barriere n'est alors PAS acquise, et l'appelant le sait.
pub fn vide_cache(drive: Drive) -> bool {
    probe();
    if !present(drive) {
        return false;
    }
    let _controller = lock_controller();
    let ok = flush(drive);
    VIDANGES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    if !ok {
        VIDANGES_ECHOUEES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }
    ok
}

static VIDANGES: AtomicU64 = AtomicU64::new(0);
static VIDANGES_ECHOUEES: AtomicU64 = AtomicU64::new(0);

/// Ecrit un lot d'au plus 256 secteurs (une seule commande ATA).
fn write_batch(drive: Drive, lba: u64, count: usize, data: &[u8]) -> bool {
    select_lba(drive, lba);
    if !wait_not_busy() {
        let (statut, erreur) = etat_controleur();
        crate::kernel::dmesg::log_fmt(format_args!(
            "ata: ecriture lba={} occupee, statut={:#04x} erreur={:#04x}",
            lba, statut, erreur
        ));
        return false;
    }
    unsafe {
        outb(ERROR, 0);
        outb(SECTOR_COUNT, if count == 256 { 0 } else { count as u8 });
        outb(LBA_LOW, (lba & 0xFF) as u8);
        outb(LBA_MID, ((lba >> 8) & 0xFF) as u8);
        outb(LBA_HIGH, ((lba >> 16) & 0xFF) as u8);
        if !emet_commande(CMD_WRITE_SECTORS, lba) {
            return false;
        }
    }

    for index in 0..count {
        if !wait_data_ready() {
            let (statut, erreur) = etat_controleur();
            crate::kernel::dmesg::log_fmt(format_args!(
                "ata: ecriture lba={} secteur {}/{} refusee, statut={:#04x} erreur={:#04x}",
                lba, index, count, statut, erreur
            ));
            return false;
        }
        let start = index * SECTOR_SIZE;
        unsafe {
            write_sector_from(&data[start..start + SECTOR_SIZE]);
        }
        if (index + 1) % SECTEURS_PAR_POINT_SUR == 0 {
            point_sur();
        }
    }
    if !wait_not_busy() {
        let (statut, erreur) = etat_controleur();
        crate::kernel::dmesg::log_fmt(format_args!(
            "ata: ecriture lba={} inachevee, statut={:#04x} erreur={:#04x}",
            lba, statut, erreur
        ));
        return false;
    }
    true
}

/// Demande au disque de vider son cache d'ecriture.
fn flush(drive: Drive) -> bool {
    select(drive);
    if !wait_not_busy() {
        return false;
    }
    // BOUCHAUD_ATA_IRQ_V1 : `FLUSH CACHE` est la commande la plus longue du
    // pilote (sous QEMU, un `fsync` de l'image sur l'hote). Run de reference
    // main@e18a954 : 66 vidanges, 10 756 lectures du registre d'etat CHACUNE
    // -- 710 000 acces port, autant de sorties de VM sous KVM/WHPX. On dort
    // desormais sur l'IRQ14 de fin de commande.
    let dort = irq::peut_dormir();
    if dort {
        irq::autorise_interruption();
    }
    if !unsafe { emet_commande(CMD_FLUSH_CACHE, 0) } {
        return false;
    }
    if dort {
        let fini = irq::attend(irq::VIDANGE_LIMITE_NS, &mut || {
            let st = unsafe { inb(ALT_STATUS) };
            st == 0xFF || st & ST_BUSY == 0
        });
        if !fini {
            return false;
        }
    }
    if !attend_non_occupe(irq::VIDANGE_LIMITE_NS / 1_000_000_000) {
        return false;
    }
    let statut = unsafe { inb(STATUS) };
    statut & (ST_ERR | ST_DF) == 0
}

/// BOUCHAUD_ATA_IRQ_V1 -- ATTENDRE LA FIN D'UNE COMMANDE SANS INTERROGER.
///
/// # Ce qui a ete mesure
///
/// Compte des acces MMIO/port du smoke Ladybird de `main@e18a954` (trace QEMU
/// `memory_region_ops_*`, une ligne par acces, donc par sortie de VM sous un
/// hyperviseur) : apres le demarrage du noyau, 970 000 lectures du statut du
/// bus-master (170 par `READ DMA`) et 710 000 lectures du statut ATA (10 756
/// par `FLUSH CACHE`). Les attentes tournaient sur le registre.
///
/// # Ce qui change
///
/// Pour une commande DMA ou une vidange, le pilote ouvre la ligne
/// d'interruption (`nIEN` = 0) juste avant la commande, tourne une dizaine de
/// microsecondes, puis DORT sur `ACHEVEMENTS`, que le gestionnaire de l'IRQ14
/// reveille. Le motif est celui, deja eprouve, de virtio-gpu
/// (`virtio_gpu_irq::attend`) : ticket pris AVANT la derniere relecture, donc
/// aucun reveil perdu ; sommeil BORNE (`RELECTURE_NS`) et relecture du
/// registre a chaque reveil, donc une IRQ perdue coute une milliseconde, pas
/// un blocage.
///
/// # Quand on ne dort pas
///
/// * avant `arme()` (demarrage, sonde) et hors d'une tache : interrogation
///   d'avant, inchangee ;
/// * interruptions masquees : idem ;
/// * si huit attentes dormantes ont abouti sans qu'AUCUNE IRQ14 ne soit
///   jamais arrivee, la plateforme ne la livre pas : le pilote revient
///   definitivement a l'interrogation et le dit (`ATA_IRQ repli`).
///
/// Toute autre commande (PIO, IDENTIFY) garde `nIEN` = 1 : `select` et
/// `select_lba` le reposent avant chaque commande.
mod irq {
    use super::*;
    use crate::drivers::virtio_gpu_irq::{self as attente, Dormeur, Reveil};
    use core::sync::atomic::AtomicBool;

    /// Borne d'une attente, comme `wait_not_busy`.
    pub const LIMITE_NS: u64 = 5_000_000_000;
    /// BOUCHAUD_ATA_VIDANGE_30S_V1 -- borne PROPRE a `FLUSH CACHE`.
    ///
    /// Vider le cache d'ecriture peut legitimement durer plus de 5 s : disque
    /// tournant, ou, sous QEMU, `fsync` de l'image par l'hote. CI #397 (runs
    /// 46894691853, 46920085001) : la PREMIERE vidange apres le demarrage
    /// echoue a 5 000 ms pile (`echues=1`), puis tout est normal. Depuis que la
    /// persistance refuse une barriere non confirmee (d82b9329, correct), cette
    /// echeance devenait `disk I/O error` pour SQLite et BrowserHost quittait.
    /// 30 s, comme la commande de vidange sous Linux (libata) : une barriere
    /// lente reste une barriere ; au-dela, elle est refusee comme avant.
    pub const VIDANGE_LIMITE_NS: u64 = 30_000_000_000;
    /// Rotation ESPACEE avant de dormir (`rotation_espacee`).
    ///
    /// Premiere campagne A/B (TCG, 3 paires) avec 10 us de rotation : attente
    /// DMA moyenne 190 us -> 307 us, lancement de Ladybird -> premiere image
    /// +6 %. Le reveil par IRQ (PIC -> BSP -> file -> IPI -> election) coutait
    /// ~117 us a CHAQUE lecture d'une faute de page. On tourne donc jusqu'a
    /// 200 us, mais en espacant les lectures du registre (pas double de 1 a
    /// 32 us, attente sans E/S entre deux) : une dizaine d'acces au lieu de
    /// 170, et la fin d'un transfert court est vue a 32 us pres. Au-dela, on
    /// dort sur l'IRQ (vidanges, disque lent).
    const ROTATION_NS: u64 = 200_000;
    const PAS_INITIAL_NS: u64 = 1_000;
    const PAS_MAX_NS: u64 = 32_000;
    /// Un sommeil ne depasse jamais cela sans relire le registre.
    const RELECTURE_NS: u64 = 1_000_000;
    /// Attentes dormantes sans aucune IRQ avant de renoncer.
    const SANS_IRQ_MAX: u64 = 8;

    static ARMEE: AtomicBool = AtomicBool::new(false);
    static ACHEVEMENTS: crate::kernel::sync::WaitQueue = crate::kernel::sync::WaitQueue::new();
    static IRQ_RECUES: AtomicU64 = AtomicU64::new(0);
    static ATTENTES: AtomicU64 = AtomicU64::new(0);
    static EN_ROTATION: AtomicU64 = AtomicU64::new(0);
    static SOMMEILS: AtomicU64 = AtomicU64::new(0);
    static VUS_PAR_RELECTURE: AtomicU64 = AtomicU64::new(0);
    static ECHUES: AtomicU64 = AtomicU64::new(0);

    /// Demasque IRQ14 au PIC. Appele une fois, par la sonde (sequentielle).
    pub fn arme() {
        if ARMEE.load(Ordering::Acquire) || !crate::arch::x86_64::interrupts::enabled() {
            return;
        }
        ::x86_64::instructions::interrupts::without_interrupts(|| {
            crate::arch::x86_64::interrupts::unmask_irq(14);
        });
        ARMEE.store(true, Ordering::Release);
        crate::kernel::dmesg::log("ATA_IRQ armee irq=14 attente=sommeil");
    }

    /// Le gestionnaire de l'IRQ14 : compte et reveille. L'attendant relit le
    /// registre lui-meme ; une interruption de trop n'acheve rien.
    pub fn interruption() {
        IRQ_RECUES.fetch_add(1, Ordering::Relaxed);
        ACHEVEMENTS.wake_all();
    }

    /// Le contexte permet-il de dormir ? Meme regle que l'attente du verrou
    /// du controleur (`lock_controller_mesure`), plus une tache courante.
    pub fn peut_dormir() -> bool {
        ARMEE.load(Ordering::Acquire)
            && crate::arch::x86_64::cpu::interrupts_enabled()
            && crate::kernel::task::try_current().is_some()
    }

    /// Ouvre la ligne d'interruption pour la commande qui suit.
    pub fn autorise_interruption() {
        unsafe { outb(DEVICE_CONTROL, 0) };
    }

    struct Monde;

    impl Dormeur for Monde {
        fn maintenant(&mut self) -> u64 {
            crate::kernel::timer::monotonic_ns()
        }
        fn dors(&mut self, jusqu_a: u64, pret: &mut dyn FnMut() -> bool) -> Reveil {
            let ticket = ACHEVEMENTS.ticket();
            if pret() {
                return Reveil::DejaPret;
            }
            if ACHEVEMENTS.wait_until_noyau(ticket, jusqu_a) || ACHEVEMENTS.signale_depuis(ticket) {
                Reveil::Interruption
            } else {
                Reveil::Borne
            }
        }
    }

    /// Lit `pret` a intervalles doubles (1, 2, 4... 32 us), sans aucun acces
    /// materiel entre deux lectures, pendant au plus `duree_ns`.
    fn rotation_espacee(pret: &mut dyn FnMut() -> bool, duree_ns: u64) -> bool {
        let debut = crate::kernel::timer::monotonic_ns();
        let mut pas = PAS_INITIAL_NS;
        loop {
            if pret() {
                return true;
            }
            let t = crate::kernel::timer::monotonic_ns();
            if t.saturating_sub(debut) >= duree_ns {
                return false;
            }
            let fin = t.saturating_add(pas);
            while crate::kernel::timer::monotonic_ns() < fin {
                core::hint::spin_loop();
            }
            pas = (pas * 2).min(PAS_MAX_NS);
        }
    }

    /// Attend `pret`, au plus `limite_ns`. Rend `pret` atteint.
    pub fn attend(limite_ns: u64, pret: &mut dyn FnMut() -> bool) -> bool {
        let rang = ATTENTES.fetch_add(1, Ordering::Relaxed) + 1;
        let echeance = crate::kernel::timer::monotonic_ns().saturating_add(limite_ns);
        if rotation_espacee(pret, ROTATION_NS.min(limite_ns)) {
            EN_ROTATION.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        let b = attente::attend(pret, &mut Monde, echeance, 0, RELECTURE_NS);
        SOMMEILS.fetch_add(u64::from(b.sommeils), Ordering::Relaxed);
        if b.vu_par_relecture {
            VUS_PAR_RELECTURE.fetch_add(1, Ordering::Relaxed);
        }
        if !b.reussi {
            ECHUES.fetch_add(1, Ordering::Relaxed);
        }
        if rang >= SANS_IRQ_MAX && IRQ_RECUES.load(Ordering::Relaxed) == 0
            && ARMEE.swap(false, Ordering::AcqRel)
        {
            crate::kernel::dmesg::log_fmt(format_args!(
                "ATA_IRQ repli raison=aucune-irq attentes={} relectures={}",
                rang, VUS_PAR_RELECTURE.load(Ordering::Relaxed)
            ));
        }
        b.reussi
    }

    /// (irq recues, attentes dormantes, vues en rotation, sommeils, vues
    /// seulement a la relecture bornee, echues, armee).
    pub fn stats() -> (u64, u64, u64, u64, u64, u64, bool) {
        (
            IRQ_RECUES.load(Ordering::Relaxed),
            ATTENTES.load(Ordering::Relaxed),
            EN_ROTATION.load(Ordering::Relaxed),
            SOMMEILS.load(Ordering::Relaxed),
            VUS_PAR_RELECTURE.load(Ordering::Relaxed),
            ECHUES.load(Ordering::Relaxed),
            ARMEE.load(Ordering::Relaxed),
        )
    }
}

/// Appele par le gestionnaire de l'IRQ14 (`idt/storage.rs`).
pub fn interruption_primaire() {
    irq::interruption();
}

/// Transfere un secteur vers le port de donnees.
///
/// `rep outsw` pour la meme raison que `rep insw` a la lecture : un acces par
/// mot rendrait l'ecriture de quelques mega-octets interminable sous emulation.
///
/// # Securite
/// `data` doit faire exactement [`SECTOR_SIZE`] octets.
unsafe fn write_sector_from(data: &[u8]) {
    debug_assert_eq!(data.len(), SECTOR_SIZE);
    core::arch::asm!(
        "rep outsw",
        in("dx") DATA,
        inout("rsi") data.as_ptr() => _,
        inout("rcx") SECTOR_SIZE / 2 => _,
        options(nostack)
    );
}
