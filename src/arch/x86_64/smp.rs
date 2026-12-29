//! SMP x86_64 reel pour Bouchaud OS.
//!
//! Le BSP prepare un trampoline real-mode a 0x8000, reveille les AP par
//! INIT/SIPI, puis chaque AP rejoint le noyau 64 bits avec la PML4 du BSP.
//! Les AP chargent ensuite leur GDT/TSS, IDT, GS per-CPU et MSR syscall avant
//! d'entrer dans la boucle secondaire du scheduler.
//!
//! Strategie du premier scheduler SMP : affinite par processus. Tous les threads
//! d'un meme espace d'adressage restent sur le meme CPU, ce qui evite de rendre
//! obligatoires les TLB shootdowns dans ce jalon tout en parallelisant les
//! processus Ladybird independants (BrowserHost, WebContent, Compositor,
//! RequestServer, ImageDecoder...).

use core::arch::{asm, x86_64::__cpuid};
use core::hint::spin_loop;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};

use crate::arch::x86_64::{cpu_local, gdt, idt, interrupts, usermode};
use crate::kernel::{dmesg, memory, vmm};

pub const MAX_CPUS: usize = 16;
pub const RESCHEDULE_VECTOR: u8 = 0xF1;
pub const TLB_SHOOTDOWN_VECTOR: u8 = 0xF2;
pub const SCHED_QUANTUM_TICKS: u64 = 4;

const IA32_APIC_BASE: u32 = 0x1B;
const APIC_ENABLE: u64 = 1 << 11;
const X2APIC_ENABLE: u64 = 1 << 10;
const X2APIC_EOI: u32 = 0x80B;
const X2APIC_SVR: u32 = 0x80F;
const X2APIC_ICR: u32 = 0x830;
const X2APIC_LVT_TIMER: u32 = 0x832;
const X2APIC_TIMER_INITIAL: u32 = 0x838;
const X2APIC_TIMER_CURRENT: u32 = 0x839;
const X2APIC_TIMER_DIVIDE: u32 = 0x83E;
const IA32_TSC_DEADLINE: u32 = 0x6E0;

const LAPIC_EOI: usize = 0xB0;
const LAPIC_SVR: usize = 0xF0;
const LAPIC_ICR_LOW: usize = 0x300;
const LAPIC_ICR_HIGH: usize = 0x310;
const LAPIC_LVT_TIMER: usize = 0x320;
const LAPIC_TIMER_INITIAL: usize = 0x380;
const LAPIC_TIMER_CURRENT: usize = 0x390;
const LAPIC_TIMER_DIVIDE: usize = 0x3E0;

/// Diviseur du timer local : seize.
///
/// Un diviseur de un ferait deborder le compteur trente-deux bits pendant la
/// calibration sur un bus rapide ; seize laisse une marge confortable sans
/// rendre le quantum granuleux.
const LAPIC_DIVISEUR_16: u32 = 0b0011;

/// Bit de masquage d'une entree LVT.
const LVT_MASQUE: u32 = 1 << 16;
/// Mode periodique : bits 18:17 = 01.
const LVT_PERIODIQUE: u32 = 1 << 17;
/// Mode TSC-deadline : bits 18:17 = 10.
const LVT_TSC_DEADLINE: u32 = 2 << 17;

/// Comment le quantum local est arme sur CE coeur.
///
/// 0 = aucun, 1 = TSC-deadline, 2 = LAPIC periodique.
static MODE_TIMER_LOCAL: core::sync::atomic::AtomicU8 =
    core::sync::atomic::AtomicU8::new(0);
const MODE_AUCUN: u8 = 0;
const MODE_TSC_DEADLINE: u8 = 1;
const MODE_LAPIC_PERIODIQUE: u8 = 2;

/// Compte initial du timer local, calibre une fois par le premier coeur.
///
/// La frequence du bus APIC est la meme pour tous les coeurs d'un paquet : la
/// calibrer par coeur multiplierait un travail identique par seize, et chaque
/// calibration coute une fenetre d'attente.
static LAPIC_COMPTE_QUANTUM: core::sync::atomic::AtomicU32 =
    core::sync::atomic::AtomicU32::new(0);
// The periodic backend temporarily uses one-shot mode for a sleep deadline.
// Keep the original quantum boundary across PIT/device/IPI wakeups.
static QUANTUM_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static PERIODIQUE_COURT: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static PRECIS_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static LAPIC_HZ: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

const TRAMPOLINE_PHYS: u64 = 0x8000;
const MAILBOX_PHYS: u64 = 0x9000;
const BOOT_PML4_PHYS: u64 = 0xA000;
const SIPI_VECTOR: u32 = (TRAMPOLINE_PHYS >> 12) as u32;
const AP_STACK_SIZE: usize = 64 * 1024;

#[repr(align(16))]
#[derive(Clone, Copy)]
struct ApStack([u8; AP_STACK_SIZE]);

static mut AP_STACKS: [ApStack; MAX_CPUS] = [ApStack([0; AP_STACK_SIZE]); MAX_CPUS];

// BOUCHAUD_SMP_PHYSICAL_TICKET_V3
// Trampoline .code16/.code64 a 0x8000. Aucun APIC ID n'est utilise comme
// indice de tableau avant Rust : un `lock xadd` attribue un stack bootstrap.
// Mailbox :
//   +0x00 u32 CR3 bootstrap bas (copie PML4 a 0xA000)
//   +0x08 u64 ap_entry
//   +0x10 u32 next_stack_ticket
//   +0x18 u64 CR3 BSP reel (64 bits)
//   +0x20 u64 stack_top[16]
const TRAMPOLINE: [u8; 174] = [
    0xFA, 0xFC, 0x31, 0xC0, 0x8E, 0xD8, 0x8E, 0xC0, 0x8E, 0xD0, 0x0F, 0x01, 0x16, 0xA8, 0x80, 0x0F,
    0x20, 0xE0, 0x66, 0x83, 0xC8, 0x20, 0x0F, 0x22, 0xE0, 0x66, 0xA1, 0x00, 0x90, 0x0F, 0x22, 0xD8,
    0x66, 0xB9, 0x80, 0x00, 0x00, 0xC0, 0x0F, 0x32, 0x66, 0x0D, 0x00, 0x09, 0x00, 0x00, 0x0F, 0x30,
    0x0F, 0x20, 0xC0, 0x66, 0x0D, 0x01, 0x00, 0x00, 0x80, 0x0F, 0x22, 0xC0, 0x66, 0xEA, 0x44, 0x80,
    0x00, 0x00, 0x08, 0x00, 0x66, 0xB8, 0x10, 0x00, 0x8E, 0xD8, 0x8E, 0xC0, 0x8E, 0xD0, 0x48, 0x8B,
    0x14, 0x25, 0x18, 0x90, 0x00, 0x00, 0x0F, 0x22, 0xDA, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF0, 0x0F,
    0xC1, 0x04, 0x25, 0x10, 0x90, 0x00, 0x00, 0x83, 0xF8, 0x0F, 0x77, 0x1B, 0x48, 0x8B, 0x24, 0xC5,
    0x20, 0x90, 0x00, 0x00, 0x48, 0x85, 0xE4, 0x74, 0x0E, 0x48, 0x83, 0xE4, 0xF0, 0x48, 0x8B, 0x04,
    0x25, 0x08, 0x90, 0x00, 0x00, 0xFF, 0xD0, 0xFA, 0xF4, 0xEB, 0xFD, 0x0F, 0x1F, 0x44, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x9A, 0xAF, 0x00,
    0xFF, 0xFF, 0x00, 0x00, 0x00, 0x92, 0xCF, 0x00, 0x17, 0x00, 0x90, 0x80, 0x00, 0x00,
];

static DISCOVERED: AtomicUsize = AtomicUsize::new(1);
/// BOUCHAUD_SMP_MADT_V1 : processeurs actifs declares par la MADT (0 : pas de
/// MADT lisible ; la decouverte retombe alors sur CPUID).
static MADT_ACTIFS: AtomicUsize = AtomicUsize::new(0);
static MADT_BRANCHABLES: AtomicUsize = AtomicUsize::new(0);

/// Releve la MADT AVANT `init_probe` (les tables ACPI sont lues pendant que la
/// pagination est prete et que rien n'a encore d'effet de bord).
pub fn note_madt(boot: &crate::boot::BootInfo) {
    if let Some(m) = crate::platform::pc::acpi_probe::processeurs_madt(boot) {
        MADT_ACTIFS.store(m.actifs, Ordering::Release);
        MADT_BRANCHABLES.store(m.branchables, Ordering::Release);
    }
}
static ONLINE_CPUS: AtomicUsize = AtomicUsize::new(1);
static ONLINE_MASK: AtomicUsize = AtomicUsize::new(1);
static SCHEDULER_ENABLED: AtomicBool = AtomicBool::new(false);
static LOCAL_SCHED_TIMER: AtomicBool = AtomicBool::new(false);

// BOUCHAUD_SMP_BOOTSTRAP_GUARD_V1
//
// Le crash physique Trigkey apparaissait juste apres `SMP4_STAGE sipi-1` :
// le BSP avait deja IRQ0 actif, le reseau venait de publier `net-lien`, puis
// la fenetre INIT/SIPI laissait le timer entrer dans le chemin reveil/scheduler
// alors que les AP etaient encore entre trampoline, pile bootstrap et etat CPU
// incomplet. Un RSP ring0 hors pile noyau finissait en double faute.
//
// Pendant cette fenetre, le noyau ne doit faire qu'une chose : demarrer les AP.
// Pas de tick scheduler, pas de flush waitqueue, pas de reschedule IPI traite.
static SMP_BOOTSTRAP_GUARD: AtomicBool = AtomicBool::new(false);

pub fn bootstrap_in_progress() -> bool {
    SMP_BOOTSTRAP_GUARD.load(Ordering::Acquire)
}

struct SmpBootstrapGuard {
    interrupts_were_enabled: bool,
}

impl SmpBootstrapGuard {
    fn enter() -> Self {
        let interrupts_were_enabled = x86_64::instructions::interrupts::are_enabled();
        x86_64::instructions::interrupts::disable();
        SMP_BOOTSTRAP_GUARD.store(true, Ordering::Release);
        crate::serial_println!(
            "SMP_BOOT_GUARD_ENTER irq=off previous_irq={}",
            interrupts_were_enabled as u8,
        );
        Self { interrupts_were_enabled }
    }
}

impl Drop for SmpBootstrapGuard {
    fn drop(&mut self) {
        SMP_BOOTSTRAP_GUARD.store(false, Ordering::Release);
        crate::serial_println!(
            "SMP_BOOT_GUARD_EXIT irq=restored previous_irq={}",
            self.interrupts_were_enabled as u8,
        );
        // L'ORDRE EST ICI, ET IL EST DOCUMENTE.
        //
        // `SMP_BOOTSTRAP_GUARD` tombe AVANT le `sti`. La toute premiere
        // interruption apres cette ligne voit donc deja
        // `bootstrap_in_progress() == false` -- alors que `scheduler_enabled`
        // est encore faux et qu'aucune tache n'est installee sur le BSP.
        //
        // Ce lot ne deplace pas le `sti` : il rend le timer indifferent a
        // cette subtilite (voir `politique_vecteurs::timer_runtime_pret`) et
        // il PHOTOGRAPHIE l'etat juste avant, pour que la premiere
        // interruption cesse d'etre une inconnue.
        photographie_avant_sti();
        if self.interrupts_were_enabled {
            x86_64::instructions::interrupts::enable();
        }
    }
}

// ---------------------------------------------------------------------------
// BOUCHAUD_SMP_HANDOFF_V1 : la frontiere la plus mal connue du demarrage
// ---------------------------------------------------------------------------
//
// La derniere ligne normale du releve physique du 14 septembre est
// `SMP_BOOT_GUARD_EXIT`, et la suivante est une double faute. Entre les deux il
// y a exactement une instruction -- `sti` -- et une interruption dont on ne
// savait rien : ni sa source, ni son vecteur, ni si elle a seulement ete
// livree.
//
// Les deux marqueurs ci-dessous encadrent cette instruction. Ils sont
// ONE-SHOT : un booleen atomique, pas une trace par tick.

// BOUCHAUD_SONDE_PREMIERE_IRQ_DESARMEE_AU_DEPART_V1
//
// `true` VEUT DIRE « RIEN A RAPPORTER », ET C'EST L'ETAT DE DEPART.
//
// La sonde partait a `false`, c'est-a-dire ARMEE des l'initialisation
// statique. Sur un chemin ou la garde d'amorcage SMP ne tourne jamais -- une
// seule vCPU, ce que fait `run-reference-stage2.ps1` avec `-smp 1` --
// `photographie_avant_sti()` n'est jamais appelee, et pourtant la toute
// premiere IRQ du demarrage consommait la sonde :
//
//   SMP_HANDOFF_AFTER_FIRST_IRQ vector=0x20 ... scheduler_enabled=0 bootstrap=0
//
// sans aucun `SMP_HANDOFF_BEFORE_STI` avant elle. La ligne annoncait la
// premiere interruption apres une frontiere QUI N'EXISTE PAS sur ce chemin,
// et ses deux zeros se lisaient comme une frontiere franchie.
//
// Un correctif precedent avait deja deplace l'armement dans
// `photographie_avant_sti()` pour la meme raison ; il ne couvrait que le cas
// ou cette fonction tourne. L'etat de depart doit dire la meme chose :
// tant que personne n'a photographie de frontiere, il n'y a pas de « premiere
// interruption apres » a rapporter.
//
// Consequence, et c'est celle qu'on veut : pas de BEFORE_STI, pas de
// AFTER_FIRST_IRQ. Jamais l'un sans l'autre.
static PREMIERE_IRQ_VUE: AtomicBool = AtomicBool::new(true);

/// Photographie early-safe de l'etat juste avant la restauration de l'IF.
///
/// Aucune allocation, aucun verrou, aucune tache supposee. Lire les masques du
/// PIC coute deux `inb` ; lire le SVR du LAPIC une lecture memoire mappee ou un
/// MSR. Rien de tout cela ne perturbe la machine.
fn photographie_avant_sti() {
    let (masque_maitre, masque_esclave) =
        crate::arch::x86_64::interrupts::mask_snapshot();
    let svr = unsafe { lit_svr_local() };
    // ARMER ICI, ET PAS AU DEMARRAGE.
    //
    // Une premiere version posait le drapeau a la construction : il etait
    // alors consomme par la toute premiere IRQ du boot -- celle qui suit le
    // `sti` de `interrupts::init()`, des centaines de millisecondes plus tot.
    // Le marqueur decrivait donc une frontiere que personne ne cherchait.
    // Verifie sous QEMU : il annoncait le vecteur 0x20 AVANT meme que
    // `SMP_HANDOFF_BEFORE_STI` soit imprime.
    //
    // C'est la premiere interruption apres CETTE frontiere qui nous
    // interesse, et elle seule.
    PREMIERE_IRQ_VUE.store(false, Ordering::Release);
    crate::serial_println!(
        "SMP_HANDOFF_BEFORE_STI pic_maitre={:#04x} pic_esclave={:#04x} if={} \
scheduler_enabled={} bootstrap={} lapic_svr={:#x} cpus_en_ligne={}",
        masque_maitre,
        masque_esclave,
        x86_64::instructions::interrupts::are_enabled() as u8,
        scheduler_enabled() as u8,
        bootstrap_in_progress() as u8,
        svr,
        ONLINE_CPUS.load(Ordering::Acquire),
    );
}

