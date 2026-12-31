//! Pilote des cartes reseau gigabit Intel : la 82540EM que QEMU emule par
//! defaut, les cartes 82574/82583, le reseau integre aux PC Intel (I217, I218,
//! I219), et les puces a plusieurs files (82576, I210, I211, I350 ; a 2,5 Gbit/s
//! I225 et I226). Ce qui change d'une puce a l'autre est dit par [`Puce`].
//!
//! Acces aux registres via MMIO (BAR0 mappe grace a l'offset memoire physique).
//! Anneaux RX/TX et tampons alloues dans l'arene DMA (`kernel::memory`). Permet
//! la lecture de l'adresse MAC, l'envoi et la reception de trames Ethernet.
//!
//! Initialise a la demande (commande reseau), pas au boot : si quelque chose se
//! passe mal, le reste du systeme n'est pas affecte.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use crate::drivers::anneau_rx as anneau;
use crate::arch::x86_64::pci;
use crate::drivers::rtl8168;
use crate::kernel::sync::SpinLockIrq;
use crate::kernel::{dmesg, memory};

// ---------------------------------------------------------------------------
// BOUCHAUD_NIC_ANNEAUX_SERIALISES_V1 : un seul appelant a la fois sur l'anneau
// ---------------------------------------------------------------------------
//
// ## Le defaut
//
// `RX_CUR` et `TX_CUR` sont des `static mut` sans la moindre synchronisation,
// ici comme dans le pilote RTL8168, et la carte a CINQ consommateurs
// concurrents : `arp_resolve`, `poll_ip`, `dhcp::recv_avant`, la commande
// `ping`, et le pont smoltcp. Ils ne tournent pas tous sous le meme verrou :
// `pump_udp` prend le domaine Reseau du gros verrou, `sendto` ne le prend pas
// du tout, et le veilleur de lien est un fil noyau independant.
//
// Deux appelants qui lisent le meme index se partagent donc le meme
// descripteur : le premier copie le tampon pendant que le second le rend a la
// carte, qui peut y ecrire une nouvelle trame au milieu de la copie. Cote
// emission, deux appelants ecrivent la meme case et une des deux trames ne
// part jamais -- ce qui, sur une requete ARP en diffusion sans retransmission
// de protocole, se lit exactement comme un voisin muet.
//
// ## Pourquoi ce verrou est admissible sur un chemin chaud
//
// Il ne serialise pas la pile : il serialise LA CARTE, qui n'a de toute facon
// qu'une file d'emission et une file de reception. Sa section critique est une
// copie memoire bornee par la taille d'une trame -- quelques microsecondes --
// et les deux sens ont leur propre verrou, si bien qu'une emission n'attend
// jamais une reception.
//
// Interruptions masquees : sans cela, une preemption au milieu de la section
// critique laisserait le verrou pris par une tache qui ne tourne plus, et le
// premier appelant suivant sur le meme processeur tournerait pour toujours.

/// Un seul emetteur a la fois sur l'anneau TX.
pub(super) static ANNEAU_TX: SpinLockIrq<()> = SpinLockIrq::new(());
/// Un seul recepteur a la fois sur l'anneau RX.
static ANNEAU_RX: SpinLockIrq<()> = SpinLockIrq::new(());

// Registres e1000 (offsets en octets).
const REG_CTRL: u32 = 0x0000;
const REG_STATUS: u32 = 0x0008;
const REG_ICR: u32 = 0x00C0;
const REG_IMC: u32 = 0x00D8;
const REG_RCTL: u32 = 0x0100;
const REG_TCTL: u32 = 0x0400;
const REG_TIPG: u32 = 0x0410;
const REG_RFCTL: u32 = 0x5008;
const REG_TXDCTL: u32 = 0x3828;
const REG_FEXTNVM11: u32 = 0x5BBC;
const REG_RDBAL: u32 = 0x2800;
const REG_RDBAH: u32 = 0x2804;
const REG_RDLEN: u32 = 0x2808;
const REG_RDH: u32 = 0x2810;
const REG_RDT: u32 = 0x2818;
const REG_TDBAL: u32 = 0x3800;
const REG_TDBAH: u32 = 0x3804;
const REG_TDLEN: u32 = 0x3808;
const REG_TDH: u32 = 0x3810;
const REG_TDT: u32 = 0x3818;
/// Puces a plusieurs files seulement.
const REG_SRRCTL: u32 = 0x280C;
const REG_RXDCTL: u32 = 0x2828;
const REG_MDIC: u32 = 0x0020;
const REG_PHPM: u32 = 0x0E14;
const REG_ICR_FILES: u32 = 0x1500;
const REG_IMC_FILES: u32 = 0x150C;
const REG_EIMC: u32 = 0x1528;
const REG_RAL0: u32 = 0x5400;
const REG_RAH0: u32 = 0x5404;
const REG_MTA: u32 = 0x5200;

/// Longueur minimale d'une trame Ethernet, FCS exclu (IEEE 802.3).
const TRAME_MIN_ETHERNET: usize = 60;

const N_RX: usize = 64; // Google peut envoyer un burst de segments TLS; 16 etait trop juste.
const N_TX: usize = 16;
const BUF: usize = 2048;
const DESC_SZ: usize = 16;

/// Ce qui distingue les puces de la famille.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Puce {
    /// 82540EM : celle de QEMU.
    Emulee,
    /// 82574, 82583 : cartes additionnelles et cartes meres de serveur.
    Carte,
    /// I217, I218, I219 : integree au chipset, partagee avec le moteur de
    /// gestion Intel.
    Integree,
    /// 82576, I210, I211, I350 : plusieurs files. Ce pilote n'utilise que la
    /// premiere, avec les descripteurs avances, les seuls communs a toutes.
    Files,
    /// I225, I226 : de meme, jusqu'a 2,5 Gbit/s. Le reseau des PC recents.
    Rapide,
}

impl Puce {
    fn a_files(self) -> bool { matches!(self, Puce::Files | Puce::Rapide) }
}

/// La puce de cette famille, d'apres les numeros publics (pci-ids.ucw.cz).
/// Une puce Intel absente d'ici n'est PAS pilotee : l'AX200 est Intel aussi.
pub fn puce(d: &pci::PciDevice) -> Option<Puce> {
    if d.vendor != 0x8086 { return None; }
    Some(match d.device {
        0x100E => Puce::Emulee,
        0x10D3 | 0x10F6 | 0x150C => Puce::Carte,
        0x153A | 0x153B | 0x1559 | 0x155A | 0x156F | 0x1570 | 0x15A0..=0x15A3 | 0x15B7..=0x15B9 | 0x15BB..=0x15BE
        | 0x15D6..=0x15D8 | 0x15DF..=0x15E3 | 0x15F4 | 0x15F5 | 0x15F9..=0x15FC | 0x0D4C..=0x0D4F | 0x0D53 | 0x0D55
        | 0x0DC5..=0x0DC8 | 0x1A1C..=0x1A1F | 0x550A..=0x5511 | 0x57A0 | 0x57A1 | 0x57B3..=0x57BA => Puce::Integree,
        0x10C9 | 0x1521 | 0x1533 | 0x1536..=0x1539 | 0x157B | 0x157C => Puce::Files,
        0x15F2 | 0x15F3 | 0x15F7 | 0x15F8 | 0x0D9F | 0x3100..=0x3102 | 0x5502 | 0x5503 | 0x125B..=0x125E => Puce::Rapide,
        _ => return None,
    })
}

static mut PUCE: Puce = Puce::Emulee;

/// La carte filaire en service est-elle une vraie, et non celle de QEMU ? Une
/// vraie carte n'herite jamais des adresses convenues de l'emulateur.
pub fn carte_reelle() -> bool {
    rtl8168::is_ready() || unsafe { READY && PUCE != Puce::Emulee }
}

static mut MMIO: u64 = 0;
static mut READY: bool = false;
static mut MAC: [u8; 6] = [0; 6];

static mut RX_RING: *mut u8 = core::ptr::null_mut();
static mut TX_RING: *mut u8 = core::ptr::null_mut();
static mut RX_BUF_V: *mut u8 = core::ptr::null_mut();
static mut RX_BUF_P: u64 = 0;
static mut TX_BUF_V: *mut u8 = core::ptr::null_mut();
static mut TX_BUF_P: u64 = 0;
static mut RX_CUR: usize = 0;
static mut TX_CUR: usize = 0;
/// Descripteurs deja utilises au moins une fois : eux seuls doivent etre
/// attendus avant reecriture.
static mut TX_UTILISE: [bool; N_TX] = [false; N_TX];
/// Emissions abandonnees faute de descripteur libre. Doit rester tres bas ;
/// une valeur qui grimpe veut dire que la carte ne rend plus ses descripteurs.
static mut TX_ANNEAU_PLEIN: u64 = 0;
/// Tours de `pause` accordes a la carte pour rendre UN descripteur. La trame
/// part en quelques microsecondes ; au-dela, c'est que l'anneau est bouche, et
/// insister ne le debouche pas.
const ATTENTE_TX: u32 = 20_000;

/// Nombre d'emissions abandonnees faute de descripteur libre.
/// Le Wi-Fi porte-t-il le trafic ? Oui quand il est connecte et que l'Ethernet
/// n'a pas de lien, ou qu'on l'a demande (`net::bascule`).
fn wifi_actif() -> bool {
    crate::drivers::iwx::pilote::wifi_connecte()
        && (wifi_prefere() || !lien_filaire())
}

pub fn wifi_porte_le_trafic() -> bool { wifi_actif() }

static PREFERE_WIFI: AtomicBool = AtomicBool::new(false);
static VOIE_PILOTAGE: AtomicBool = AtomicBool::new(false);
/// Trames de la pile normale parties et arrivees par la radio : la preuve que
/// le trafic l'emprunte vraiment.
static WIFI_TX: AtomicU64 = AtomicU64::new(0);
static WIFI_RX: AtomicU64 = AtomicU64::new(0);