/// Le vecteur de spurious que le SVR programme, et son bit d'activation.
unsafe fn lit_svr_local() -> u32 {
    let (x2, lapic) = local_apic();
    if x2 {
        usermode::read_msr(X2APIC_SVR) as u32
    } else {
        lapic_read(lapic, LAPIC_SVR)
    }
}

/// Nomme la PREMIERE interruption livree apres la frontiere, puis se tait.
///
/// Appele depuis chaque gestionnaire installe. Le premier qui arrive gagne ;
/// tous les autres ne paient qu'un `load` relaxe.
pub fn note_premiere_irq(vecteur: u8, rip: u64, rsp: u64) {
    if PREMIERE_IRQ_VUE.load(Ordering::Relaxed) {
        return;
    }
    if PREMIERE_IRQ_VUE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    crate::serial_println!(
        "SMP_HANDOFF_AFTER_FIRST_IRQ vector={:#04x} rip={:#x} rsp={:#x} cpu={} \
scheduler_enabled={} bootstrap={}",
        vecteur,
        rip,
        rsp,
        cpu_index(),
        scheduler_enabled() as u8,
        bootstrap_in_progress() as u8,
    );
}

// BOUCHAUD_SMP_NG3_TLB_SHOOTDOWN_V2
// Une slot par CPU emetteur remplace la mailbox globale NG2. Un CPU ne peut
// avoir qu'un shootdown synchrone en vol (le noyau n'est pas preemptible), mais
// tous les CPU peuvent publier simultanement sans ecraser leurs parametres.
// `sequence == 0` signifie libre; les autres valeurs sont des generations.
struct TlbSlot {
    sequence: AtomicU64,
    pml4: AtomicU64,
    start: AtomicU64,
    len: AtomicU64,
    targets: AtomicU64,
    acknowledgements: AtomicU64,
    attend_sortie_cr3: AtomicBool,
}

impl TlbSlot {
    const fn new() -> Self {
        Self {
            sequence: AtomicU64::new(0),
            pml4: AtomicU64::new(0),
            start: AtomicU64::new(0),
            len: AtomicU64::new(0),
            targets: AtomicU64::new(0),
            acknowledgements: AtomicU64::new(0),
            attend_sortie_cr3: AtomicBool::new(false),
        }
    }
}

static TLB_SLOTS: [TlbSlot; MAX_CPUS] = [const { TlbSlot::new() }; MAX_CPUS];
static TLB_NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static TLB_SHOOTDOWN_COUNT: AtomicU64 = AtomicU64::new(0);

/// Best APIC identifier exposed by CPUID. It is an identifier, never a runtime
/// array index after SMP-NG1.
pub fn hardware_apic_id() -> usize {
    cpu_local::hardware_apic_id() as usize
}

/// Dense Bouchaud logical CPU index.
///
/// Use the same verified TSC_AUX fast path as the scheduler. The shared
/// implementation retains validated GS and logical APIC fallback during boot.
/// Calling cpu_index_from_gs directly here made every timer operation read
/// serializing MSRs even after RDPID/RDTSCP identification was available.
#[inline]
pub fn cpu_index() -> usize {
    usermode::cpu_index()
}

pub fn discovered_cpus() -> usize {
    DISCOVERED.load(Ordering::Acquire)
}

pub fn started_aps() -> usize {
    ONLINE_CPUS.load(Ordering::Acquire).saturating_sub(1)
}

pub fn schedulable_cpus() -> usize {
    ONLINE_CPUS.load(Ordering::Acquire).max(1).min(MAX_CPUS)
}

pub fn is_online(cpu: usize) -> bool {
    cpu < MAX_CPUS && ONLINE_MASK.load(Ordering::Acquire) & (1usize << cpu) != 0
}

pub fn scheduler_enabled() -> bool {
    SCHEDULER_ENABLED.load(Ordering::Acquire)
}

fn spin_delay(iterations: usize) {
    for _ in 0..iterations {
        spin_loop();
    }
}

unsafe fn lapic_read(base: *mut u8, offset: usize) -> u32 {
    read_volatile(base.add(offset) as *const u32)
}

unsafe fn lapic_write(base: *mut u8, offset: usize, value: u32) {
    write_volatile(base.add(offset) as *mut u32, value);
}

unsafe fn wait_xapic_delivery(base: *mut u8) {
    for _ in 0..1_000_000 {
        if lapic_read(base, LAPIC_ICR_LOW) & (1 << 12) == 0 {
            return;
        }
        spin_loop();
    }
}

// P13_APIC_BASE_SANS_RDMSR_V1
//
// `IA32_APIC_BASE` (adresse et mode xAPIC/x2APIC) ne change plus apres
// `enable_local_apic` : le noyau ne bascule jamais le mode x2APIC, et le bit
// d'activation n'est jamais efface. Pourtant `local_apic()` le relisait par
// RDMSR a CHAQUE `eoi_local()` -- chaque entree du vecteur 0xF1 (quantum,
// tir precis, IPI), du shootdown, du GPU -- et a chaque `reschedule_cpu()`.
// Sous KVM, ce MSR n'est jamais en lecture directe : une sortie de VM par
// IRQ et par IPI, sur le chemin echeance -> pret -> elu (doublement couteuse
// en virtualisation imbriquee, celle des runners CI et de WSL2). C'est le
// chemin du P2 : sur un coeur occupe, chaque reveil interactif precis paie
// l'entree du vecteur (EOI) et, en SMP, l'IPI vers son coeur.
//
// La valeur est memorisee PAR COEUR a la premiere lecture, APIC active (le
// mode est par coeur : un firmware peut laisser le BSP en x2APIC et les AP
// en xAPIC). Premiere lecture : le BSP, ou un AP apres `usermode::init_ap`
// (GS et TSC_AUX poses, `cpu_index()` est le sien) -- aucun AP ne touche son
// APIC avant. En SMP1, `init_probe` rend la main avant `enable_local_apic` :
// memoriser la, et non dans `enable_local_apic`, couvre aussi ce cas.
static APIC_BASE_MEMO: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

static X2APIC_BASCULES: AtomicU64 = AtomicU64::new(0);

/// Coeurs passes en x2APIC par le noyau (BOUCHAUD_X2APIC_HYPERVISEUR_V1).
pub fn x2apic_bascules() -> u64 {
    X2APIC_BASCULES.load(Ordering::Relaxed)
}

/// x2APIC disponible (CPUID.1:ECX[21]) ET sous hyperviseur (CPUID.1:ECX[31]).
fn x2apic_sous_hyperviseur() -> bool {
    let ecx = unsafe { core::arch::x86_64::__cpuid(1) }.ecx;
    ecx & (1 << 21) != 0 && ecx & (1 << 31) != 0
}