pub fn prefere_wifi(oui: bool) { PREFERE_WIFI.store(oui, Ordering::Release) }
pub fn wifi_prefere() -> bool { PREFERE_WIFI.load(Ordering::Acquire) }
pub fn compteurs_wifi() -> (u64, u64) { (WIFI_TX.load(Ordering::Relaxed), WIFI_RX.load(Ordering::Relaxed)) }

pub fn tx_anneau_plein() -> u64 {
    unsafe { TX_ANNEAU_PLEIN }.saturating_add(rtl8168::tx_anneau_plein())
}

fn supported_network_device() -> Option<pci::PciDevice> {
    let mut intel = None;
    let mut realtek = None;
    pci::parcours(&mut |device| {
        if rtl8168::is_supported(device) {
            realtek = Some(*device);
            return false;
        }
        if intel.is_none() && puce(device).is_some() {
            intel = Some(*device);
        }
        true
    });
    realtek.or(intel)
}

/// La reception est-elle arretee ? Si oui, arme une reparation.
///
/// Sans objet pour l'e1000 de QEMU, qui n'a pas ce mode de panne : son moteur
/// ne s'arrete pas tout seul.
pub fn demande_reparation_si_arretee() -> bool {
    rtl8168::is_ready() && rtl8168::demande_reparation_si_arretee()
}

/// Execute une reparation armee. A n'appeler que sous le verrou de reception.
pub fn repare_si_demande() -> bool {
    rtl8168::is_ready() && rtl8168::repare_si_demande()
}

pub fn using_rtl8168() -> bool {
    rtl8168::is_ready()
}

/// Les puces a plusieurs files rangent la premiere ailleurs, dans le meme ordre.
unsafe fn registre(off: u32) -> *mut u32 {
    let off = match off {
        0x2800..=0x28FF if PUCE.a_files() => off + 0x9800,
        0x3800..=0x38FF if PUCE.a_files() => off + 0xA800,
        _ => off,
    };
    (MMIO + off as u64) as *mut u32
}
unsafe fn reg_read(off: u32) -> u32 { read_volatile(registre(off)) }
unsafe fn reg_write(off: u32, val: u32) { write_volatile(registre(off), val); }

/// Demande l'ouverture d'une file et attend que la carte la confirme.
unsafe fn ouvre_file(off: u32) -> bool {
    // Preparer 8, garder 8 ; rendre chaque descripteur aussitot.
    reg_write(off, 0x0201_0808);
    for _ in 0..1000 {
        if reg_read(off) & 0x0200_0000 != 0 { return true; }
        delay(1_000);
    }
    false
}

// Acces aux champs d'un descripteur (par offset, pour eviter les refs packed).
unsafe fn desc_set_u64(ring: *mut u8, i: usize, off: usize, v: u64) {
    write_volatile(ring.add(i * DESC_SZ + off) as *mut u64, v);
}
unsafe fn desc_set_u32(ring: *mut u8, i: usize, off: usize, v: u32) {
    write_volatile(ring.add(i * DESC_SZ + off) as *mut u32, v);
}
unsafe fn desc_set_u16(ring: *mut u8, i: usize, off: usize, v: u16) {
    write_volatile(ring.add(i * DESC_SZ + off) as *mut u16, v);
}
unsafe fn desc_set_u8(ring: *mut u8, i: usize, off: usize, v: u8) {
    write_volatile(ring.add(i * DESC_SZ + off), v);
}
unsafe fn desc_get_u8(ring: *mut u8, i: usize, off: usize) -> u8 {
    read_volatile(ring.add(i * DESC_SZ + off))
}
unsafe fn desc_get_u16(ring: *mut u8, i: usize, off: usize) -> u16 {
    read_volatile(ring.add(i * DESC_SZ + off) as *const u16)
}

/// Un registre du circuit qui parle au cable (IEEE 802.3) : lu, ou
/// ecrit avec `valeur`. `None` : il ne repond pas.
unsafe fn cable(registre: u32, valeur: Option<u16>) -> Option<u16> {
    let adresse = (PUCE != Puce::Rapide) as u32;
    reg_write(REG_MDIC, valeur.map_or(2 << 26, |v| 1 << 26 | v as u32) | adresse << 21 | registre << 16);
    for _ in 0..2_000 {
        let r = reg_read(REG_MDIC);
        if r & 1 << 28 != 0 { return (r & 1 << 30 == 0).then_some(r as u16); }
        delay(50);
    }
    None
}

/// Allume ce circuit et relance la negociation de la vitesse. Celle du 2,5 Gbit/s
/// dure plusieurs secondes : la relancer plus tot l'empecherait d'aboutir.
unsafe fn renegocie() -> bool {
    static PROCHAINE_MS: AtomicU64 = AtomicU64::new(0);
    let maintenant = crate::kernel::timer::monotonic_ms();
    if maintenant < PROCHAINE_MS.load(Ordering::Relaxed) { return false; }
    PROCHAINE_MS.store(maintenant + 12_000, Ordering::Relaxed);
    // Hors tension (11) et isole (10) s'effacent ; negocier (12), recommencer (9).
    cable(0, None).is_some_and(|c| cable(0, Some(c & !0x0C00 | 0x1200)).is_some())
}

/// Rend le descripteur `i` a la carte, avec son tampon. Un descripteur avance
/// est REECRIT par la carte, adresse comprise : son etat occupe la seconde.
unsafe fn rx_rend(i: usize) {
    if PUCE.a_files() {
        desc_set_u64(RX_RING, i, 0, RX_BUF_P + (i * BUF) as u64);
        desc_set_u64(RX_RING, i, 8, 0);
    } else {
        desc_set_u8(RX_RING, i, 12, 0);
    }
}

/// La longueur de la trame arrivee dans `i`, s'il y en a une.
unsafe fn rx_arrivee(i: usize) -> Option<usize> {
    let (etat, longueur) = if PUCE.a_files() { (8, 12) } else { (12, 8) };
    if desc_get_u8(RX_RING, i, etat) & 0x1 == 0 { return None; } // pas de DD
    // La longueur ne se lit qu'une fois le bit vu.
    core::sync::atomic::fence(Ordering::Acquire);
    Some((desc_get_u16(RX_RING, i, longueur) as usize).min(BUF))
}

/// Decrit la trame du tampon `i`, prete a partir.
unsafe fn tx_decrit(i: usize, longueur: usize) {
    desc_set_u64(TX_RING, i, 0, TX_BUF_P + (i * BUF) as u64);
    if PUCE.a_files() {
        // Donnees, avance, EOP|IFCS|RS ; l'etat est remis a zero avec la taille.
        desc_set_u32(TX_RING, i, 8, 0x2B30_0000 | longueur as u32);
        desc_set_u32(TX_RING, i, 12, (longueur as u32) << 14);
    } else {
        desc_set_u16(TX_RING, i, 8, longueur as u16); // length
        desc_set_u8(TX_RING, i, 11, 0x1 | 0x2 | 0x8);     // cmd: EOP|IFCS|RS
        desc_set_u8(TX_RING, i, 12, 0);                   // status
    }
}

fn delay(loops: u32) {
    for _ in 0..loops {
        unsafe { core::arch::asm!("pause", options(nomem, nostack)); }
    }
}

/// Indique si la carte est initialisee.
pub fn is_ready() -> bool {
    rtl8168::is_ready() || unsafe { READY } || crate::drivers::iwx::pilote::wifi_connecte()
}

/// Adresse MAC lue sur la carte.
pub fn mac() -> [u8; 6] {
    if wifi_actif() { return crate::drivers::iwx::pilote::wifi_mac(); }
    mac_filaire()
}

pub fn mac_filaire() -> [u8; 6] {
    if rtl8168::is_ready() { rtl8168::mac() } else { unsafe { MAC } }
}