unsafe fn local_apic() -> (bool, *mut u8) {
    let memo = APIC_BASE_MEMO.get(cpu_index());
    let connue = memo.map_or(0, |m| m.load(Ordering::Relaxed));
    let apic_base = if connue & APIC_ENABLE != 0 {
        connue
    } else {
        let mut apic_base = usermode::read_msr(IA32_APIC_BASE);
        if apic_base & APIC_ENABLE == 0 {
            apic_base |= APIC_ENABLE;
            usermode::write_msr(IA32_APIC_BASE, apic_base);
        }
        // BOUCHAUD_X2APIC_HYPERVISEUR_V1 : sous hyperviseur, passer en x2APIC
        // AVANT de memoriser le mode. En xAPIC, chaque IPI est une ecriture
        // MMIO de l'ICR -- une sortie de VM avec decodage d'instruction (hote
        // AMD sans AVIC) -- suivie d'une scrutation du bit de livraison : le
        // premier point chaud noyau du WebContent (A/B Wikipedia KVM, PR #406).
        // En x2APIC, l'ICR est un MSR que KVM sert sur son chemin rapide, sans
        // scrutation. La transition xAPIC -> x2APIC (EN=1) conserve l'etat de
        // l'APIC ; tout acces du noyau a deja sa forme x2APIC. Materiel nu :
        // inchange tant que le niveau PHYSICAL n'est pas joue.
        if apic_base & X2APIC_ENABLE == 0 && x2apic_sous_hyperviseur() {
            apic_base |= X2APIC_ENABLE;
            usermode::write_msr(IA32_APIC_BASE, apic_base);
            X2APIC_BASCULES.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(memo) = memo {
            memo.store(apic_base, Ordering::Relaxed);
        }
        apic_base
    };
    let x2 = apic_base & X2APIC_ENABLE != 0;
    let phys = apic_base & 0x000f_ffff_ffff_f000;
    (x2, memory::phys_to_virt(phys))
}

unsafe fn enable_local_apic() {
    let (x2, lapic) = local_apic();
    if x2 {
        let svr = usermode::read_msr(X2APIC_SVR);
        usermode::write_msr(X2APIC_SVR, svr | 0x100 | 0xFF);
    } else {
        let svr = lapic_read(lapic, LAPIC_SVR);
        lapic_write(lapic, LAPIC_SVR, svr | 0x100 | 0xFF);
    }
}

/// Une interruption fixe vers CE coeur (raccourci « self »). Sert aux bancs
/// de panne : une interruption parasite sur un vecteur de peripherique
/// (BOUCHAUD_VIRTIO_GPU_IRQ_V1).
#[allow(dead_code)]
pub fn ipi_vers_soi(vecteur: u8) {
    unsafe {
        let (x2, lapic) = local_apic();
        let low = vecteur as u32 | (1 << 18);
        if x2 {
            usermode::write_msr(X2APIC_ICR, low as u64);
        } else {
            xapic_icr(lapic, 0, low);
        }
    }
}

/// BOUCHAUD_ICR_XAPIC_ATOMIQUE_V1 -- UN IPI xAPIC S'ECRIT INTERRUPTIONS
/// MASQUEES.
///
/// En xAPIC, un IPI est DEUX ecritures MMIO : la destination (ICR haut), puis
/// la commande (ICR bas), qui part avec la destination presente a cet
/// instant. Interruptions ouvertes, une IRQ entre les deux qui emet elle-meme
/// un IPI (un reveil publie par le balayage des echeances : `reschedule_cpu`)
/// reecrit l'ICR haut : la commande interrompue part vers le coeur de l'IRQ.
/// Un shootdown cible perdu attend sa reemission ; un IPI de reveil perdu
/// laisse un coeur en `hlt` avec une tache prete. La diffusion par raccourci
/// n'avait pas besoin de la destination ; l'IPI cible (BOUCHAUD_SHOOTDOWN_CIBLE_V1,
/// des centaines de milliers par chargement de page) a multiplie l'exposition
/// sur materiel nu (Trigkey, xAPIC). Sous hyperviseur, l'ICR x2APIC est une
/// seule ecriture de MSR. Seul ecrivain de `LAPIC_ICR_HIGH`
/// (`tools/verifie-shootdown-tlb.py`).
unsafe fn xapic_icr(lapic: *mut u8, haut: u32, bas: u32) {
    ::x86_64::instructions::interrupts::without_interrupts(|| unsafe {
        lapic_write(lapic, LAPIC_ICR_HIGH, haut);
        lapic_write(lapic, LAPIC_ICR_LOW, bas);
        wait_xapic_delivery(lapic);
    });
}

unsafe fn send_all_excluding_self(low: u32) {
    let (x2, lapic) = local_apic();
    let low = low | (3 << 18); // shorthand: all excluding self
    if x2 {
        usermode::write_msr(X2APIC_ICR, low as u64);
    } else {
        xapic_icr(lapic, 0, low);
    }
}

/// Renvoie le vecteur de shootdown a UN seul CPU.
///
/// `send_all_excluding_self` est une diffusion, envoyee une seule fois. Elle
/// suppose que chaque envoi produise un passage distinct dans le handler. Ce
/// contrat n'est pas garanti face a une livraison APIC retardee ou a plusieurs
/// occurrences pendantes du meme vecteur. Reemettre demande de viser
/// precisement ceux qui manquent, comme le fait `reschedule_cpu`.
fn renvoie_shootdown(cpu: usize) {
    if cpu >= schedulable_cpus() || cpu == cpu_index() {
        return;
    }
    unsafe { ipi_shootdown_vers(cpu) };
}

/// L'IPI de shootdown vers UN coeur. `false` si son APIC est inconnu.
unsafe fn ipi_shootdown_vers(cpu: usize) -> bool {
    let Some(id) = cpu_local::CpuId::from_index(cpu) else { return false; };
    let Some(target) = cpu_local::descriptor(id) else { return false; };
    let (x2, lapic) = local_apic();
    if x2 {
        usermode::write_msr(
            X2APIC_ICR,
            ((target.apic_id as u64) << 32) | TLB_SHOOTDOWN_VECTOR as u64,
        );
    } else {
        xapic_icr(lapic, (target.legacy_apic_id as u32) << 24, TLB_SHOOTDOWN_VECTOR as u32);
    }
    true
}

/// BOUCHAUD_SHOOTDOWN_CIBLE_V1 -- l'IPI ne va qu'aux coeurs qui doivent
/// acquitter.
///
/// Avant : une diffusion « tous sauf soi » a chaque shootdown, meme pour un
/// seul coeur vise. Sous KVM SMP16 (A/B Wikipedia, ~400 000 `madvise`), chaque
/// invalidation interrompait quinze vCPU -- y compris des coeurs inactifs,
/// tires de `hlt` pour ne rien acquitter -- et l'ecriture de l'ICR etait le
/// premier point chaud noyau du WebContent. Un coeur qui active l'espace
/// APRES le calcul des cibles recharge CR3 (pas de PCID : TLB vide) ; il n'a
/// jamais eu besoin de l'IPI.
///
/// Diffusion unique quand TOUS les autres coeurs en ligne sont vises
/// (barriere CR3, espace actif partout) : un envoi au lieu de N. Repli sur la
/// diffusion si un APIC cible est inconnu -- jamais un acquittement manquant.
/// La reemission des manquants (BOUCHAUD_C1_SHOOTDOWN_REEMISSION_V1) reste.
unsafe fn envoie_shootdown(cibles: u64, autres_en_ligne: u64) {
    if cibles == autres_en_ligne {
        TLB_IPI_DIFFUSES.fetch_add(1, Ordering::Relaxed);
        send_all_excluding_self(TLB_SHOOTDOWN_VECTOR as u32);
        return;
    }
    let mut reste = cibles;
    while reste != 0 {
        let cpu = reste.trailing_zeros() as usize;
        reste &= reste - 1;
        if !ipi_shootdown_vers(cpu) {
            TLB_IPI_DIFFUSES.fetch_add(1, Ordering::Relaxed);
            send_all_excluding_self(TLB_SHOOTDOWN_VECTOR as u32);
            return;
        }
        TLB_IPI_CIBLES.fetch_add(1, Ordering::Relaxed);
    }
}

static TLB_IPI_CIBLES: AtomicU64 = AtomicU64::new(0);
static TLB_IPI_DIFFUSES: AtomicU64 = AtomicU64::new(0);

/// `(IPI de shootdown cibles, diffusions)` -- BOUCHAUD_SHOOTDOWN_CIBLE_V1.
pub fn tlb_ipi_envoyes() -> (u64, u64) {
    (TLB_IPI_CIBLES.load(Ordering::Relaxed), TLB_IPI_DIFFUSES.load(Ordering::Relaxed))
}

/// Shootdowns ayant exige au moins une reemission.
static TLB_RELANCES: AtomicU64 = AtomicU64::new(0);
/// IPI de shootdown reemis, tous CPU confondus.
static TLB_IPI_REEMIS: AtomicU64 = AtomicU64::new(0);
/// Shootdowns arretes fail-closed apres absence persistante d'ACK.
static TLB_ECHECS: AtomicU64 = AtomicU64::new(0);

pub fn tlb_relances() -> (u64, u64) {
    (
        TLB_RELANCES.load(Ordering::Relaxed),
        TLB_IPI_REEMIS.load(Ordering::Relaxed),
    )
}

pub fn eoi_local() {
    // P13_EOI_PARAVIRTUALISE_V1 : sous KVM, l'hote peut dispenser cette
    // interruption de l'ecriture EOI (une sortie de VM de moins par IRQ).
    if crate::arch::x86_64::eoi_pv::eoi_dispense(cpu_index()) {
        return;
    }
    unsafe {
        let (x2, lapic) = local_apic();
        if x2 {
            usermode::write_msr(X2APIC_EOI, 0);
        } else {
            lapic_write(lapic, LAPIC_EOI, 0);
        }
    }
}

/// Reveille les CPU secondaires et leur demande un point d'ordonnancement.
/// Vecteur d'arret de panique : le CPU qui le recoit s'arrete definitivement.
/// Delai avant de reemettre un IPI de shootdown a un CPU qui n'a pas encore
/// acquitte. Assez long pour qu'un acquittement normal arrive largement
/// avant, assez court pour qu'un IPI perdu ne coute qu'un sursaut.
const RELANCE_SHOOTDOWN_NS: u64 = 2_000_000;
/// Une traduction perimee ne doit jamais etre acceptee. Apres cette borne on
/// panique donc explicitement au lieu de boucler pour toujours ou de continuer.
const ECHEC_SHOOTDOWN_NS: u64 = 2_000_000_000;

pub const PANIC_STOP_VECTOR: u8 = 0xF3;

/// Arrete tous les autres CPU apres une faute fatale.
///
/// # Pourquoi un vecteur dedie
///
/// Le vecteur de replanification peut commuter : c'est
/// exactement ce qu'il ne faut pas faire quand l'etat du noyau est douteux. Ce
/// vecteur-ci ne fait rien d'autre que `cli; hlt`.
///
/// Un seul envoi, en diffusion. Pas de boucle d'attente, pas d'accuse : un CPU
/// qui ne repond pas est deja perdu, et l'attendre empecherait la sortie de
/// panique de partir.
/// BOUCHAUD_RELEVE_NMI_V1 (#283) : une NMI a tous les autres coeurs.
///
/// Mode de livraison NMI (bits 8-10 = 100b) : le vecteur est ignore, et la
/// NMI est servie MEME interruptions masquees. C'est la seule facon de savoir
/// ou s'execute un coeur fige en mode noyau, IF=0, qui ne recoit plus aucun
/// IPI (gel de main@eb6f115 : coeurs 1 a 3 sans IPI depuis 820 s). Le
/// gestionnaire ne fait que noter son cadre (`note_nmi`) : aucun verrou, aucune
/// allocation, aucune impression.
pub fn nmi_aux_autres_cpu() {
    unsafe { send_all_excluding_self(4 << 8) };
}

pub fn arrete_les_autres_cpu() {
    unsafe { send_all_excluding_self(PANIC_STOP_VECTOR as u32) };
}

pub fn broadcast_reschedule() {
    if schedulable_cpus() <= 1 {
        return;
    }
    unsafe { send_all_excluding_self(RESCHEDULE_VECTOR as u32) };
}

/// Wake one logical CPU. Normal task wakeups use this path; broadcasts are
/// reserved for exceptional machine-wide state changes.
pub fn reschedule_cpu(cpu: usize) {
    if cpu >= schedulable_cpus() || cpu == cpu_index() {
        return;
    }
    let Some(id) = cpu_local::CpuId::from_index(cpu) else { return; };
    let Some(target) = cpu_local::descriptor(id) else { return; };
    unsafe {
        let (x2, lapic) = local_apic();
        if x2 {
            usermode::write_msr(
                X2APIC_ICR,
                ((target.apic_id as u64) << 32) | RESCHEDULE_VECTOR as u64,
            );
        } else {
            xapic_icr(lapic, (target.legacy_apic_id as u32) << 24, RESCHEDULE_VECTOR as u32);
        }
    }
}

fn tsc_deadline_supported() -> bool {
    __cpuid(1).ecx & (1 << 24) != 0 && crate::kernel::timer::tsc_hz().is_some()
}

/// Ecrit un registre du timer local, quel que soit le mode APIC.
unsafe fn timer_local_ecrit(x2: bool, lapic: *mut u8, msr: u32, offset: usize, valeur: u32) {
    if x2 {
        usermode::write_msr(msr, valeur as u64);
    } else {
        lapic_write(lapic, offset, valeur);
    }
}

/// Lit le compteur courant du timer local.
unsafe fn timer_local_courant(x2: bool, lapic: *mut u8) -> u32 {
    if x2 {
        usermode::read_msr(X2APIC_TIMER_CURRENT) as u32
    } else {
        lapic_read(lapic, LAPIC_TIMER_CURRENT)
    }
}

/// Mesure la frequence du timer local en la comparant au TSC.
///
/// # Pourquoi contre le TSC et pas contre le PIT
///
/// Le PIT n'existe que sur un coeur -- c'est tout le probleme qu'on corrige
/// ici. Le TSC, lui, est lisible depuis n'importe quel coeur et sa frequence
/// est deja etablie au demarrage (`BOUCHAUD_TSC_EARLY_CALIBRATION_OK`).
///
/// Le timer est MASQUE pendant la mesure : une interruption de quantum au
/// milieu d'une calibration fausserait la calibration ET arriverait avant que
/// l'ordonnanceur ne soit pret a la recevoir.
fn calibre_timer_local() -> Option<u32> {
    let tsc_hz = crate::kernel::timer::tsc_hz()?;
    // Dix millisecondes : assez long pour que la granularite du diviseur
    // disparaisse, assez court pour ne pas retarder l'amorcage.
    let cycles_fenetre = tsc_hz / 100;
    if cycles_fenetre == 0 {
        return None;
    }
    unsafe {
        let (x2, lapic) = local_apic();
        timer_local_ecrit(x2, lapic, X2APIC_TIMER_DIVIDE, LAPIC_TIMER_DIVIDE, LAPIC_DIVISEUR_16);
        timer_local_ecrit(
            x2, lapic, X2APIC_LVT_TIMER, LAPIC_LVT_TIMER,
            RESCHEDULE_VECTOR as u32 | LVT_MASQUE,
        );
        timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, u32::MAX);

        let depart = crate::arch::x86_64::cpu::rdtsc();
        while crate::arch::x86_64::cpu::rdtsc().wrapping_sub(depart) < cycles_fenetre {
            core::hint::spin_loop();
        }
        let reste = timer_local_courant(x2, lapic);
        let ecoule_tsc = crate::arch::x86_64::cpu::rdtsc().wrapping_sub(depart);
        // Arreter le compteur : un timer laisse libre continuerait de decompter
        // jusqu'a zero et leverait une interruption hors quantum.
        timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, 0);

        let tics = u32::MAX.wrapping_sub(reste) as u64;
        // Un compteur qui n'a pas bouge veut dire que le timer local ne compte
        // pas. Deviner une frequence a partir de zero armerait un quantum au
        // hasard : mieux vaut rendre None et rester sur le repli.
        if tics == 0 || ecoule_tsc == 0 {
            return None;
        }
        let hz = tics.saturating_mul(tsc_hz) / ecoule_tsc;
        LAPIC_HZ.store(hz, Ordering::Relaxed);
        let compte = hz.saturating_mul(SCHED_QUANTUM_TICKS) / 1000;
        u32::try_from(compte.max(1)).ok()
    }
}

/// Programme le quantum local de CE coeur.
///
/// # LE DEFAUT QUE CECI CORRIGE, MESURE SUR LA MACHINE DE REFERENCE
///
/// Seul le mode TSC-deadline etait implemente. Or TSC-deadline est une
/// fonctionnalite Intel : `CPUID.1:ECX[24]`. Le TRIGKEY porte un Ryzen 7
/// 5800H -- `BOUCHAUD_HWPROBE_CPU vendor=AuthenticAMD logical=16` -- qui ne
/// l'expose pas.
///
/// Consequence : `init_local_scheduler_timer` rendait faux, AUCUN coeur
/// n'avait de timer local, et le seul battement du systeme restait le PIT, qui
/// est une source unique routee vers un seul coeur. L'enregistreur de vol
/// physique ne contient que des evenements de `cpu=0`, et les compteurs de
/// tick le confirment a chaque echantillon : `timer0` avance de deux mille a
/// treize mille, `timer1`, `timer2` et `timer3` restent a zero.
///
/// Quinze coeurs sur seize etaient donc en ligne, comptes dans
/// `SMP4_AP_STARTED count=15`, et incapables de preempter quoi que ce soit.
///
/// # Le repli
///
/// Le mode PERIODIQUE du timer LAPIC existe depuis le Pentium et n'a jamais
/// ete propre a un fondeur. Il se rearme tout seul : c'est meme plus simple
/// que TSC-deadline, qui exige une reecriture du MSR a chaque interruption.
fn init_local_scheduler_timer() -> bool {
    // TSC-deadline d'abord quand il existe : il derive du TSC, donc il ne
    // depend d'aucune frequence de bus a calibrer.
    if tsc_deadline_supported() {
        unsafe {
            let (x2, lapic) = local_apic();
            let lvt = RESCHEDULE_VECTOR as u32 | LVT_TSC_DEADLINE;
            timer_local_ecrit(x2, lapic, X2APIC_LVT_TIMER, LAPIC_LVT_TIMER, lvt);
        }
        SOUS_HYPERVISEUR.store(
            unsafe { core::arch::x86_64::__cpuid(1) }.ecx & (1 << 31) != 0,
            Ordering::Release,
        );
        MODE_TIMER_LOCAL.store(MODE_TSC_DEADLINE, Ordering::Release);
        arm_local_scheduler_timer();
        return true;
    }

    // Sinon le mode periodique. Le compte est calibre UNE fois : la frequence
    // du bus APIC est la meme pour tous les coeurs d'un paquet.
    let mut compte = LAPIC_COMPTE_QUANTUM.load(Ordering::Acquire);
    if compte == 0 {
        let Some(mesure) = calibre_timer_local() else { return false };
        LAPIC_COMPTE_QUANTUM.store(mesure, Ordering::Release);
        compte = mesure;
    }
    unsafe {
        let (x2, lapic) = local_apic();
        timer_local_ecrit(x2, lapic, X2APIC_TIMER_DIVIDE, LAPIC_TIMER_DIVIDE, LAPIC_DIVISEUR_16);
        timer_local_ecrit(
            x2, lapic, X2APIC_LVT_TIMER, LAPIC_LVT_TIMER,
            RESCHEDULE_VECTOR as u32 | LVT_PERIODIQUE,
        );
        // L'ecriture du compte initial DEMARRE le timer : elle vient en
        // dernier, une fois le vecteur et le mode en place.
        timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, compte);
    }
    QUANTUM_NS[cpu_index()].store(crate::kernel::timer::monotonic_ns()
        .saturating_add(SCHED_QUANTUM_TICKS * 1_000_000), Ordering::Relaxed);
    MODE_TIMER_LOCAL.store(MODE_LAPIC_PERIODIQUE, Ordering::Release);
    true
}