/// Initialise la carte e1000 (idempotent). Renvoie false si absente/echec.
pub fn init() -> bool {
    unsafe {
        if READY { return true; }
    }
    let dev = match supported_network_device() {
        Some(d) => d,
        None => {
            dmesg::log("netdev: aucune carte filaire prise en charge (Intel gigabit ou Realtek 8168)");
            return false;
        }
    };
    if rtl8168::is_supported(&dev) {
        return rtl8168::init_with_device(&dev);
    }
    let Some(modele) = puce(&dev) else { return false };

    pci::enable_bus_master(&dev);
    let bar0 = (pci::bar(&dev, 0) & 0xFFFF_FFF0) as u64;
    if bar0 == 0 {
        dmesg::log("e1000: BAR0 invalide");
        return false;
    }

    // BOUCHAUD_MMIO_HORS_FENETRE_V1 : les 128 Kio de registres de la BAR0,
    // mappes s'ils sont hors de la fenetre physique du chargeur.
    if let Err(raison) = memory::mappe_mmio(bar0, 128 * 1024) {
        crate::kernel::dmesg::log_fmt(format_args!("e1000: BAR0 {:#x} inaccessible ({})", bar0, raison));
        return false;
    }
    unsafe {
        MMIO = memory::phys_offset() + bar0;
        PUCE = modele;

        if modele == Puce::Integree {
            // Pas de remise a zero : sur l'I219 elle fige la puce si le
            // micrologiciel a laisse des descripteurs en vol, et elle se
            // negocie avec le moteur de gestion. L'arret des deux sens suffit
            // pour changer d'anneaux.
            reg_write(REG_IMC, 0xFFFF_FFFF);
            reg_write(REG_RCTL, 0);
            reg_write(REG_TCTL, 0x8); // PSP seul
            let _ = reg_read(REG_STATUS);
            delay(400_000);
        } else {
            if modele.a_files() {
                // Plus aucun acces a la memoire en vol quand la puce repart.
                reg_write(REG_RCTL, 0);
                reg_write(REG_TCTL, 0x8); // PSP seul
                reg_write(REG_CTRL, reg_read(REG_CTRL) | 0x4); // plus maitre du bus
                for _ in 0..800 {
                    if reg_read(REG_STATUS) & 0x0008_0000 == 0 { break; }
                    delay(1_000);
                }
            }
            reg_write(REG_CTRL, reg_read(REG_CTRL) | 0x0400_0000); // CTRL.RST
            delay(200_000);
            // L'adresse revient de la memoire de la carte apres la remise a zero.
            for _ in 0..200 {
                if !modele.a_files() || reg_read(REG_RAL0) != 0 { break; }
                delay(10_000);
            }
        }
        // Masque toutes les interruptions (on fonctionne en polling).
        if modele.a_files() {
            reg_write(REG_IMC_FILES, 0xFFFF_FFFF);
            reg_write(REG_EIMC, 0xFFFF_FFFF);
            let _ = reg_read(REG_ICR_FILES);
        } else {
            reg_write(REG_IMC, 0xFFFF_FFFF);
            let _ = reg_read(REG_ICR);
        }

        // Lecture de l'adresse MAC depuis RAL0/RAH0.
        let ral = reg_read(REG_RAL0);
        let rah = reg_read(REG_RAH0);
        MAC = [
            ral as u8, (ral >> 8) as u8, (ral >> 16) as u8, (ral >> 24) as u8,
            rah as u8, (rah >> 8) as u8,
        ];
        if MAC == [0; 6] || MAC == [0xFF; 6] {
            dmesg::log("e1000: adresse MAC illisible, carte laissee de cote");
            return false;
        }
        if matches!(modele, Puce::Carte | Puce::Integree) {
            // Descripteurs d'origine, les seuls que ce pilote sait lire.
            reg_write(REG_RFCTL, reg_read(REG_RFCTL) & !0x8000);
            // Chaque descripteur emis est rendu tout de suite : l'anneau est court.
            reg_write(REG_TXDCTL, (reg_read(REG_TXDCTL) & !0x003F_0000) | 0x0141_0000);
        }
        if modele == Puce::Integree {
            // Bit reserve au correctif « requetes multiples » de l'I219.
            reg_write(REG_FEXTNVM11, reg_read(REG_FEXTNVM11) | 0x0000_2000);
        }

        // Table de filtrage multicast a zero.
        for i in 0..128 {
            reg_write(REG_MTA + i * 4, 0);
        }

        // --- Anneau de reception ---
        let (rx_ring_p, rx_ring_v) = match memory::alloc_dma(N_RX * DESC_SZ) {
            Some(v) => v, None => { dmesg::log("e1000: alloc DMA RX echec"); return false; }
        };
        let (rx_buf_p, rx_buf_v) = match memory::alloc_dma(N_RX * BUF) {
            Some(v) => v, None => { dmesg::log("e1000: alloc DMA RX buf echec"); return false; }
        };
        RX_RING = rx_ring_v;
        RX_BUF_V = rx_buf_v;
        RX_BUF_P = rx_buf_p;
        for i in 0..N_RX {
            desc_set_u64(RX_RING, i, 0, rx_buf_p + (i * BUF) as u64);
            rx_rend(i);
        }
        reg_write(REG_RDBAL, rx_ring_p as u32);
        reg_write(REG_RDBAH, (rx_ring_p >> 32) as u32);
        reg_write(REG_RDLEN, (N_RX * DESC_SZ) as u32);
        reg_write(REG_RDH, 0);
        if modele.a_files() {
            // Un tampon de 2 Kio par trame, descripteurs avances.
            reg_write(REG_SRRCTL, 0x0200_0002);
            if !ouvre_file(REG_RXDCTL) { dmesg::log("e1000: la file de reception ne s'ouvre pas"); return false; }
        }
        RX_CUR = 0;
        // RCTL: EN | BAM | UPE | MPE | SECRC ; BSIZE 2048 (bits 16-17 = 00).
        reg_write(REG_RCTL, 0x2 | 0x8000 | 0x8 | 0x10 | 0x0400_0000);
        // La queue apres l'ouverture : une file fermee l'oublierait.
        reg_write(REG_RDT, (N_RX - 1) as u32);

        // --- Anneau d'emission ---
        let (tx_ring_p, tx_ring_v) = match memory::alloc_dma(N_TX * DESC_SZ) {
            Some(v) => v, None => { dmesg::log("e1000: alloc DMA TX echec"); return false; }
        };
        let (tx_buf_p, tx_buf_v) = match memory::alloc_dma(N_TX * BUF) {
            Some(v) => v, None => { dmesg::log("e1000: alloc DMA TX buf echec"); return false; }
        };
        TX_RING = tx_ring_v;
        TX_BUF_V = tx_buf_v;
        TX_BUF_P = tx_buf_p;
        for i in 0..N_TX {
            desc_set_u64(TX_RING, i, 0, tx_buf_p + (i * BUF) as u64);
            desc_set_u8(TX_RING, i, 12, 1); // status DD = libre
        }
        reg_write(REG_TDBAL, tx_ring_p as u32);
        reg_write(REG_TDBAH, (tx_ring_p >> 32) as u32);
        reg_write(REG_TDLEN, (N_TX * DESC_SZ) as u32);
        reg_write(REG_TDH, 0);
        reg_write(REG_TDT, 0);
        if modele.a_files() && !ouvre_file(REG_TXDCTL) { dmesg::log("e1000: la file d'emission ne s'ouvre pas"); return false; }
        TX_CUR = 0;
        // TCTL: EN | PSP | CT=0x0F | COLD=0x40.
        reg_write(REG_TCTL, 0x2 | 0x8 | (0x0F << 4) | (0x40 << 12));
        reg_write(REG_TIPG, 0x0060_200A);

        // Active la liaison (Set Link Up + Auto-Speed Detect).
        if modele.a_files() {
            // La vitesse se negocie : rien de force. Et le cable reste alimente
            // (bit absent de la 82576, qui n'a pas ce registre).
            reg_write(REG_CTRL, (reg_read(REG_CTRL) & !0x1800) | 0x40);
            if dev.device != 0x10C9 { reg_write(REG_PHPM, reg_read(REG_PHPM) & !0x20); }
        } else {
            reg_write(REG_CTRL, reg_read(REG_CTRL) | 0x40 | 0x20);
        }

        // Un lien deja etabli n'est pas coupe pour rien.
        if modele.a_files() && reg_read(REG_STATUS) & 0x2 == 0 { renegocie(); }
        READY = true;
    }
    dmesg::log_fmt(format_args!("e1000: initialise (RX/TX prets) 8086:{:04x} {:?}", dev.device, modele));
    true
}