pub fn arm_local_scheduler_timer() {
    // EN MODE PERIODIQUE, IL N'Y A RIEN A REARMER, ET SURTOUT RIEN A ECRIRE.
    //
    // `IA32_TSC_DEADLINE` n'existe pas sur un processeur sans TSC-deadline :
    // l'ecrire y leve une faute de protection generale. Le mode doit donc
    // decider AVANT toute ecriture, et non le seul drapeau « un timer local
    // est actif ».
    match MODE_TIMER_LOCAL.load(Ordering::Acquire) {
        MODE_LAPIC_PERIODIQUE => ::x86_64::instructions::interrupts::without_interrupts(|| {
            let cpu = cpu_index();
            let compte = LAPIC_COMPTE_QUANTUM.load(Ordering::Acquire);
            let now = crate::kernel::timer::monotonic_ns();
            let court = PERIODIQUE_COURT[cpu].swap(false, Ordering::Relaxed);
            ARME_PRECIS[cpu].store(false, Ordering::Relaxed);
            PRECIS_NS[cpu].store(0, Ordering::Relaxed);
            if compte != 0 {
                unsafe {
                    let (x2, lapic) = local_apic();
                    let restant = if court {
                        // Disable the short one-shot count before restoring periodic
                        // mode. Otherwise an overdue count (possibly 1) becomes a
                        // periodic timer until the next write; QEMU's timer thread
                        // can loop on that interval and prevent the vCPU progressing.
                        timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, 0);
                        timer_local_ecrit(x2, lapic, X2APIC_LVT_TIMER, LAPIC_LVT_TIMER,
                            RESCHEDULE_VECTOR as u32 | LVT_PERIODIQUE);
                        timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, compte);
                        compte
                    } else {
                        // The hardware already reloaded it: preserve its phase.
                        timer_local_courant(x2, lapic)
                    };
                    let ns = (u64::from(restant) * SCHED_QUANTUM_TICKS * 1_000_000)
                        .div_ceil(u64::from(compte));
                    QUANTUM_NS[cpu].store(now.saturating_add(ns.max(1)), Ordering::Relaxed);
                }
                ARME_OCCUPE[cpu].store(false, Ordering::Relaxed);
                // BOUCHAUD_REVEIL_OCCUPE_PERIODIQUE_V1 : nouveau quantum, mais
                // une echeance interactive de ce coeur tombe avant lui.
                if let Some(cible) = borne_occupee_periodique(cpu, now) {
                    periodique_arme_avant(cpu, cible);
                }
            }
        }),
        // Interruptions coupees : le MSR et l'etat qui le decrit (`ARME_TSC`,
        // `QUANTUM_TSC`, `ARME_OCCUPE`) changent ensemble -- l'appel au retour
        // de `hlt` se fait interruptions ouvertes, et le gestionnaire du meme
        // coeur rearme aussi.
        MODE_TSC_DEADLINE => ::x86_64::instructions::interrupts::without_interrupts(|| {
            if let Some(hz) = crate::kernel::timer::tsc_hz() {
                let delta = (hz as u128)
                    .saturating_mul(SCHED_QUANTUM_TICKS as u128)
                    .div_ceil(1000)
                    .min(u64::MAX as u128) as u64;
                let maintenant = crate::arch::x86_64::cpu::rdtsc();
                let quantum = maintenant.saturating_add(delta.max(1));
                let cpu = cpu_index();
                // BOUCHAUD_REVEIL_PRECIS_OCCUPE_V1 : un sommeil interactif
                // attache a ce coeur, echu avant la fin du quantum, avance le
                // minuteur ; la fin du quantum reste connue (`QUANTUM_TSC`).
                let (echeance, occupe) = match cible_occupee(cpu, maintenant) {
                    Some(cible) if cible < quantum => (cible, true),
                    _ => (quantum, false),
                };
                // Nouveau quantum : invalider l'ancienne programmation,
                // meme si une horloge de test rend la meme cible.
                ETAT_DEADLINE[cpu].store(crate::kernel::reveil_precis::EtatDeadline::Invalide as u8, Ordering::Relaxed);
                programme_deadline(cpu, echeance, if occupe {
                    crate::kernel::reveil_precis::EtatDeadline::Interactif
                } else { crate::kernel::reveil_precis::EtatDeadline::Quantum });
                // BOUCHAUD_REVEIL_PRECIS_V1 : le minuteur porte le quantum ;
                // tout armement precis est remplace.
                if cpu < MAX_CPUS {
                    ARME_PRECIS[cpu].store(false, Ordering::Relaxed);
                    QUANTUM_TSC[cpu].store(quantum, Ordering::Relaxed);
                    ARME_OCCUPE[cpu].store(occupe, Ordering::Relaxed);
                }
                if occupe {
                    ARMES_OCCUPES.fetch_add(1, Ordering::Relaxed);
                }
            }
        }),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// BOUCHAUD_REVEIL_PRECIS_OCCUPE_V1 -- sommeils interactifs sur coeur occupe
// ---------------------------------------------------------------------------

/// La fin du quantum en cours, par coeur (TSC). Un tir AVANT elle n'est pas
/// une fin de quantum.
static QUANTUM_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// Le minuteur porte une echeance de sommeil interactif, avant la fin du
/// quantum, sur un coeur qui travaille.
static ARME_OCCUPE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static ARMES_OCCUPES: AtomicU64 = AtomicU64::new(0);
static TIRS_ANTICIPES: AtomicU64 = AtomicU64::new(0);
static AVANCES_OCCUPEES: AtomicU64 = AtomicU64::new(0);

/// Le TSC a armer sur ce coeur occupe pour les sommeils interactifs qui lui
/// sont attaches, si la politique et le domaine le permettent.
fn cible_occupee(cpu: usize, tsc_maintenant: u64) -> Option<u64> {
    // L'IRQ du timer traverse aussi HLT. Y réarmer la borne « occupée »
    // vole la prochaine échéance au chemin idle : décide_motif la refuse
    // ensuite comme QuantumAvant, bien que ce soit un sommeil déjà armé.
    // Pendant l'idle, restaurer le quantum ; seul l'armement avant HLT
    // choisit la borne globale/propre. Aucun changement de mode LVT ici.
    if cpu >= MAX_CPUS || !REVEIL_PRECIS.load(Ordering::Relaxed)
        || crate::arch::x86_64::cpu::is_idle(cpu)
    {
        return None;
    }
    if !SOUS_HYPERVISEUR.load(Ordering::Relaxed) && !REVEIL_PRECIS_MATERIEL.load(Ordering::Relaxed) {
        return None;
    }
    let maintenant = crate::kernel::timer::monotonic_ns();
    let borne = crate::kernel::task::borne_interactive_a_jour(cpu, maintenant);
    let ns = crate::kernel::reveil_precis::echeance_occupee(borne, maintenant)?;
    let cible = crate::kernel::timer::tsc_pour_ns(ns)?;
    Some(cible.max(tsc_maintenant.saturating_add(1)))
}

/// BOUCHAUD_REVEIL_OCCUPE_PERIODIQUE_V1 -- la borne interactive d'un coeur
/// OCCUPE en mode LAPIC periodique (Trigkey : AMD Zen 3, sans TSC-deadline).
///
/// Sans elle, un sommeil interactif attache a un coeur qui calcule n'etait
/// detecte qu'au tic suivant -- jusqu'a un quantum (4 ms) de retard, sur la
/// machine reelle comme sous TCG (`REVEIL_PRECIS ... armes=0`). Le TSC-deadline
/// sous hyperviseur avait deja cette borne (`cible_occupee`).
///
/// Une borne DEJA ECHUE n'est pas armee : le vecteur vient de servir les
/// echeances (`sert_echeances_au_vecteur_local`) ; si elle l'est encore, son
/// service a ete refuse (section non preemptible) et un compte de 20 us la
/// referait tirer en boucle. Le tic s'en charge, comme avant.
fn borne_occupee_periodique(cpu: usize, maintenant_ns: u64) -> Option<u64> {
    if cpu >= MAX_CPUS || !REVEIL_PRECIS.load(Ordering::Relaxed)
        || !REVEIL_PRECIS_PERIODIQUE.load(Ordering::Relaxed)
        || crate::arch::x86_64::cpu::is_idle(cpu)
    {
        return None;
    }
    let borne = crate::kernel::task::borne_interactive_a_jour(cpu, maintenant_ns);
    crate::kernel::reveil_precis::echeance_occupee_periodique(borne, maintenant_ns)
}

/// Mode periodique : avance le minuteur local a `cible_ns` si elle tombe
/// avant la fin du quantum et avant le compte deja arme. Passe en one-shot
/// (`PERIODIQUE_COURT`) en gardant la phase du quantum (`QUANTUM_NS`) : le
/// tir est alors ANTICIPE (`tir_anticipe`), sans imputation ni rotation, et
/// `rearme_reste_du_quantum` restaure le reste. Interruptions masquees, coeur
/// proprietaire.
fn periodique_arme_avant(cpu: usize, cible_ns: u64) -> bool {
    debug_assert!(!::x86_64::instructions::interrupts::are_enabled());
    let quantum = LAPIC_COMPTE_QUANTUM.load(Ordering::Acquire);
    if cpu >= MAX_CPUS || quantum == 0 {
        return false;
    }
    let par_ms = u64::from(quantum) / SCHED_QUANTUM_TICKS;
    let now = crate::kernel::timer::monotonic_ns();
    unsafe {
        let (x2, lapic) = local_apic();
        let restant = timer_local_courant(x2, lapic);
        let court = PERIODIQUE_COURT[cpu].load(Ordering::Relaxed);
        let fin_quantum = if court {
            QUANTUM_NS[cpu].load(Ordering::Relaxed)
        } else {
            now.saturating_add((u64::from(restant) * SCHED_QUANTUM_TICKS * 1_000_000).div_ceil(u64::from(quantum)))
        };
        // Le compte en cours (quantum ou echeance plus proche) n'est jamais
        // repousse.
        let Some(compte) = crate::kernel::reveil_precis::compte_occupe_periodique(
            cible_ns, now, fin_quantum, restant, par_ms)
        else { return false; };
        if !court {
            QUANTUM_NS[cpu].store(fin_quantum, Ordering::Relaxed);
            timer_local_ecrit(x2, lapic, X2APIC_LVT_TIMER, LAPIC_LVT_TIMER, RESCHEDULE_VECTOR as u32);
            PERIODIQUE_COURT[cpu].store(true, Ordering::Relaxed);
        }
        PRECIS_NS[cpu].store(cible_ns, Ordering::Relaxed);
        timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, compte);
    }
    ARME_OCCUPE[cpu].store(true, Ordering::Relaxed);
    ARMES_OCCUPES.fetch_add(1, Ordering::Relaxed);
    true
}

/// A l'entree du vecteur local, AVANT tout rearmement : ce tir est-il
/// anticipe -- echeance interactive armee, quantum non echu ? Un IPI recu dans
/// la meme fenetre est traite de meme : il ne met pas fin au quantum non plus.
pub fn tir_anticipe(entree_tsc: u64) -> bool {
    let cpu = cpu_index();
    let anticipe = match MODE_TIMER_LOCAL.load(Ordering::Acquire) {
        MODE_TSC_DEADLINE => crate::kernel::reveil_precis::avant_quantum(
            entree_tsc, QUANTUM_TSC[cpu].load(Ordering::Relaxed)),
        MODE_LAPIC_PERIODIQUE => crate::kernel::reveil_precis::avant_quantum(
            crate::kernel::timer::monotonic_ns(), QUANTUM_NS[cpu].load(Ordering::Relaxed)),
        _ => false,
    };
    if anticipe {
        TIRS_ANTICIPES.fetch_add(1, Ordering::Relaxed);
    }
    anticipe
}

/// Apres un tir anticipe : rearme la fin du quantum EN COURS (pas un nouveau
/// quantum : la tache courante n'a pas a gagner de temps a chaque sommeil
/// servi), ou la prochaine echeance interactive si elle vient avant.
///
/// P13_QUANTUM_ECHU_PENDANT_TIR_V1 : rend `false` quand le quantum a expire
/// entre l'entree du vecteur et ce rearmement (balayage des dormeurs, IPI
/// tombe juste avant la fin) : un quantum NEUF est alors arme, et l'entree
/// est une fin de quantum. Le gestionnaire la classait encore « anticipee »
/// sur le TSC d'entree : ni imputation du quantum, ni rotation
/// (`preempt_from_irq` renoncait sans demande), et la tache courante
/// enchainait un second quantum. Le mode periodique ne donne jamais de
/// quantum neuf ici (le reste echu tire au compte suivant) : `true`.
pub fn rearme_reste_du_quantum() -> bool {
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) == MODE_LAPIC_PERIODIQUE {
        let cpu = cpu_index();
        if !PERIODIQUE_COURT[cpu].load(Ordering::Relaxed) { return true; }
        let precis = ARME_PRECIS[cpu].swap(false, Ordering::Relaxed);
        // A final one-shot can arrive just before the software boundary due
        // to count conversion. Rearm it if exhausted; an ordinary IPI with
        // a live remaining timer needs no register write.
        if !precis {
            let restant = unsafe { let (x2, lapic) = local_apic(); timer_local_courant(x2, lapic) };
            if restant != 0 { return true; }
        }
        PRECIS_NS[cpu].store(0, Ordering::Relaxed);
        ARME_OCCUPE[cpu].store(false, Ordering::Relaxed);
        let now = crate::kernel::timer::monotonic_ns();
        let compte = crate::kernel::reveil_precis::reste_compte(
            QUANTUM_NS[cpu].load(Ordering::Relaxed), now,
            u64::from(LAPIC_COMPTE_QUANTUM.load(Ordering::Relaxed)) / SCHED_QUANTUM_TICKS);
        unsafe {
            let (x2, lapic) = local_apic();
            timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, compte);
        }
        // BOUCHAUD_REVEIL_OCCUPE_PERIODIQUE_V1 : la prochaine echeance
        // interactive de ce coeur, si elle vient avant le reste du quantum.
        if let Some(cible) = borne_occupee_periodique(cpu, now) {
            periodique_arme_avant(cpu, cible);
        }
        // Still one-shot: only QuantumExpired restores periodic mode.
        return true;
    }
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) != MODE_TSC_DEADLINE { return true; }
    let cpu = cpu_index();
    let maintenant = crate::arch::x86_64::cpu::rdtsc();
    if cpu >= MAX_CPUS
        || !crate::kernel::reveil_precis::avant_quantum(maintenant, QUANTUM_TSC[cpu].load(Ordering::Relaxed))
    {
        arm_local_scheduler_timer();
        return false;
    }
    let quantum = QUANTUM_TSC[cpu].load(Ordering::Relaxed);
    let (echeance, occupe) = match cible_occupee(cpu, maintenant) {
        Some(cible) if cible < quantum => (cible, true),
        _ => (quantum, false),
    };
    programme_deadline(cpu, echeance, if occupe {
        crate::kernel::reveil_precis::EtatDeadline::Interactif
    } else { crate::kernel::reveil_precis::EtatDeadline::Quantum });
    ARME_PRECIS[cpu].store(false, Ordering::Relaxed);
    ARME_OCCUPE[cpu].store(occupe, Ordering::Relaxed);
    true
}