/// Lien physique etabli ?
/// Vitesse negociee du lien, en megabits par seconde. Zero si le lien est bas.
///
/// L'e1000 emule de QEMU annonce toujours un gigabit, et le repeter serait un
/// chiffre faux plutot qu'une absence de chiffre.
pub fn vitesse_mbps() -> u32 {
    if rtl8168::is_ready() { return rtl8168::vitesse_mbps(); }
    unsafe {
        if !READY || PUCE == Puce::Emulee { return 0; }
        let etat = reg_read(REG_STATUS);
        if etat & 0x2 == 0 { return 0; }
        if PUCE == Puce::Rapide && etat & 0x0040_0000 != 0 { return 2500; }
        match (etat >> 6) & 3 { 0 => 10, 1 => 100, _ => 1000 }
    }
}

/// Le lien est-il en duplex integral ?
pub fn duplex_complet() -> bool {
    if rtl8168::is_ready() { return rtl8168::duplex_complet(); }
    link_up()
}

/// Trames perdues faute de tampon, compteur materiel.
pub fn trames_perdues() -> u32 {
    if rtl8168::is_ready() { return rtl8168::trames_perdues(); }
    0
}

/// Demande au PHY de relancer son autonegociation.
pub fn reveille_le_lien() -> bool {
    if rtl8168::is_ready() { return rtl8168::reveille_le_lien(); }
    unsafe { READY && PUCE.a_files() && renegocie() }
}

pub fn link_up() -> bool {
    wifi_actif() || lien_filaire()
}

/// Le cable porte-t-il, quoi que fasse le Wi-Fi ?
fn lien_filaire() -> bool {
    if rtl8168::is_ready() { return rtl8168::link_up(); }
    unsafe {
        if !READY { return false; }
        reg_read(REG_STATUS) & 0x2 != 0 // STATUS.LU
    }
}

/// Emet une trame Ethernet complete. Renvoie false si non prete/trop grande.
pub fn send(frame: &[u8]) -> bool {
    if wifi_actif() { return envoie_radio(frame); }
    let _anneau = ANNEAU_TX.lock();
    envoie_filaire(frame)
}

/// La radio a son propre verrou : ceux des anneaux masquent les interruptions.
fn envoie_radio(frame: &[u8]) -> bool {
    let parti = crate::drivers::iwx::pilote::wifi_envoie(frame);
    if parti { WIFI_TX.fetch_add(1, Ordering::Relaxed); crate::net::tableau::TX.note(frame); }
    parti
}

/// Sous [`ANNEAU_TX`].
fn envoie_filaire(frame: &[u8]) -> bool {
    if rtl8168::is_ready() {
        let ok = rtl8168::send(frame);
        if ok { crate::net::tableau::TX.note(frame); }
        return ok;
    }
    unsafe {
        if !READY || frame.is_empty() || frame.len() > BUF { return false; }
        let i = TX_CUR;

        // ## L'attente est ICI, avant d'ecrire, et elle est courte
        //
        // Le code precedent envoyait la trame PUIS attendait le bit DD jusqu'a
        // UN MILLION de tours de `pause`, gros verrou noyau tenu -- et rendait
        // `true` de toute facon a l'expiration. Cette attente ne servait donc a
        // rien qu'a immobiliser le noyau : `pump` emet un accuse par segment
        // recu, et chacun payait ce prix.
        //
        // La seule attente qui ait un sens est celle-ci : le descripteur que
        // l'on s'apprete a REUTILISER doit avoir ete rendu par la carte. On
        // l'attend brievement, et si l'anneau est encore plein on rend `false`
        // -- ce que les appelants savent traiter, c'est deja ce que rend un
        // `hop_mac` sans reponse. Un accuse TCP est cumulatif, un datagramme
        // est retransmis : ne pas emettre ce tour-ci ne perd rien.
        if TX_UTILISE[i] && desc_get_u8(TX_RING, i, 12) & 0x1 == 0 {
            let mut libre = false;
            for _ in 0..ATTENTE_TX {
                if desc_get_u8(TX_RING, i, 12) & 0x1 != 0 { libre = true; break; }
                core::arch::asm!("pause", options(nomem, nostack));
            }
            if !libre {
                TX_ANNEAU_PLEIN += 1;
                return false;
            }
        }
        // Copie la trame dans le tampon DMA de ce descripteur.
        let dst = TX_BUF_V.add(i * BUF);
        core::ptr::copy_nonoverlapping(frame.as_ptr(), dst, frame.len());
        // Bourrage a la longueur minimale 802.3 : une requete ARP fait
        // quarante-deux octets, et une trame plus courte que soixante est un
        // « runt » qu'un commutateur jette. Voir `rtl8168::TRAME_MIN` pour le
        // defaut que cela corrige sur la machine de reference.
        let longueur = frame.len().max(TRAME_MIN_ETHERNET).min(BUF);
        if longueur > frame.len() {
            core::ptr::write_bytes(dst.add(frame.len()), 0, longueur - frame.len());
        }
        tx_decrit(i, longueur);
        TX_CUR = (i + 1) % N_TX;
        reg_write(REG_TDT, TX_CUR as u32);
        TX_UTILISE[i] = true;
        crate::net::tableau::TX.note(frame);
        true
    }
}