/// Une tache interactive s'endort sur ce coeur, qui va executer autre chose :
/// le minuteur est avance a son echeance s'il portait plus tard.
pub fn avance_pour_sommeil_interactif(echeance_ns: u64) {
    // BOUCHAUD_REVEIL_OCCUPE_PERIODIQUE_V1 : meme avance en mode periodique.
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) == MODE_LAPIC_PERIODIQUE {
        if !LOCAL_SCHED_TIMER.load(Ordering::Acquire)
            || !REVEIL_PRECIS.load(Ordering::Relaxed)
            || !REVEIL_PRECIS_PERIODIQUE.load(Ordering::Relaxed)
        {
            return;
        }
        ::x86_64::instructions::interrupts::without_interrupts(|| {
            let cpu = cpu_index();
            let now = crate::kernel::timer::monotonic_ns();
            if cpu < MAX_CPUS && !ARME_PRECIS[cpu].load(Ordering::Relaxed) && echeance_ns > now {
                if periodique_arme_avant(cpu, echeance_ns) {
                    AVANCES_OCCUPEES.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        return;
    }
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) != MODE_TSC_DEADLINE
        || !LOCAL_SCHED_TIMER.load(Ordering::Acquire)
        || !REVEIL_PRECIS.load(Ordering::Relaxed)
        || (!SOUS_HYPERVISEUR.load(Ordering::Relaxed) && !REVEIL_PRECIS_MATERIEL.load(Ordering::Relaxed))
    {
        return;
    }
    ::x86_64::instructions::interrupts::without_interrupts(|| {
        let cpu = cpu_index();
        if cpu >= MAX_CPUS || ARME_PRECIS[cpu].load(Ordering::Relaxed) {
            return;
        }
        let maintenant = crate::arch::x86_64::cpu::rdtsc();
        let Some(ns) = crate::kernel::reveil_precis::echeance_occupee(
            echeance_ns,
            crate::kernel::timer::monotonic_ns(),
        ) else {
            return;
        };
        let Some(cible) = crate::kernel::timer::tsc_pour_ns(ns) else { return };
        let cible = cible.max(maintenant.saturating_add(1));
        if cible < porte(ARME_TSC[cpu].load(Ordering::Relaxed), maintenant)
            && cible < porte(QUANTUM_TSC[cpu].load(Ordering::Relaxed), maintenant)
        {
            programme_deadline(cpu, cible, crate::kernel::reveil_precis::EtatDeadline::Interactif);
            ARME_OCCUPE[cpu].store(true, Ordering::Relaxed);
            AVANCES_OCCUPEES.fetch_add(1, Ordering::Relaxed);
        }
    });
}

/// `(armements occupes, tirs anticipes, avances a l'endormissement)`.
pub fn compteurs_reveil_occupe() -> (u64, u64, u64) {
    (
        ARMES_OCCUPES.load(Ordering::Relaxed),
        TIRS_ANTICIPES.load(Ordering::Relaxed),
        AVANCES_OCCUPEES.load(Ordering::Relaxed),
    )
}

/// Le mode de quantum local de ce coeur, pour le diagnostic.
pub fn mode_timer_local() -> &'static str {
    match MODE_TIMER_LOCAL.load(Ordering::Acquire) {
        MODE_TSC_DEADLINE => "tsc-deadline",
        MODE_LAPIC_PERIODIQUE => "lapic-periodique",
        _ => "aucun",
    }
}

/// Frequence mesuree du timer local, en hertz. Zero en mode TSC-deadline.
pub fn lapic_hz() -> u64 {
    LAPIC_HZ.load(Ordering::Relaxed)
}

/// Combien de coeurs battent VRAIMENT, mesure et non deduite.
///
/// # Pourquoi une mesure et pas un compte
///
/// `schedulable_cpus()` dit combien de coeurs sont en ligne. Il ne dit pas
/// combien en recoivent une interruption de quantum, et la difference n'est
/// pas theorique : sur la machine de reference, seize coeurs etaient en ligne
/// et un seul battait, parce que le seul timer implemente -- TSC-deadline --
/// est une fonctionnalite Intel absente d'un Ryzen.
///
/// Un coeur qui ne recoit rien ne preempte rien : il ne peut executer que ce
/// qu'il prend volontairement, et une tache qui s'y endort ne se reveille pas.
/// Le compter comme disponible est un mensonge que rien ne contredit.
///
/// La mesure prend deux releves separes par `fenetre_ms` et rend, pour chaque
/// coeur, le nombre d'interruptions de quantum recues entre les deux.
pub fn mesure_battement_par_coeur(fenetre_ms: u64) -> (usize, usize) {
    mesure_battement(fenetre_ms, || {})
}

fn mesure_battement(fenetre_ms: u64, mut laisse_tourner: impl FnMut()) -> (usize, usize) {
    let coeurs = schedulable_cpus().min(MAX_CPUS);
    let mut avant = [0u64; MAX_CPUS];
    for cpu in 0..coeurs {
        avant[cpu] = crate::kernel::task::quantums_recus(cpu);
    }
    let echeance = crate::kernel::timer::monotonic_ns()
        .saturating_add(fenetre_ms.saturating_mul(1_000_000));
    // Une attente bornee et non un sommeil : la mesure doit valoir depuis
    // n'importe quel contexte, y compris l'amorcage ou aucune tache n'existe.
    crate::kernel::timer::attente_bornee(fenetre_ms.saturating_add(50), || {
        if crate::kernel::timer::monotonic_ns() >= echeance {
            return true;
        }
        laisse_tourner();
        false
    });
    let mut battants = 0usize;
    for cpu in 0..coeurs {
        let delta = crate::kernel::task::quantums_recus(cpu).saturating_sub(avant[cpu]);
        crate::serial_println!(
            "BOUCHAUD_SMP_BATTEMENT cpu={} quantums={} fenetre_ms={} bat={}",
            cpu, delta, fenetre_ms, (delta > 0) as u8,
        );
        if delta > 0 {
            battants += 1;
        }
    }
    crate::serial_println!(
        "BOUCHAUD_SMP_BATTEMENT_BILAN battants={} en_ligne={} mode={}",
        battants, coeurs, mode_timer_local(),
    );
    (battants, coeurs)
}

// ---------------------------------------------------------------------------
// BOUCHAUD_REVEIL_PRECIS_V1 (P13+) -- reveil a l'echeance exacte au repos
// ---------------------------------------------------------------------------

/// Ce que le minuteur local porte (TSC), par coeur.
static ARME_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(u64::MAX) }; MAX_CPUS];
static ETAT_DEADLINE: [core::sync::atomic::AtomicU8; MAX_CPUS] =
    [const { core::sync::atomic::AtomicU8::new(0) }; MAX_CPUS];

/// Unique ecriture du MSR one-shot. Tous les appelants sont sur le CPU
/// proprietaire, IF=0 ; aucun autre CPU ni NMI ne programme ce timer.
/// L'etat n'est publie arme qu'APRES l'ecriture effective. Une IRQ en attente
/// n'invalide pas une nouvelle cible future : sa consommation est observee
/// conservativement par le TSC, jamais deduite du vecteur partage.
fn programme_deadline(cpu: usize, cible: u64, motif: crate::kernel::reveil_precis::EtatDeadline) {
    use crate::kernel::reveil_precis::{EtatDeadline, doit_programmer};
    debug_assert!(!::x86_64::instructions::interrupts::are_enabled());
    debug_assert!(motif.arme() && cible != 0);
    let maintenant = crate::arch::x86_64::cpu::rdtsc();
    let etat = EtatDeadline::depuis(ETAT_DEADLINE[cpu].load(Ordering::Relaxed));
    if doit_programmer(etat, ARME_TSC[cpu].load(Ordering::Relaxed), cible, maintenant) {
        unsafe { usermode::write_msr(IA32_TSC_DEADLINE, cible); }
    }
    ARME_TSC[cpu].store(cible, Ordering::Relaxed);
    ETAT_DEADLINE[cpu].store(motif as u8, Ordering::Relaxed);
}
/// Le minuteur porte une echeance de SOMMEIL (et non le quantum).
static ARME_PRECIS: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
/// Ce coeur est entre la lecture de la politique et la fin de son armement
/// (BOUCHAUD_BASCULE_REVEIL_SYNCHRONE_V1).
static EN_ARMEMENT: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
/// La politique (`reveil-precis on|off`). ACTIVE par defaut depuis l'A/B KVM
/// CONVAINCANT de b6c99032 (run 38732049308, job ordonnanceur-ab, SMP1, 4/4
/// tours : retard au repos p50 461 -> 39 us, p95 943,5 -> 852, p99 1 007,5 ->
/// 1 016,5, interactif p95 29,5 -> 28,5 ; 8 239 a 8 672 armements par passe
/// `on`, 0 sous `off`). La CI rejoue l'A/B a chaque campagne ; un KVM
/// NON_CONVAINCANT la rend a `off`. Le domaine prouve est le TSC-deadline
/// SOUS HYPERVISEUR : le mode periodique et le materiel nu restent des
/// experiences a part, chacune OFF (voir les deux statiques qui suivent).
static REVEIL_PRECIS: AtomicBool = AtomicBool::new(true);
/// Le mode PERIODIQUE (QEMU TCG, compte LAPIC raccourci) est une experience
/// distincte : son A/B local a echoue a ses criteres (3929746a, p99 au repos)
/// ; il n'arme rien sans `reveil-precis periodique on`, meme si la politique
/// generale est active. Le mode TSC-deadline n'en depend pas.
static REVEIL_PRECIS_PERIODIQUE: AtomicBool = AtomicBool::new(false);
/// Le TSC-deadline sur MATERIEL NU n'a aucune preuve (PHYSICAL_PENDING) : il
/// n'arme rien sans `reveil-precis materiel on`, meme politique active.
static REVEIL_PRECIS_MATERIEL: AtomicBool = AtomicBool::new(false);
/// CPUID.1:ECX[31], lu une fois a l'armement du minuteur local : un CPUID
/// dans la boucle d'inactivite couterait une sortie de VM par `hlt`.
static SOUS_HYPERVISEUR: AtomicBool = AtomicBool::new(false);
static REVEILS_PRECIS_ARMES: AtomicU64 = AtomicU64::new(0);
static REVEILS_PRECIS_RETIRES: AtomicU64 = AtomicU64::new(0);

// DIAGNOSTIC de la queue au repos (compteurs publies par `reveil-precis`,
// differences par bras dans l'A/B ; aucun effet sur la politique). Run
// 39387288347 (KVM) : 0 a 6 tirs avant la cible sur 300 000, la queue venait
// des echeances dues non armees (BOUCHAUD_REVEIL_DU_V1) et des reveils
// inter-coeurs sans IPI (BOUCHAUD_REVEIL_TACHE_INSTALLEE_V1).
/// Entrees du vecteur local pendant un armement precis : a la cible ou apres
/// (cause materielle indeterminee), et avant elle (IPI ou ancienne IRQ).
/// Ce compteur temporel ne prouve pas une expiration materielle distincte.
static TIRS_PRECIS: AtomicU64 = AtomicU64::new(0);
static IPI_PENDANT_ARME: AtomicU64 = AtomicU64::new(0);
/// Armements faits sur l'echeance de la tache installee alors que la borne
/// globale etait indisponible (balayage d'un autre coeur).
static BORNES_PROPRES: AtomicU64 = AtomicU64::new(0);
/// Echeances DUES au moment d'armer, armees a `maintenant + MARGE_NS`
/// (BOUCHAUD_REVEIL_DU_V1 ; avant : refusees, servies au tic suivant).
static ARMES_DUS: AtomicU64 = AtomicU64::new(0);
/// Refus d'armement, par motif (`reveil_precis::Refus`).
static REFUS_QUANTUM_AVANT: AtomicU64 = AtomicU64::new(0);
static REFUS_SANS_BORNE: AtomicU64 = AtomicU64::new(0);
static REFUS_AUTRES: AtomicU64 = AtomicU64::new(0);

/// A l'entree du gestionnaire du vecteur local, AVANT tout rearmement :
/// classe l'interruption si une echeance precise etait armee, par le seul TSC
/// d'entree. (La premiere version relisait `IA32_TSC_DEADLINE` pour separer
/// un tir d'un IPI : une sortie de VM de plus sur CHAQUE reveil precis, sur
/// le chemin meme qu'elle mesurait -- run 39387288347, repos p50 54-55 us
/// contre 39 us avant l'instrument. Les tirs avant la cible y etaient de 0 a
/// 6 sur 300 000 : une entree avant la cible est desormais comptee comme un
/// entree precoce, sans relecture ni preuve de sa cause.)
pub fn note_entree_vecteur_local(entree_tsc: u64) {
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) != MODE_TSC_DEADLINE {
        return;
    }
    let cpu = cpu_index();
    if cpu >= MAX_CPUS { return; }
    // Observation temporelle conservative, pas une identification timer/IPI.
    let etat = crate::kernel::reveil_precis::EtatDeadline::depuis(ETAT_DEADLINE[cpu].load(Ordering::Relaxed));
    let observe = crate::kernel::reveil_precis::observe_deadline(etat,
        ARME_TSC[cpu].load(Ordering::Relaxed), entree_tsc);
    ETAT_DEADLINE[cpu].store(observe as u8, Ordering::Relaxed);
    if !ARME_PRECIS[cpu].load(Ordering::Relaxed) {
        return;
    }
    if entree_tsc >= ARME_TSC[cpu].load(Ordering::Relaxed) {
        TIRS_PRECIS.fetch_add(1, Ordering::Relaxed);
    } else {
        IPI_PENDANT_ARME.fetch_add(1, Ordering::Relaxed);
    }
}

/// `(tirs, bornes propres, 0, entrees avant la cible (IPI), armes dus,
/// refus quantum avant, refus sans borne, refus autres)`.
pub fn diagnostic_reveil_precis() -> [u64; 8] {
    [
        TIRS_PRECIS.load(Ordering::Relaxed),
        BORNES_PROPRES.load(Ordering::Relaxed),
        0,
        IPI_PENDANT_ARME.load(Ordering::Relaxed),
        ARMES_DUS.load(Ordering::Relaxed),
        REFUS_QUANTUM_AVANT.load(Ordering::Relaxed),
        REFUS_SANS_BORNE.load(Ordering::Relaxed),
        REFUS_AUTRES.load(Ordering::Relaxed),
    ]
}

/// Relevé ponctuel du CPU de la commande, hors de la sonde chronométrée.
/// Le mode logiciel ne suffit pas à prouver les bits LVT effectivement lus.
pub fn diagnostic_timer_local() -> (usize, u32, u64, u64, u64) {
    ::x86_64::instructions::interrupts::without_interrupts(|| {
        let cpu = cpu_index();
        let (lvt, deadline) = unsafe {
            let (x2, lapic) = local_apic();
            let lvt = if x2 { usermode::read_msr(X2APIC_LVT_TIMER) as u32 }
                else { lapic_read(lapic, LAPIC_LVT_TIMER) };
            let deadline = if tsc_deadline_supported() {
                usermode::read_msr(IA32_TSC_DEADLINE)
            } else { 0 };
            (lvt, deadline)
        };
        (cpu, lvt, deadline, ARME_TSC[cpu].load(Ordering::Relaxed),
            QUANTUM_TSC[cpu].load(Ordering::Relaxed))
    })
}

/// Juste avant `hlt`, interruptions coupees : arme le minuteur local sur la
/// plus proche echeance de sommeil si elle precede le quantum.
pub fn arme_reveil_precis_avant_hlt() {
    if !LOCAL_SCHED_TIMER.load(Ordering::Acquire) {
        return;
    }
    let cpu = cpu_index();
    if cpu >= MAX_CPUS {
        return;
    }
    // BOUCHAUD_BASCULE_REVEIL_SYNCHRONE_V1 : le drapeau est pose AVANT de lire
    // la politique ; `veut_reveil_precis` change la politique PUIS attend les
    // drapeaux. Motif croise : un armement decide sous l'ancienne politique
    // est termine quand la bascule rend la main.
    EN_ARMEMENT[cpu].store(true, Ordering::SeqCst);
    releve_minuteur_perime(cpu);
    arme_reveil_precis_sous_drapeau(cpu);
    EN_ARMEMENT[cpu].store(false, Ordering::Release);
}