/// Emet par la carte filaire quoi que fasse le Wi-Fi : c'est la voie du
/// pilotage.
pub fn send_filaire(frame: &[u8]) -> bool {
    let _anneau = ANNEAU_TX.lock();
    envoie_filaire(frame)
}

/// La derniere trame rendue par `receive` vient-elle du cable alors qu'Internet
/// passe par le Wi-Fi ? Elle ne concerne alors que le pilotage. N'a de sens que
/// pour l'unique lecteur, le drainage.
pub fn derniere_trame_est_du_pilotage() -> bool { VOIE_PILOTAGE.load(Ordering::Relaxed) }

fn recoit_radio(wifi: bool, out: &mut [u8]) -> Option<usize> {
    let n = wifi.then(|| crate::drivers::iwx::pilote::wifi_recoit(out)).flatten()?;
    WIFI_RX.fetch_add(1, Ordering::Relaxed);
    VOIE_PILOTAGE.store(false, Ordering::Relaxed);
    if let Some(t) = out.get(..n) { crate::net::tableau::RX.note(t); }
    Some(n)
}

/// Tente de recevoir une trame ; copie dans `out`, renvoie sa longueur.
pub fn receive(out: &mut [u8]) -> Option<usize> {
    let wifi = wifi_actif();
    // La carte filaire reste lue, pour le pilotage.
    if let Some(n) = recoit_radio(wifi, out) { return Some(n); }
    let _anneau = ANNEAU_RX.lock();
    VOIE_PILOTAGE.store(wifi, Ordering::Relaxed);
    if rtl8168::is_ready() {
        let n = rtl8168::receive(out)?;
        if let Some(t) = out.get(..n) { crate::net::tableau::RX.note(t); }
        return Some(n);
    }
    unsafe {
        if !READY { return None; }
        let i = RX_CUR;
        let n = rx_arrivee(i)?.min(out.len());
        let src = RX_BUF_V.add(i * BUF);
        core::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), n);
        rx_rend(i);
        reg_write(REG_RDT, i as u32);
        RX_CUR = (i + 1) % N_RX;
        RX_PAQUETS.fetch_add(1, Ordering::Relaxed);
        DERNIER_DESC_CPU.store(i as u64, Ordering::Relaxed);
        crate::net::tableau::RX.note(&out[..n]);
        Some(n)
    }
}

/// Trames effectivement rendues a la pile par ce pilote.
static RX_PAQUETS: AtomicU64 = AtomicU64::new(0);
/// Dernier descripteur repasse materiel -> processeur.
static DERNIER_DESC_CPU: AtomicU64 = AtomicU64::new(0);

/// Le nom du pilote reellement en service, pour les lignes de mesure.
///
/// Les deux cartes ne tombent pas en panne de la meme facon : une ligne
/// `RX_RECOVERY_*` qui ne dit pas laquelle a parle n'est pas exploitable.
pub fn nom_pilote() -> &'static str {
    if wifi_actif() { return "iwx-wifi"; }
    if rtl8168::is_ready() { return "rtl8168"; }
    match unsafe { PUCE } { Puce::Emulee => "e1000", Puce::Carte | Puce::Integree => "e1000e", Puce::Files => "igb", Puce::Rapide => "igc" }
}

/// `(reparations demandees, reparations executees)` du pilote en service.
pub fn compteurs_reparation() -> (u64, u64) {
    if rtl8168::is_ready() {
        let n = rtl8168::releve();
        return (n.reparations_demandees, n.reparations_executees);
    }
    (0, 0)
}