/// P13_MINUTEUR_PERIME_V1 (C23) : un minuteur dont l'echeance armee est
/// depassee d'un quantum sans entree du vecteur a perdu son tir ; rien ne le
/// reprogrammerait plus (le quantum ne se rearme qu'au vecteur, le reveil
/// precis se jugeait contre cette echeance morte). Le quantum est rearme a
/// l'entree d'idle, politique de reveil precis active ou non.
#[cfg(not(feature = "banc-minuteur-historique"))]
fn releve_minuteur_perime(cpu: usize) {
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) != MODE_TSC_DEADLINE {
        return;
    }
    let etat = crate::kernel::reveil_precis::EtatDeadline::depuis(ETAT_DEADLINE[cpu].load(Ordering::Relaxed));
    let quantum = crate::kernel::timer::cycles_par_ms().saturating_mul(SCHED_QUANTUM_TICKS);
    if crate::kernel::reveil_precis::minuteur_perime(etat, ARME_TSC[cpu].load(Ordering::Relaxed),
        crate::arch::x86_64::cpu::rdtsc(), quantum)
    {
        MINUTEURS_PERIMES.fetch_add(1, Ordering::Relaxed);
        arm_local_scheduler_timer();
    }
}

/// BANC TEMOIN (option `banc-minuteur-historique`) : le minuteur mort n'est
/// jamais releve -- le comportement de `2d850401`.
#[cfg(feature = "banc-minuteur-historique")]
fn releve_minuteur_perime(_cpu: usize) {}

/// La borne a laquelle comparer une nouvelle cible (P13_MINUTEUR_PERIME_V1).
#[cfg(not(feature = "banc-minuteur-historique"))]
fn porte(arme_tsc: u64, tsc_maintenant: u64) -> u64 {
    crate::kernel::reveil_precis::porte_vivante(arme_tsc, tsc_maintenant)
}

/// BANC TEMOIN : l'echeance programmee, meme passee (comportement d'avant).
#[cfg(feature = "banc-minuteur-historique")]
fn porte(arme_tsc: u64, _tsc_maintenant: u64) -> u64 {
    arme_tsc
}

/// Minuteurs morts releves a l'entree d'idle (P13_MINUTEUR_PERIME_V1).
static MINUTEURS_PERIMES: AtomicU64 = AtomicU64::new(0);

pub fn minuteurs_perimes() -> u64 {
    MINUTEURS_PERIMES.load(Ordering::Relaxed)
}

/// BANC P13_MINUTEUR_PERIME_V1 (option `banc-minuteur-perdu`, jamais dans la
/// livree : seule autre ecriture du MSR) : met CE coeur dans l'etat releve par la
/// confirmation 40812095472 -- le MSR ne porte plus rien (ecrit a 0), l'etat
/// logiciel croit une echeance interactive armee juste avant la fin du
/// quantum. Rend la cible injectee, `None` hors TSC-deadline.
#[cfg(feature = "banc-minuteur-perdu")]
pub fn banc_perd_tir() -> Option<u64> {
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) != MODE_TSC_DEADLINE {
        return None;
    }
    ::x86_64::instructions::interrupts::without_interrupts(|| {
        let cpu = cpu_index();
        if cpu >= MAX_CPUS {
            return None;
        }
        let maintenant = crate::arch::x86_64::cpu::rdtsc();
        unsafe { usermode::write_msr(IA32_TSC_DEADLINE, 0); }
        let cible = maintenant.saturating_add(1);
        ARME_TSC[cpu].store(cible, Ordering::Relaxed);
        QUANTUM_TSC[cpu].store(cible.saturating_add(1), Ordering::Relaxed);
        ETAT_DEADLINE[cpu].store(crate::kernel::reveil_precis::EtatDeadline::Interactif as u8, Ordering::Relaxed);
        ARME_PRECIS[cpu].store(false, Ordering::Relaxed);
        ARME_OCCUPE[cpu].store(true, Ordering::Relaxed);
        Some(cible)
    })
}

fn arme_reveil_precis_sous_drapeau(cpu: usize) {
    if !REVEIL_PRECIS.load(Ordering::SeqCst) {
        return;
    }
    // Borne des sommeils attachés à ce CPU, puis échéance de sa tâche
    // installée : cette dernière reste disponible pendant un scan distant.
    let globale = crate::kernel::task::prochaine_echeance_du_coeur(cpu);
    let propre = crate::kernel::task::echeance_tache_installee();
    let borne = crate::kernel::reveil_precis::borne_du_coeur(globale, propre);
    if propre != 0 && (globale == crate::kernel::reveil_precis::JAMAIS || globale == 0) {
        BORNES_PROPRES.fetch_add(1, Ordering::Relaxed);
    }
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) == MODE_LAPIC_PERIODIQUE {
        if !REVEIL_PRECIS_PERIODIQUE.load(Ordering::Relaxed) {
            return;
        }
        // Mode periodique (QEMU TCG) : un compte initial plus court, qui
        // redemarre le minuteur ; le quantum est restaure a son declenchement
        // (`arm_local_scheduler_timer`) ou au retour de `hlt`.
        if ARME_PRECIS[cpu].load(Ordering::Relaxed)
            && PRECIS_NS[cpu].load(Ordering::Relaxed) == borne { return; }
        let quantum = LAPIC_COMPTE_QUANTUM.load(Ordering::Acquire);
        let now = crate::kernel::timer::monotonic_ns();
        unsafe {
            let (x2, lapic) = local_apic();
            let restant = timer_local_courant(x2, lapic);
            let compte = crate::kernel::reveil_precis::decide_compte(
                true,
                borne,
                now,
                restant,
                u64::from(quantum) / SCHED_QUANTUM_TICKS,
            );
            if let Some(c) = compte {
                if !PERIODIQUE_COURT[cpu].load(Ordering::Relaxed) {
                    let ns = (u64::from(restant) * SCHED_QUANTUM_TICKS * 1_000_000)
                        .div_ceil(u64::from(quantum));
                    QUANTUM_NS[cpu].store(now.saturating_add(ns), Ordering::Relaxed);
                    timer_local_ecrit(x2, lapic, X2APIC_LVT_TIMER, LAPIC_LVT_TIMER,
                        RESCHEDULE_VECTOR as u32);
                    PERIODIQUE_COURT[cpu].store(true, Ordering::Relaxed);
                }
                PRECIS_NS[cpu].store(borne, Ordering::Relaxed);
                timer_local_ecrit(x2, lapic, X2APIC_TIMER_INITIAL, LAPIC_TIMER_INITIAL, c);
                ARME_PRECIS[cpu].store(true, Ordering::Relaxed);
                REVEILS_PRECIS_ARMES.fetch_add(1, Ordering::Relaxed);
            }
        }
        return;
    }
    if MODE_TIMER_LOCAL.load(Ordering::Acquire) != MODE_TSC_DEADLINE {
        return;
    }
    if !SOUS_HYPERVISEUR.load(Ordering::Relaxed) && !REVEIL_PRECIS_MATERIEL.load(Ordering::Relaxed) {
        return;
    }
    let maintenant = crate::kernel::timer::monotonic_ns();
    let decision = crate::kernel::reveil_precis::decide_motif(
        REVEIL_PRECIS.load(Ordering::Relaxed),
        borne,
        maintenant,
        crate::arch::x86_64::cpu::rdtsc(),
        // P13_MINUTEUR_PERIME_V1 : une echeance passee ne porte plus rien.
        porte(ARME_TSC[cpu].load(Ordering::Relaxed), crate::arch::x86_64::cpu::rdtsc()),
        crate::kernel::timer::tsc_pour_ns(borne),
        crate::kernel::timer::tsc_pour_ns(maintenant.saturating_add(crate::kernel::reveil_precis::MARGE_NS)),
    );
    {
        use crate::kernel::reveil_precis::Refus;
        match decision {
            Ok(a) if a.due => { ARMES_DUS.fetch_add(1, Ordering::Relaxed); }
            Err(Refus::QuantumAvant) => { REFUS_QUANTUM_AVANT.fetch_add(1, Ordering::Relaxed); }
            Err(Refus::SansBorne) => { REFUS_SANS_BORNE.fetch_add(1, Ordering::Relaxed); }
            Err(Refus::Politique) | Ok(_) => {}
            Err(_) => { REFUS_AUTRES.fetch_add(1, Ordering::Relaxed); }
        }
    }
    if let Ok(armement) = decision {
        let tsc = armement.tsc;
        programme_deadline(cpu, tsc, crate::kernel::reveil_precis::EtatDeadline::Idle);
        ARME_PRECIS[cpu].store(true, Ordering::Relaxed);
        ARME_OCCUPE[cpu].store(false, Ordering::Relaxed);
        REVEILS_PRECIS_ARMES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Au retour de `hlt` : un armement precis encore en place (le coeur a ete
/// reveille par autre chose) est retire -- le quantum est rearme. Le minuteur
/// ne tombera jamais sur une tache en cours pour une echeance qui n'est pas
/// la sienne.
pub fn retire_reveil_precis_apres_hlt() {
    ::x86_64::instructions::interrupts::without_interrupts(|| {
        let cpu = cpu_index();
        if cpu < MAX_CPUS && ARME_PRECIS[cpu].load(Ordering::Relaxed) {
            // Une IRQ de peripherique peut terminer hlt avant le one-shot.
            // Le retour a l'ordonnanceur retire la propriete "idle", mais
            // garde le compte qui sert aussi le prochain dormeur interactif.
            // Aucun nouveau quantum et aucune reprogrammation du LAPIC.
            if MODE_TIMER_LOCAL.load(Ordering::Acquire) == MODE_LAPIC_PERIODIQUE
                && REVEIL_PRECIS.load(Ordering::Relaxed) && REVEIL_PRECIS_PERIODIQUE.load(Ordering::Relaxed)
                && PERIODIQUE_COURT[cpu].load(Ordering::Relaxed) {
                let now = crate::kernel::timer::monotonic_ns();
                let borne = crate::kernel::task::borne_interactive_a_jour(cpu, now);
                if crate::kernel::reveil_precis::conserve_compte_interactif(
                    PRECIS_NS[cpu].load(Ordering::Relaxed), borne, now) {
                    ARME_PRECIS[cpu].store(false, Ordering::Relaxed);
                    ARME_OCCUPE[cpu].store(true, Ordering::Relaxed);
                    return;
                }
            }
            REVEILS_PRECIS_RETIRES.fetch_add(1, Ordering::Relaxed);
            rearme_reste_du_quantum();
        }
    });
}

/// La politique du reveil precis ; rend l'etat precedent.
///
/// BOUCHAUD_BASCULE_REVEIL_SYNCHRONE_V1 : rend la main quand aucun coeur ne
/// termine plus un armement decide sous l'ancienne politique. Sans cette
/// attente, un coeur dont l'ecriture du MSR (une sortie de VM) chevauchait la
/// bascule comptait un armement dans le bras `off` de l'A/B (run 39387289004,
/// KVM SMP4 : « 1 armement precis sous off »). Borne : 50 ms (un processeur
/// virtuel retire par l'hote ne fige pas le shell).
pub fn veut_reveil_precis(oui: bool) -> bool {
    let avant = REVEIL_PRECIS.swap(oui, Ordering::SeqCst);
    let echeance = crate::kernel::timer::monotonic_ns().saturating_add(50_000_000);
    for drapeau in EN_ARMEMENT.iter() {
        while drapeau.load(Ordering::SeqCst) && crate::kernel::timer::monotonic_ns() < echeance {
            core::hint::spin_loop();
        }
    }
    avant
}

/// Le mode periodique du reveil precis (`reveil-precis periodique on|off`).
/// Rend l'etat precedent.
pub fn veut_reveil_precis_periodique(oui: bool) -> bool {
    REVEIL_PRECIS_PERIODIQUE.swap(oui, Ordering::Relaxed)
}

/// Le mode periodique est-il autorise ?
pub fn reveil_precis_periodique() -> bool {
    REVEIL_PRECIS_PERIODIQUE.load(Ordering::Relaxed)
}

/// Le TSC-deadline sur materiel nu (`reveil-precis materiel on|off`). Rend
/// l'etat precedent.
pub fn veut_reveil_precis_materiel(oui: bool) -> bool {
    REVEIL_PRECIS_MATERIEL.swap(oui, Ordering::Relaxed)
}

/// `(materiel nu autorise, sous hyperviseur)`.
pub fn reveil_precis_domaine() -> (bool, bool) {
    (REVEIL_PRECIS_MATERIEL.load(Ordering::Relaxed), SOUS_HYPERVISEUR.load(Ordering::Relaxed))
}

/// `(voulu, mode du minuteur local, armes, retires avant d'avoir servi)`.
pub fn compteurs_reveil_precis() -> (bool, &'static str, u64, u64) {
    (
        REVEIL_PRECIS.load(Ordering::Relaxed),
        mode_timer_local(),
        REVEILS_PRECIS_ARMES.load(Ordering::Relaxed),
        REVEILS_PRECIS_RETIRES.load(Ordering::Relaxed),
    )
}

pub fn local_scheduler_timer_enabled() -> bool {
    LOCAL_SCHED_TIMER.load(Ordering::Acquire)
}

/// Un shootdown publie, dont les acquittements restent a attendre
/// ([`attend_shootdown`]). Tant qu'il existe, son emetteur ne quitte pas le
/// coeur (`shootdown_en_vol_local`).
#[must_use]
pub(crate) struct Emission {
    coeur: usize,
    sequence: u64,
    targets: u64,
}

/// Demande aux autres CPU d'invalider les traductions appartenant a `pml4`.
///
/// INTERRUPTIONS MASQUEES (BOUCHAUD_SHOOTDOWN_SANS_FENETRE_V1) : le coeur lu
/// ici est exclu des cibles et designe le creneau ; une commutation entre cette
/// lecture et la publication fausserait les deux.
///
/// Les CPU vises sont ceux du masque `active_cpus`, lu APRES les ecritures de
/// PTE et une barriere complete (`AddressSpace::invalidation`) ; un CPU qui
/// active l'espace pose son bit par un RMW verrouille AVANT d'ecrire CR3. Un
/// CPU absent du masque a donc soit quitte l'espace (CR3 recharge, TLB vide,
/// sans PCID), soit l'active apres les PTE neuves. Seuls les vises servent le
/// creneau (`sert_shootdowns` ignore les autres) : l'IPI ne va qu'a eux
/// (`envoie_shootdown`, BOUCHAUD_SHOOTDOWN_CIBLE_V1).
pub(crate) fn publie_shootdown(
    pml4: u64,
    active_cpus: u64,
    start: u64,
    len: u64,
    attend_sortie_cr3: bool,
) -> Option<Emission> {
    debug_assert!(!x86_64::instructions::interrupts::are_enabled());
    let current = cpu_index();
    let online = ONLINE_MASK.load(Ordering::Acquire) as u64;
    let self_bit = if current < 64 { 1u64 << current } else { 0 };
    let targets = active_cpus & online & !self_bit;
    if targets == 0 {
        return None;
    }

    let slot = &TLB_SLOTS[current];
    debug_assert_eq!(slot.sequence.load(Ordering::Acquire), 0);
    let mut sequence = TLB_NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    if sequence == 0 {
        sequence = TLB_NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    }
    slot.pml4.store(pml4, Ordering::Relaxed);
    slot.start.store(start, Ordering::Relaxed);
    slot.len.store(len, Ordering::Relaxed);
    slot.acknowledgements.store(0, Ordering::Relaxed);
    slot.attend_sortie_cr3.store(attend_sortie_cr3, Ordering::Relaxed);
    // Les cibles EN DERNIER des champs : un gestionnaire qui tenait encore la
    // generation precedente ne peut se reconnaitre vise qu'en voyant deja tous
    // les autres champs de celle-ci (dont `attend_sortie_cr3`).
    slot.targets.store(targets, Ordering::Release);
    // Publication release: le handler qui observe la generation voit tous les
    // champs precedents. La slot n'est rendue libre qu'apres tous les ACK.
    slot.sequence.store(sequence, Ordering::Release);
    TLB_SHOOTDOWN_COUNT.fetch_add(1, Ordering::Relaxed);

    unsafe { envoie_shootdown(targets, online & !self_bit) };
    Some(Emission { coeur: current, sequence, targets })
}

pub(crate) fn barriere_cr3(pml4: u64) {
    let emission = x86_64::instructions::interrupts::without_interrupts(|| {
        assert_ne!(vmm::current_pml4(), pml4, "barriere CR3 sur l'espace local");
        publie_shootdown(pml4, u64::MAX, 0, 0, true)
    });
    if let Some(emission) = emission {
        attend_shootdown(emission);
    }
}

/// Attend que toutes les cibles d'`emission` aient acquitte, puis rend le
/// creneau.
pub(crate) fn attend_shootdown(emission: Emission) {
    let Emission { coeur: current, sequence, targets } = emission;
    let slot = &TLB_SLOTS[current];
    // BOUCHAUD_C1_SHOOTDOWN_REEMISSION_V1
    //
    // L'attente etait un `spin_loop` NU : une diffusion envoyee une fois, puis
    // une boucle sans borne, sans reemission et sans trace. Elle suppose que
    // l'IPI arrive toujours. Le blocage mm-ng6 a montre que non :
    //
    //     cpu=0 tlb_cibles=0x2 tlb_acks=0x0 idle=false   <- attend le CPU 1
    //     cpu=1                             idle=true    <- en hlt, muet
    //
    // 285 secondes dans le meme `munmap`, sans gros verrou, sans faute de page,
    // sans un seul message. Un IPI perdu -- un CPU dans sa fenetre `cli`
    // d'endormissement, ou deux IPI de meme vecteur fusionnes par l'APIC --
    // suffisait a figer la machine pour toujours.
    //
    // Reemettre est SUR : le gestionnaire ignore un creneau qu'il a deja
    // acquitte, donc un IPI de trop ne coute qu'une interruption. Ne pas
    // reemettre, lui, coute la machine. On vise precisement les manquants
    // plutot que de rediffuser a tous, pour ne pas reveiller ceux qui ont
    // deja repondu.
    //
    // Il n'existe aucun chemin de continuation apres une absence persistante
    // d'ACK : cela accepterait une traduction perimee. La borne ci-dessous est
    // donc FAIL-CLOSED (panic explicite), pas un abandon du shootdown.
    let debut_attente = crate::kernel::timer::monotonic_ns();
    let mut prochaine_relance = debut_attente.saturating_add(RELANCE_SHOOTDOWN_NS);
    let echeance = debut_attente.saturating_add(ECHEC_SHOOTDOWN_NS);
    let mut relance_comptee = false;
    let irq_masquees = !x86_64::instructions::interrupts::are_enabled();
    loop {
        // Un emetteur a IF=0 peut etre la cible d'un autre emetteur.
        if irq_masquees {
            sert_shootdowns(current);
        }
        let acquittements = slot.acknowledgements.load(Ordering::Acquire);
        if acquittements & targets == targets {
            break;
        }
        let maintenant = crate::kernel::timer::monotonic_ns();
        if maintenant >= echeance {
            let manquants = targets & !acquittements;
            TLB_ECHECS.fetch_add(1, Ordering::Relaxed);
            crate::serial_println_brut!(
                "[TLB-SHOOTDOWN-ECHEC] cpu={} sequence={} cibles={:#x} acks={:#x} manquants={:#x} attente_ns={}",
                current,
                sequence,
                targets,
                acquittements,
                manquants,
                maintenant.saturating_sub(debut_attente),
            );
            panic!("TLB shootdown: acquittement manquant, arret fail-closed");
        }
        if maintenant >= prochaine_relance {
            let manquants = targets & !acquittements;
            if !relance_comptee {
                TLB_RELANCES.fetch_add(1, Ordering::Relaxed);
                relance_comptee = true;
            }
            for cpu in 0..MAX_CPUS.min(64) {
                if manquants & (1u64 << cpu) != 0 {
                    TLB_IPI_REEMIS.fetch_add(1, Ordering::Relaxed);
                    renvoie_shootdown(cpu);
                }
            }
            prochaine_relance = maintenant.saturating_add(RELANCE_SHOOTDOWN_NS);
        }
        spin_loop();
    }
    slot.sequence.store(0, Ordering::Release);
}

/// Handler minimal appele directement depuis l'IDT, sans BKL.
pub fn handle_tlb_shootdown() {
    sert_shootdowns(cpu_index());
    eoi_local();
}

/// BOUCHAUD_TLB_POINT_DE_SERVICE_V1
///
/// Sert, SANS attendre l'IPI, les shootdowns qui visent ce CPU. Appele par
/// une section qui tourne interruptions masquees assez longtemps pour que
/// l'emetteur, qui attend l'acquittement, atteigne sa borne fail-closed.
///
/// Le cas qui l'impose : le releve complet de l'ordonnanceur s'imprime
/// depuis l'IRQ du minuteur du BSP. Sa duree est celle du port serie --
/// 87 us par octet sur un COM1 reel a 115200 bauds, un releve de 23 Ko
/// passe donc les deux secondes -- et pendant ce temps le coeur 0 n'acquitte
/// rien. Observe en endurance SMP4 : `[TLB-SHOOTDOWN-ECHEC] manquants=0x1`
/// sur trois emetteurs, coeur 0 dans `uart16550::write_lot`, arret.
///
/// Sur : le traitement est celui du gestionnaire, sans verrou, idempotent
/// (un creneau deja acquitte est saute) ; l'IPI qui arrivera au retour
/// d'interruption ne trouvera rien et ne coutera qu'un EOI. Pas d'EOI ici :
/// aucun IPI n'est en service. Cout nul hors shootdown : un balayage des
/// creneaux, sans `cpu_index()` si aucun n'est publie (utilisable avant la
/// mise en place du GS).
pub fn sert_shootdowns_en_attente() -> usize {
    if !TLB_SLOTS.iter().any(|slot| slot.sequence.load(Ordering::Acquire) != 0) {
        return 0;
    }
    sert_shootdowns(cpu_index())
}

fn sert_shootdowns(cpu: usize) -> usize {
    let mut barrieres = 0;
    let bit = if cpu < 64 { 1u64 << cpu } else { 0 };

    if bit != 0 {
        for slot in TLB_SLOTS.iter() {
            let sequence = slot.sequence.load(Ordering::Acquire);
            if sequence == 0 || slot.targets.load(Ordering::Acquire) & bit == 0 {
                continue;
            }
            if slot.acknowledgements.load(Ordering::Relaxed) & bit != 0 {
                continue;
            }

            let pml4 = slot.pml4.load(Ordering::Relaxed);
            let attend_sortie_cr3 = slot.attend_sortie_cr3.load(Ordering::Relaxed);
            if vmm::current_pml4() == pml4 {
                // Un point de service a IF=0 peut encore voir le CR3 sortant.
                // Un flush sur ce CR3 ne vaut pas une sortie de cet espace.
                if attend_sortie_cr3 {
                    continue;
                }
                // BOUCHAUD_TLB_FAUTE_INJECTEE_V1 : temoin negatif de
                // `tools/ci/run_fork_concurrent.sh`, jamais livre. Un
                // shootdown sur seize est acquitte SANS vider le TLB : la sonde
                // doit alors voir des ecritures perdues ou des vues divergentes.
                #[cfg(feature = "banc-tlb-faute")]
                let saute = {
                    static N: AtomicU64 = AtomicU64::new(0);
                    N.fetch_add(1, Ordering::Relaxed) % 16 == 0
                };
                #[cfg(not(feature = "banc-tlb-faute"))]
                let saute = false;
                if !saute {
                    vmm::flush_local_range(
                        slot.start.load(Ordering::Relaxed),
                        slot.len.load(Ordering::Relaxed),
                    );
                }

                if let Some(id) = cpu_local::CpuId::from_index(cpu) {
                    cpu_local::local(id).note_tlb_shootdown();
                }
            }
            // AcqRel ordonne l'invalidation avant l'ACK observe par l'emetteur.
            let precedents = slot.acknowledgements.fetch_or(bit, Ordering::AcqRel);
            if attend_sortie_cr3 && precedents & bit == 0 {
                barrieres += 1;
            }
        }
    }
    barrieres
}

/// L'etat du creneau de shootdown d'un CPU : (sequence, cibles, acquittements).
///
/// L'attente d'acquittement de `attend_shootdown` est un `spin_loop` SANS
/// borne : si un seul CPU cible n'acquitte jamais, l'emetteur y reste pour
/// toujours. C'est ce que montre le blocage mm-ng6 -- `munmap` immobile
/// pendant 285 secondes, sans faute de page et sans gros verrou. Ces trois
/// nombres disent QUEL CPU manque a l'appel.
/// BOUCHAUD_PREEMPTION_NOYAU_SURE_V1 : ce coeur attend-il les acquittements
/// d'un shootdown qu'il a emis ? Un seul emplacement par coeur : le fil qui
/// l'attend ne doit pas quitter le coeur avant de l'avoir rendu.
pub fn shootdown_en_vol_local() -> bool {
    let cpu = cpu_index();
    cpu < MAX_CPUS && TLB_SLOTS[cpu].sequence.load(Ordering::Acquire) != 0
}

pub fn tlb_slot_etat(cpu: usize) -> (u64, u64, u64) {
    if cpu >= MAX_CPUS {
        return (0, 0, 0);
    }
    let slot = &TLB_SLOTS[cpu];
    (
        slot.sequence.load(Ordering::Relaxed),
        slot.targets.load(Ordering::Relaxed),
        slot.acknowledgements.load(Ordering::Relaxed),
    )
}

pub fn tlb_shootdown_count() -> u64 {
    TLB_SHOOTDOWN_COUNT.load(Ordering::Relaxed)
}

/// Active l'entree effective des AP dans la runqueue. Appele par le BSP une fois
/// les sous-systemes noyau initialises, afin qu'un AP ne touche pas l'allocateur
/// pendant le boot mono-CPU.
pub fn enable_scheduler() {
    if init_local_scheduler_timer() {
        LOCAL_SCHED_TIMER.store(true, Ordering::Release);
    }
    SCHEDULER_ENABLED.store(true, Ordering::Release);
    // LE COUP DE POUCE EST TOUJOURS NECESSAIRE, MEME AVEC UN TIMER LOCAL.
    //
    // Il ne l'etait qu'en l'absence de timer local, et c'etait un verrou
    // d'amorcage que rien ne signalait.
    //
    // Un AP attend `SCHEDULER_ENABLED` en `hlt` -- il ne scrute pas, il dort.
    // Il n'arme SON timer local qu'apres etre sorti de cette attente. Tant
    // qu'aucune interruption ne le reveille, il ne sort pas ; et sans etre
    // sorti, il n'a pas de timer pour se reveiller. Le timer local ne peut
    // donc pas s'amorcer tout seul.
    //
    // La mesure le montrait sans ambiguite : quarante-neuf quantums sur le
    // coeur zero en deux cents millisecondes, zero sur les trois autres, avec
    // un timer pourtant declare actif.
    //
    // Un seul reveil suffit : ensuite chaque coeur bat de lui-meme.
    broadcast_reschedule();
    crate::serial_println!(
        "BOUCHAUD_SMP_TIMER_LOCAL mode={} lapic_hz={} compte={} coeurs={}",
        mode_timer_local(),
        lapic_hz(),
        LAPIC_COMPTE_QUANTUM.load(Ordering::Acquire),
        schedulable_cpus(),
    );
    dmesg::log_fmt(format_args!(
        "SMP_NG2_SCHEDULER online={} mode=thread-load-balance+work-steal quantum={}ms",
        schedulable_cpus(),
        SCHED_QUANTUM_TICKS
    ));
    // LA PREUVE, TOUT DE SUITE, ET PAS LA PROMESSE.
    //
    // Programmer un timer local ne prouve pas qu'il se declenche. La mesure
    // coute deux cents millisecondes une seule fois a l'amorcage, et elle est
    // la difference entre « seize coeurs en ligne » et « seize coeurs qui
    // battent » -- deux affirmations que la machine de reference a montre
    // etre distinctes.
    // BOUCHAUD_WHPX_CPU_V1 : aussi en monocoeur. Sans elle, SMP1 n'a aucune
    // preuve que son timer local se declenche : un banc qui exige « chaque
    // coeur bat » rendait un faux rouge, ou devait l'exempter sans preuve.
    if schedulable_cpus() == 1 {
        // Sans AP, une attente sur la pile d'amorçage laisse les services
        // déjà en file sans aucun coeur capable de les élire. Garder la
        // fenêtre et les compteurs du banc, mais effectuer l'attente dans
        // un contexte qui peut céder le BSP aux services prêts.
        crate::kernel::task::avec_tache(|| {
            mesure_battement(200, || {
                crate::kernel::task::schedule();
            });
        });
    } else {
        let _ = mesure_battement_par_coeur(200);
    }
}

pub fn init_probe() {
    // BOUCHAUD_SMP_NG1_CPU_FOUNDATION
    // CpuId 0 is always the BSP; APIC IDs are stored as hardware metadata.
    let bsp = cpu_local::register_bsp();
    cpu_local::mark_online(bsp, true);
    // BOUCHAUD_CPU_ISA_V1 : le CPUID vu par l'invite, avant tout choix SMP.
    crate::arch::x86_64::cpu::publie_isa();

    // BOUCHAUD_SMP_MADT_V1 : la MADT d'abord, CPUID en repli seulement.
    // CPUID.1:EBX[23:16] n'est pas un nombre de processeurs (voir
    // acpi_probe::processeurs_madt) : sous WHPX il vaut 1 avec quatre vCPU,
    // et le noyau ne demarrait aucun AP (« SMP4_DISCOVERED count=1 »).
    let cpuid_logiques = ((__cpuid(1).ebx >> 16) & 0xff) as usize;
    let madt = MADT_ACTIFS.load(Ordering::Acquire);
    let (brut, source) = if madt >= 1 { (madt, "madt") } else { (cpuid_logiques, "cpuid") };
    let exposed = brut.max(1).min(MAX_CPUS);
    DISCOVERED.store(exposed, Ordering::Release);
    dmesg::log_fmt(format_args!("SMP4_DISCOVERED count={}", exposed));
    crate::serial_println!(
        "BOUCHAUD_SMP_DECOUVERTE count={} source={} madt_actifs={} madt_branchables={} cpuid_logiques={} plafond={}",
        exposed, source, madt, MADT_BRANCHABLES.load(Ordering::Acquire), cpuid_logiques, MAX_CPUS,
    );

    if exposed <= 1 {
        dmesg::log("SMP4_AP_STARTED count=0 reason=single-vcpu");
        dmesg::log("SMP4_SCHEDULER online=1 mode=UP");
        // Un seul coeur : rien ne peut reculer d'un coeur a l'autre.
        verifie_tsc_synchrone();
        return;
    }

    if !vmm::identity_map_kernel_page(TRAMPOLINE_PHYS)
        || !vmm::identity_map_kernel_page(MAILBOX_PHYS)
        || !vmm::identity_map_kernel_page(BOOT_PML4_PHYS)
    {
        dmesg::log("SMP4_AP_STARTED count=0 reason=bootstrap-identity-map-failed");
        verifie_tsc_synchrone();
        return;
    }

    dmesg::log("SMP4_STAGE bootstrap-identity-ok");

    // BOUCHAUD_SMP_BOOTSTRAP_GUARD_ACTIVATION_V2
    // IMPORTANT: declarer le type de guard ne suffit pas. Il doit etre
    // instancie ici pour maintenir IRQ0 / reschedule hors de la fenetre
    // LAPIC + INIT/SIPI jusqu'a la fin de init_probe().
    let _bootstrap_guard = SmpBootstrapGuard::enter();

    unsafe {
        enable_local_apic();
        dmesg::log("SMP4_STAGE lapic-enabled");

        let trampoline = memory::phys_to_virt(TRAMPOLINE_PHYS);
        for (index, byte) in TRAMPOLINE.iter().copied().enumerate() {
            write_volatile(trampoline.add(index), byte);
        }

        let mailbox = memory::phys_to_virt(MAILBOX_PHYS);
        core::ptr::write_bytes(mailbox, 0, 4096);

        let cr3 = vmm::current_pml4();
        // Real mode cannot load a >4GiB CR3. Copy ONLY the top-level PML4 to
        // a known low page; its entries still point at the real page-table
        // hierarchy. Once IA-32e mode is entered, the trampoline immediately
        // reloads the original 64-bit CR3 from mailbox+0x18.
        let boot_pml4 = memory::phys_to_virt(BOOT_PML4_PHYS);
        if cr3 != BOOT_PML4_PHYS {
            core::ptr::copy_nonoverlapping(memory::phys_to_virt(cr3), boot_pml4, 4096);
        }
        write_volatile(mailbox as *mut u32, BOOT_PML4_PHYS as u32);
        write_volatile(mailbox.add(0x10) as *mut u32, 0); // atomic stack ticket
        write_volatile(mailbox.add(0x18) as *mut u64, cr3); // full BSP CR3
        crate::serial_println!(
            "SMP4_BOOTSTRAP_V3 low_cr3={:#x} real_cr3={:#x} stack_selector=atomic-ticket",
            BOOT_PML4_PHYS,
            cr3,
        );
        // BOUCHAUD_AP_ENTRY_STABLE: point d'entree AP exporte + mailbox verifiee avant SIPI.
        let ap_entry_addr = bouchaud_ap_entry as *const () as usize as u64;
        write_volatile(mailbox.add(8) as *mut u64, ap_entry_addr);
        let stored_ap_entry = read_volatile(mailbox.add(8) as *const u64);
        if stored_ap_entry != ap_entry_addr {
            dmesg::log_fmt(format_args!(
                "SMP4_AP_STARTED count=0 reason=ap-entry-mailbox-corrupt expected={:#x} stored={:#x}",
                ap_entry_addr,
                stored_ap_entry
            ));
            return;
        }
        dmesg::log_fmt(format_args!(
            "SMP4_AP_ENTRY addr={:#x} mailbox={:#x}",
            ap_entry_addr,
            stored_ap_entry
        ));

        for cpu in 0..MAX_CPUS {
            let base = core::ptr::addr_of!(AP_STACKS[cpu].0) as *const u8 as u64;
            let top = (base + AP_STACK_SIZE as u64) & !0xF;
            write_volatile(mailbox.add(0x20 + cpu * 8) as *mut u64, top);
        }
        crate::serial_println!(
            "SMP_AP_STACK_TABLE_OK count={} first_top={:#x} last_top={:#x}",
            MAX_CPUS,
            read_volatile(mailbox.add(0x20) as *const u64),
            read_volatile(mailbox.add(0x20 + (MAX_CPUS - 1) * 8) as *const u64),
        );

        // INIT assert/deassert puis deux SIPI. Les marqueurs restent cote
        // BSP: ils permettent de distinguer un crash AP d'un probleme LAPIC.
        dmesg::log("SMP4_STAGE init-assert");
        send_all_excluding_self(0x0000_C500);
        spin_delay(5_000_000);
        // L'INIT de-assert (niveau 0) n'existe qu'en xAPIC : le SDM Intel ne
        // le prend pas en charge en mode x2APIC (BOUCHAUD_X2APIC_HYPERVISEUR_V1),
        // et la sequence INIT-SIPI-SIPI n'en a pas besoin.
        if !local_apic().0 {
            dmesg::log("SMP4_STAGE init-deassert");
            send_all_excluding_self(0x0000_8500);
        }
        spin_delay(500_000);
        dmesg::log("SMP4_STAGE sipi-1");
        send_all_excluding_self(0x0000_0600 | SIPI_VECTOR);
        spin_delay(500_000);
        dmesg::log("SMP4_STAGE sipi-2");
        send_all_excluding_self(0x0000_0600 | SIPI_VECTOR);
    }

    let expected = exposed.saturating_sub(1);
    for _ in 0..30_000_000 {
        if started_aps() >= expected {
            break;
        }
        spin_loop();
    }
    dmesg::log_fmt(format_args!(
        "SMP4_AP_STARTED count={} expected={}",
        started_aps(), expected
    ));
    if started_aps() >= expected {
        crate::serial_println!(
            "BOUCHAUD_SMP_PHYSICAL_GREEN online={} reported={}",
            started_aps().saturating_add(1),
            exposed,
        );
    } else {
        crate::serial_println!(
            "BOUCHAUD_SMP_PHYSICAL_PARTIAL online={} reported={}",
            started_aps().saturating_add(1),
            exposed,
        );
    }
    log_cpu_topology();
    verifie_tsc_synchrone();
}

// ─── BOUCHAUD_TSC_SYNCHRONE_V1 ──────────────────────────────────────────────
//
// Le vDSO lit l'horloge en anneau 3 au TSC, sans le `fetch_max` global par
// lequel le noyau protegeait la monotonie entre coeurs. Ce n'est permis que si
// une lecture ordonnee du TSC ne peut pas reculer d'un coeur a l'autre. Le
// test est celui de Linux (`check_tsc_warp`) : tous les coeurs en ligne, en
// meme temps, sous un verrou, lisent le TSC et le comparent a la derniere
// lecture publiee, quel que soit le coeur qui l'a faite. Un seul recul et le
// TSC est declare NON synchrone : le noyau garde son `fetch_max`, le vDSO
// retombe sur l'appel systeme. Un AP qui n'a pas participe (en ligne trop
// tard) vaut un echec : on ne declare rien qu'on n'a pas mesure.

/// 0 : ferme ; 1 : en cours ; 2 : termine (les retardataires ne participent pas).
static TEST_TSC_PHASE: AtomicU8 = AtomicU8::new(0);
static TEST_TSC_VERROU: AtomicBool = AtomicBool::new(false);
static TEST_TSC_DERNIER: AtomicU64 = AtomicU64::new(0);
static TEST_TSC_RECULS: AtomicU64 = AtomicU64::new(0);
static TEST_TSC_PIRE_RECUL: AtomicU64 = AtomicU64::new(0);
static TEST_TSC_PARTICIPANTS: AtomicUsize = AtomicUsize::new(0);
static TEST_TSC_FINIS: AtomicUsize = AtomicUsize::new(0);
const TEST_TSC_TOURS: usize = 20_000;

fn boucle_test_tsc() {
    for _ in 0..TEST_TSC_TOURS {
        while TEST_TSC_VERROU
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            spin_loop();
        }
        let maintenant = crate::kernel::timer::lecture_tsc_ordonnee();
        let dernier = TEST_TSC_DERNIER.load(Ordering::Relaxed);
        if maintenant < dernier {
            TEST_TSC_RECULS.fetch_add(1, Ordering::Relaxed);
            TEST_TSC_PIRE_RECUL.fetch_max(dernier - maintenant, Ordering::Relaxed);
        }
        TEST_TSC_DERNIER.store(maintenant, Ordering::Relaxed);
        TEST_TSC_VERROU.store(false, Ordering::Release);
    }
}

/// Cote AP : attend l'ouverture du test (borne), y participe une fois.
fn participe_test_tsc() {
    let mut attente = 0u64;
    loop {
        match TEST_TSC_PHASE.load(Ordering::Acquire) {
            1 => break,
            2 => return,
            _ => {}
        }
        attente += 1;
        // Borne large : le BSP attend lui-meme les AP (30 M tours) avant
        // d'ouvrir. Au-dela, il a renonce ; on ne bloque pas l'AP.
        if attente > 200_000_000 {
            return;
        }
        spin_loop();
    }
    TEST_TSC_PARTICIPANTS.fetch_add(1, Ordering::AcqRel);
    boucle_test_tsc();
    TEST_TSC_FINIS.fetch_add(1, Ordering::AcqRel);
}

/// Cote BSP, apres le demarrage des AP : ouvre le test, y participe, attend
/// les autres, conclut. Publie le verdict dans l'horloge du noyau.
fn verifie_tsc_synchrone() {
    let attendus = started_aps();
    TEST_TSC_DERNIER.store(crate::kernel::timer::lecture_tsc_ordonnee(), Ordering::Relaxed);
    TEST_TSC_PHASE.store(1, Ordering::Release);
    boucle_test_tsc();
    let mut tours = 0u64;
    while TEST_TSC_FINIS.load(Ordering::Acquire) < attendus && tours < 100_000_000 {
        tours += 1;
        spin_loop();
    }
    TEST_TSC_PHASE.store(2, Ordering::Release);
    let participants = TEST_TSC_PARTICIPANTS.load(Ordering::Acquire);
    let finis = TEST_TSC_FINIS.load(Ordering::Acquire);
    let reculs = TEST_TSC_RECULS.load(Ordering::Relaxed);
    let (_, hz, _, invariant) = crate::kernel::timer::parametres_tsc();
    let synchrone = reculs == 0 && finis == attendus && participants == attendus && hz != 0;
    crate::kernel::timer::declare_tsc_synchrone(synchrone);
    crate::serial_println!(
        "BOUCHAUD_TSC_SYNCHRONE verdict={} coeurs={} participants={} reculs={} pire_recul_cycles={} tours={} invariant={} hz={}",
        if synchrone { "synchrone" } else { "non-synchrone" },
        attendus + 1,
        participants + 1,
        reculs,
        TEST_TSC_PIRE_RECUL.load(Ordering::Relaxed),
        TEST_TSC_TOURS,
        invariant as u8,
        hz,
    );
}

fn log_cpu_topology() {
    for index in 0..cpu_local::registered_cpus() {
        let Some(id) = cpu_local::CpuId::from_index(index) else { continue; };
        let Some(desc) = cpu_local::descriptor(id) else { continue; };
        dmesg::log_fmt(format_args!(
            "[SMP-NG] CPU logical={} apic={} legacy={} package={} core={} thread={} online={}",
            desc.logical_id.as_usize(),
            desc.apic_id,
            desc.legacy_apic_id,
            desc.package_id,
            desc.core_id,
            desc.thread_id,
            desc.online as u8,
        ));
    }
}

/// Point d'entree 64 bits des AP, appele par le trampoline physique.
#[no_mangle]
#[inline(never)]
pub extern "C" fn bouchaud_ap_entry() -> ! {
    use crate::arch::x86_64::pat;
    // The trampoline has already selected a bootstrap stack. From this point on
    // hardware APIC identity is translated once into a dense Bouchaud CpuId.
    let cpu_id = match cpu_local::register_current_ap() {
        Some(id) if id != cpu_local::CpuId::BSP => id,
        _ => loop {
            unsafe { asm!("cli; hlt", options(nomem, nostack)); }
        },
    };
    let cpu = cpu_id.as_usize();

    // La PAT est par coeur : celui-ci reprogramme la sienne, sans quoi il
    // verrait le framebuffer non cachable la ou les autres le voient
    // combinable -- et une trame dessinee par lui couterait cent fois plus.
    pat::configure_ce_coeur();
    gdt::init_ap(cpu);
    idt::load_ap();
    usermode::init_ap(cpu);
    // BOUCHAUD_PREUVE_HOTE_V1 : la page du vol est deja allouee par le BSP.
    crate::kernel::vol_hote::active_ce_coeur(cpu);
    crate::arch::x86_64::eoi_pv::active_ce_coeur(cpu);
    unsafe { enable_local_apic(); }

    let bit = 1usize << cpu;
    let before = ONLINE_MASK.fetch_or(bit, Ordering::AcqRel);
    if before & bit == 0 {
        ONLINE_CPUS.fetch_add(1, Ordering::AcqRel);
    }
    cpu_local::mark_online(cpu_id, true);

    // BOUCHAUD_TSC_SYNCHRONE_V1 : le BSP ouvre le test de derive une fois
    // tous les AP en ligne ; celui-ci y participe, IRQ coupees.
    participe_test_tsc();

    interrupts::enable_ap();

    // Le BSP termine l'initialisation des structures non-SMP avant de nous
    // autoriser a toucher la runqueue / le tas noyau.
    while !SCHEDULER_ENABLED.load(Ordering::Acquire) {
        crate::arch::x86_64::cpu::wait_for_interrupt();
    }
    if LOCAL_SCHED_TIMER.load(Ordering::Acquire) {
        let _ = init_local_scheduler_timer();
    }

    // Pas de log ici : au moment ou le BSP libere les AP, il peut encore etre
    // en train d'emettre la banniere/autorun. Le marqueur agrege du BSP suffit
    // et evite de rendre la console serie elle-meme SMP avant le BKL.
    crate::kernel::task::secondary_cpu_loop()
}

pub fn state() -> &'static str {
    if schedulable_cpus() > 1 && scheduler_enabled() {
        "SMP actif: AP 64 bits + GDT/TSS/GS per-CPU + scheduler multi-CPU par affinite processus"
    } else if discovered_cpus() > 1 {
        "AP demarres; scheduler SMP en attente d'activation"
    } else {
        "un seul CPU expose"
    }
}