/// L'instantane commun aux deux pilotes, vu par l'e1000.
///
/// Les champs d'interruption restent a zero : ce pilote fonctionne en
/// scrutation et n'en compte aucune. Un zero constant ne peut pas fabriquer
/// de progression -- `verdict_recuperation` n'accepte que des augmentations.
pub fn instantane_rx() -> anneau::InstantaneRx {
    if rtl8168::is_ready() {
        return rtl8168::instantane_rx();
    }
    unsafe {
        if !READY {
            return anneau::InstantaneRx::default();
        }
        anneau::InstantaneRx {
            rx_paquets: RX_PAQUETS.load(Ordering::Relaxed),
            rx_cur: RX_CUR,
            rx_tete_materiel: reg_read(REG_RDH),
            dernier_desc_cpu: DERNIER_DESC_CPU.load(Ordering::Relaxed) as usize,
            own_rendus: RX_PAQUETS.load(Ordering::Relaxed),
            isr_rx_ok: 0,
            rx_ok_sans_progres: 0,
        }
    }
}

/// BANC UNIQUEMENT : provoque un ARRET DE RECEPTION REEL.
///
/// # Pourquoi une vraie panne et pas un drapeau
///
/// Un drapeau qui ferait mentir `receive` testerait le drapeau. Ces deux
/// pannes sont celles du materiel, obtenues en ecrivant dans la carte :
///
///   - `persistant = false` : `RDT = RDH`, plus un seul descripteur libre.
///     La carte n'a nulle part ou ecrire et cesse de livrer. C'est la panne
///     qu'un rearmement repare.
///   - `persistant = true` : `RCTL.EN` a zero, reception coupee dans la puce.
///     Un rearmement d'anneau n'y peut RIEN, et c'est precisement l'interet :
///     une reparation qui s'execute sans que la reception reprenne.
///
/// Les deux sont indiscernables d'en haut -- plus une trame n'entre -- et
/// c'est ce que B3 doit savoir distinguer APRES coup.
pub fn banc_provoque_arret_rx(persistant: bool) {
    unsafe {
        if !READY {
            return;
        }
        if persistant {
            let rctl = reg_read(REG_RCTL);
            reg_write(REG_RCTL, rctl & !0x2);
        } else {
            reg_write(REG_RDT, reg_read(REG_RDH));
        }
    }
}

/// BANC UNIQUEMENT : la reparation d'anneau, telle qu'un pilote la ferait.
///
/// Elle rend au materiel tous les descripteurs que le processeur retient et
/// repose la queue. Elle ne touche PAS a `RCTL` : c'est une reparation
/// d'anneau, pas une remise en service de la puce. Elle guerit donc la
/// premiere panne ci-dessus et pas la seconde -- ce qui est exactement ce
/// qu'il faut pour que « effective » et « inefficace » soient tous deux
/// atteignables sans truquer le verdict.
pub fn banc_repare_anneau_rx() {
    unsafe {
        if !READY {
            return;
        }
        for i in 0..N_RX {
            desc_set_u64(RX_RING, i, 0, RX_BUF_P + (i * BUF) as u64);
            rx_rend(i);
        }
        RX_CUR = 0;
        reg_write(REG_RDH, 0);
        reg_write(REG_RDT, (N_RX - 1) as u32);
    }
}

/// BOUCHAUD_C76_L_ETAT_REEL_DE_L_ANNEAU_RX
///
/// `(rdh, rdt, rx_cur, ready, statut des quatre premiers descripteurs)`.
///
/// La trace DHCP a montre `trames=0` pendant 700 ms alors que l'OFFRE etait
/// SUR LE FIL. Ni Ethernet, ni IPv4, ni UDP, ni le port : le pilote ne rend
/// rien. Reste a savoir si le materiel a ecrit quelque part -- `rdh` avance
/// quand il consomme des descripteurs -- et si le bit DD est pose la ou le
/// pilote regarde.
///
/// Lecture seule, et hors du verrou d'anneau : cette fonction ne doit jamais
/// changer ce qu'elle observe.
pub fn etat_rx() -> (u32, u32, usize, bool, [u8; 4]) {
    unsafe {
        if !READY {
            return (0, 0, 0, false, [0; 4]);
        }
        let mut statuts = [0u8; 4];
        for (k, s) in statuts.iter_mut().enumerate() {
            if k < N_RX {
                *s = desc_get_u8(RX_RING, k, if PUCE.a_files() { 8 } else { 12 });
            }
        }
        (reg_read(REG_RDH), reg_read(REG_RDT), RX_CUR, true, statuts)
    }
}

/// `(status, rctl, ctrl)` relus DANS LA CARTE.
///
/// Ecrire un registre et le croire pose n'est pas la meme chose que le RELIRE.
/// La comparaison boot / plus tard doit porter sur ce que la carte dit, pas
/// sur ce que le pilote a voulu.
pub fn registres_rx() -> (u32, u32, u32) {
    unsafe {
        if !READY {
            return (0, 0, 0);
        }
        (reg_read(REG_STATUS), reg_read(REG_RCTL), reg_read(REG_CTRL))
    }
}

/// Affiche l'etat de la carte (commande `ethinfo`).
pub fn print_info() {
    if rtl8168::is_ready() {
        rtl8168::print_info();
        return;
    }
    if !is_ready() {
        crate::println!("netdev: non initialise (lance 'ifup')");
        return;
    }
    let m = mac();
    crate::println!("e1000: MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}  lien={}",
        m[0], m[1], m[2], m[3], m[4], m[5], if link_up() { "UP" } else { "DOWN" });
}
