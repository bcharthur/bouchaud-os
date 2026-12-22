//! Bascule ring 0 <-> ring 3 : syscall/sysretq/iretq, avec etat GS per-CPU.

use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicBool, Ordering};

use crate::arch::x86_64::{cpu_local, etat_vectoriel, gdt, smp};

const MSR_EFER: u32 = 0xC000_0080;
const MSR_STAR: u32 = 0xC000_0081;
const MSR_LSTAR: u32 = 0xC000_0082;
const MSR_FMASK: u32 = 0xC000_0084;
pub const MSR_FS_BASE: u32 = 0xC000_0100;
pub const MSR_GS_BASE: u32 = 0xC000_0101;
pub const MSR_KERNEL_GS_BASE: u32 = 0xC000_0102;

pub const USER_CS: u64 = 0x20 | 3;
pub const USER_SS: u64 = 0x18 | 3;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct TrapFrame {
    pub r15: u64, pub r14: u64, pub r13: u64, pub r12: u64,
    pub r11: u64, pub r10: u64, pub r9: u64, pub r8: u64,
    pub rbp: u64, pub rdi: u64, pub rsi: u64, pub rdx: u64,
    pub rcx: u64, pub rbx: u64, pub rax: u64,
    pub rip: u64, pub cs: u64, pub rflags: u64, pub rsp: u64, pub ss: u64,
}

impl TrapFrame {
    pub fn new_user(entry: u64, stack: u64) -> Self {
        TrapFrame { rip: entry, cs: USER_CS, rflags: 0x202, rsp: stack, ss: USER_SS, ..Default::default() }
    }
    pub fn syscall_args(&self) -> (u64, [u64; 6]) {
        (self.rax, [self.rdi, self.rsi, self.rdx, self.r10, self.r8, self.r9])
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PerCpu {
    pub kernel_rsp: u64,
    pub user_rsp: u64,
    pub current: u64,
    pub cpu_index: u64,
    /// BOUCHAUD_GS_VERIFIE_UNE_FOIS_V1 : 1 quand le coeur qui tient ce slot
    /// l'a confirme contre son APIC materiel (`verifie_gs_courant`). Ajoute EN
    /// FIN de structure : l'assembleur n'adresse que gs:[0] et gs:[8].
    pub gs_verifie: u64,
    /// Ce que porte KERNEL_GS_BASE pendant que le noyau travaille : le GS du
    /// programme (`pose_gs_programme`).
    pub gs_programme: u64,
}
impl PerCpu {
    const fn new() -> Self { Self { kernel_rsp: 0, user_rsp: 0, current: 0, cpu_index: 0, gs_verifie: 0, gs_programme: 0 } }
}

static mut PER_CPU: [PerCpu; smp::MAX_CPUS] = [PerCpu::new(); smp::MAX_CPUS];
static READY: AtomicBool = AtomicBool::new(false);

pub fn per_cpu_for(cpu: usize) -> &'static mut PerCpu {
    unsafe { &mut *core::ptr::addr_of_mut!(PER_CPU[cpu.min(smp::MAX_CPUS - 1)]) }
}

/// Identite GS validee. `GS_BASE == 0` ne signifie jamais « CPU0 » : c'est la
/// valeur userland entre deux `swapgs`, ou la preuve qu'une entree noyau a
/// oublie sa bascule. La convertir silencieusement en zero ferait partager les
/// tableaux per-CPU du BSP a un AP.
/// Le slot PER_CPU que designe `base`, s'il en designe un (adresse alignee
/// dans le tableau, `cpu_index` publie coherent).
fn slot_designe(base: usize) -> Option<usize> {
    if base == 0 {
        return None;
    }
    let debut = core::ptr::addr_of_mut!(PER_CPU) as *mut PerCpu as usize;
    let taille = core::mem::size_of::<PerCpu>();
    let fin = debut.saturating_add(taille.saturating_mul(smp::MAX_CPUS));
    if base < debut || base >= fin || (base - debut) % taille != 0 {
        return None;
    }
    let index = (base - debut) / taille;
    let publie = unsafe { (*(base as *const PerCpu)).cpu_index as usize };
    (publie == index).then_some(index)
}

pub fn cpu_index_from_gs() -> Option<usize> {
    let base = read_msr(MSR_GS_BASE) as usize;
    let Some(index) = slot_designe(base) else {
        // BOUCHAUD_GS_NOYAU_EN_IRQ_V1 : une interruption prise en mode
        // utilisateur n'execute pas `swapgs` (seules les exceptions le font,
        // `GsGuard`) : GS_BASE porte alors la valeur utilisateur (0) et le
        // slot noyau de CE coeur est dans KERNEL_GS_BASE -- c'est `swapgs`
        // qui les echange. Chaque tick du minuteur en mode utilisateur
        // retombait ainsi sur `hardware_apic_id()`, une dizaine de CPUID
        // (endurance, run 37622716750 : coeurs echantillonnes dans
        // `usermode::cpu_index` -> `or_else` -> `topology_from_leaf`). On ne
        // s'y fie que si ce slot a deja ete confirme par son coeur.
        let noyau = read_msr(MSR_KERNEL_GS_BASE) as usize;
        if let Some(index) = slot_designe(noyau) {
            if unsafe { (*(noyau as *const PerCpu)).gs_verifie } == 1 {
                return Some(index);
            }
        }
        return None;
    };
    // BOUCHAUD_GS_VERIFIE_UNE_FOIS_V1 : slot deja confirme par SON coeur.
    //
    // La confirmation ci-dessous coutait `hardware_apic_id()` -- `detect_topology`,
    // une dizaine d'instructions CPUID -- A CHAQUE appel, et `local_cpu()`
    // passe ici plusieurs fois par appel systeme. Sous TCG, CPUID est une
    // instruction emulee comme une autre ; sous KVM chaque CPUID est une
    // sortie vers l'hyperviseur, et sur les runners (KVM imbrique) des
    // dizaines de microsecondes : run 37622717446, os-primitives sous KVM,
    // coeurs echantillonnes DANS `__cpuid` (cpu_index_from_gs ->
    // hardware_apic_id -> detect_topology), machine vivante qui n'avance
    // plus. Meme sur le metal, CPUID serialise (~1-2 kcycles par appel ici).
    // La verification garde tout son sens -- un AP qui recevrait le slot du
    // BSP -- mais elle n'a lieu qu'une fois, sur le coeur concerne, a la mise
    // en place de GS (`verifie_gs_courant`).
    if unsafe { (*(base as *const PerCpu)).gs_verifie } == 1 {
        return Some(index);
    }
    // Une adresse de slot valide ne suffit pas si un AP a recu par erreur le
    // slot du BSP. Lorsque la topologie est deja publiee, le CpuId derive de
    // l'APIC materiel doit confirmer GS. Pendant l'amorcage precoce, l'absence
    // de mapping laisse GS faire foi jusqu'a l'enregistrement du CPU.
    if let Some(materiel) = cpu_local::logical_for_apic(cpu_local::hardware_apic_id()) {
        if materiel.as_usize() != index {
            return None;
        }
    }
    Some(index)
}

/// BOUCHAUD_GS_VERIFIE_UNE_FOIS_V1 -- confirme, sur le coeur COURANT, que le
/// slot designe par GS est bien le sien (APIC materiel -> CpuId enregistre).
///
/// Pose `gs_verifie` si oui, l'EFFACE si non : un coeur qui aurait recu le
/// slot d'un autre fait retomber ce slot sur la verification complete a
/// chaque appel (lente, mais juste) au lieu d'y etre cru. Ne fait rien tant
/// que GS n'est pas pose ou que la topologie n'est pas enregistree : la
/// verification complete s'applique alors, comme avant. Appelee a la fin de
/// `init_cpu` et des enregistrements BSP/AP (l'ordre des deux varie selon
/// le chemin d'amorcage) ; le BSP se verifie avant le demarrage des AP.
pub fn verifie_gs_courant() {
    let Some(index) = slot_designe(read_msr(MSR_GS_BASE) as usize) else {
        return;
    };
    let Some(materiel) = cpu_local::logical_for_apic(cpu_local::hardware_apic_id()) else {
        return;
    };
    per_cpu_for(index).gs_verifie = if materiel.as_usize() == index { 1 } else { 0 };
    // BOUCHAUD_CPU_INDEX_TSC_AUX_V1 : seulement pour un slot CONFIRME par
    // l'APIC materiel -- jamais un index que GS seul affirme.
    if materiel.as_usize() == index {
        pose_tsc_aux(index);
    }
}

pub fn per_cpu() -> &'static mut PerCpu {
    per_cpu_for(cpu_index())
}
// BOUCHAUD_CPU_INDEX_TSC_AUX_V1 -- l'identite du coeur sans `rdmsr`.
//
// Endurance KVM 37742169261 (812f3941) : `read_msr <- cpu_index_from_gs`
// porte 45 a 71 % des echantillons noyau nommes de chaque service du
// navigateur. `local_cpu()` passe par ici a chaque prise de verrou, a chaque
// `current()`, a chaque frontiere de comptabilite -- et `rdmsr` serialise le
// coeur (sous KVM, `MSR_KERNEL_GS_BASE` sort meme vers l'hyperviseur).
//
// Comme le `getcpu` de Linux : chaque coeur ecrit une fois son index dans
// IA32_TSC_AUX (`verifie_gs_courant`, une fois son slot GS confirme), et on le
// relit par `rdpid` -- ou `rdtscp` a defaut --, sans sortie de VM ni
// serialisation. La valeur porte une ETIQUETTE (0xB0C0 dans les 16 bits du
// haut) : un TSC_AUX laisse par le micrologiciel, ou celui d'un coeur pas
// encore verifie, ne ressemble a rien de valide et retombe sur le chemin GS.
const MSR_TSC_AUX: u32 = 0xC000_0103;
pub const TSC_AUX_ETIQUETTE: u32 = 0xB0C0_0000;
/// 0 : inconnu ou indisponible ; 1 : rdtscp ; 2 : rdpid.
static MODE_TSC_AUX: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

#[inline]
fn index_par_tsc_aux() -> Option<usize> {
    let mode = MODE_TSC_AUX.load(Ordering::Relaxed);
    if mode == 0 {
        return None;
    }
    let aux: u64;
    unsafe {
        if mode == 2 {
            asm!("rdpid {0}", out(reg) aux, options(nomem, nostack, preserves_flags));
        } else {
            let ecx: u32;
            asm!("rdtscp", out("eax") _, out("edx") _, out("ecx") ecx, options(nomem, nostack, preserves_flags));
            aux = ecx as u64;
        }
    }
    let aux = aux as u32;
    if aux & 0xFFFF_0000 != TSC_AUX_ETIQUETTE {
        return None;
    }
    let numero = (aux & 0xFFFF) as usize;
    (numero >= 1 && numero <= smp::MAX_CPUS).then(|| numero - 1)
}

/// Pose IA32_TSC_AUX du coeur courant (index confirme par `verifie_gs_courant`).
fn pose_tsc_aux(index: usize) {
    if MODE_TSC_AUX.load(Ordering::Relaxed) == 0 {
        // Detection une seule fois (CPUID est cher sous KVM) : RDPID =
        // CPUID.7.0:ECX[22], RDTSCP = CPUID.80000001:EDX[27]. L'un ou l'autre
        // garantit l'existence de IA32_TSC_AUX.
        let rdpid = unsafe { core::arch::x86_64::__cpuid_count(7, 0) }.ecx & (1 << 22) != 0;
        let etendu = unsafe { core::arch::x86_64::__cpuid(0x8000_0000) }.eax;
        let rdtscp = etendu >= 0x8000_0001 && unsafe { core::arch::x86_64::__cpuid(0x8000_0001) }.edx & (1 << 27) != 0;
        let mode = if rdpid { 2 } else if rdtscp { 1 } else { return };
        unsafe { write_msr(MSR_TSC_AUX, (TSC_AUX_ETIQUETTE | (index as u32 + 1)) as u64) };
        MODE_TSC_AUX.store(mode, Ordering::Release);
        return;
    }
    unsafe { write_msr(MSR_TSC_AUX, (TSC_AUX_ETIQUETTE | (index as u32 + 1)) as u64) };
}

/// 0 : TSC_AUX inutilisable ; 1 : rdtscp ; 2 : rdpid (publie au vDSO).
pub fn mode_tsc_aux() -> u8 {
    MODE_TSC_AUX.load(Ordering::Acquire)
}

/// Source de l'identite du coeur, pour le journal.
pub fn source_index_coeur() -> &'static str {
    match MODE_TSC_AUX.load(Ordering::Relaxed) {
        2 => "rdpid",
        1 => "rdtscp",
        _ => "gs",
    }
}

pub fn cpu_index() -> usize {
    if let Some(index) = index_par_tsc_aux() {
        return index;
    }
    cpu_index_from_gs()
        .or_else(|| {
            REPLIS_APIC.fetch_add(1, Ordering::Relaxed);
            cpu_local::logical_for_apic(cpu_local::hardware_apic_id()).map(|id| id.as_usize())
        })
        .unwrap_or(0)
        .min(smp::MAX_CPUS - 1)
}

/// BOUCHAUD_GS_NOYAU_EN_IRQ_V1 : combien de fois l'identite du coeur a du
/// etre recalculee par CPUID (GS inutilisable). Publie par `[PROC-STAT]`.
static REPLIS_APIC: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn replis_apic() -> u64 {
    REPLIS_APIC.load(Ordering::Relaxed)
}
pub fn set_kernel_stack(top: u64) {
    let cpu = cpu_index().min(smp::MAX_CPUS - 1);
    per_cpu_for(cpu).kernel_rsp = top;
    gdt::set_kernel_stack_for(cpu, top);
}

pub fn read_msr(msr: u32) -> u64 {
    let (high, low): (u32, u32);
    unsafe {
        asm!("rdmsr", in("ecx") msr, out("eax") low, out("edx") high,
             options(nomem, nostack, preserves_flags));
    }
    ((high as u64) << 32) | low as u64
}
pub unsafe fn write_msr(msr: u32, value: u64) {
    asm!("wrmsr", in("ecx") msr, in("eax") (value & 0xFFFF_FFFF) as u32,
         in("edx") (value >> 32) as u32, options(nomem, nostack, preserves_flags));
}

pub fn state() -> &'static str {
    if READY.load(Ordering::Acquire) { "active (syscall/sysretq, ring3, GS/TSS per-CPU, SSE, ABI natif)" } else { "inactive" }
}
pub fn ready() -> bool { READY.load(Ordering::Acquire) }
pub fn init() { init_cpu(0, true); }
pub fn init_ap(cpu: usize) { init_cpu(cpu, false); }

fn init_cpu(cpu: usize, log: bool) {
    let sel = gdt::selectors_for(cpu);
    assert_eq!(sel.user_code.0 as u64, USER_CS, "gdt: ordre des selecteurs user modifie");
    assert_eq!(sel.user_data.0 as u64, USER_SS, "gdt: ordre des selecteurs user modifie");
    unsafe {
        write_msr(MSR_EFER, read_msr(MSR_EFER) | 1);
        let syscall_cs = sel.kernel_code.0 as u64;
        let sysret_base = (sel.kernel_data.0 as u64) | 3;
        write_msr(MSR_STAR, (sysret_base << 48) | (syscall_cs << 32));
        write_msr(MSR_LSTAR, syscall_entry as *const () as usize as u64);
        write_msr(MSR_FMASK, 0x0004_0700);
        let pcpu = per_cpu_for(cpu);
        pcpu.cpu_index = cpu as u64;
        pcpu.current = 0;
        pcpu.kernel_rsp = gdt::kernel_stack_for(cpu);
        pcpu.gs_verifie = 0;
        pcpu.gs_programme = 0;
        write_msr(MSR_GS_BASE, pcpu as *mut PerCpu as u64);
        write_msr(MSR_KERNEL_GS_BASE, 0);
        enable_sse();
    }
    verifie_gs_courant();
    READY.store(true, Ordering::Release);
    if log { crate::kernel::dmesg::log("usermode: syscall/sysret armes, GS/TSS per-CPU, SSE actif, ABI Bouchaud natif v1"); }
}

unsafe fn enable_sse() {
    use x86_64::registers::control::{Cr0, Cr0Flags, Cr4, Cr4Flags};
    let mut cr0 = Cr0::read();
    cr0.remove(Cr0Flags::EMULATE_COPROCESSOR);
    cr0.insert(Cr0Flags::MONITOR_COPROCESSOR);
    Cr0::write(cr0);
    let mut cr4 = Cr4::read();
    cr4.insert(Cr4Flags::OSFXSR);
    cr4.insert(Cr4Flags::OSXMMEXCPT_ENABLE);
    Cr4::write(cr4);
    asm!("fninit", options(nomem, nostack));
    enable_avx();
}

/// BOUCHAUD_AVX_V1 : vrai des que le premier coeur a active XSAVE. Tous les
/// coeurs d'une machine annoncent les memes instructions.
static XSAVE_ACTIF: AtomicBool = AtomicBool::new(false);

/// Le noyau a-t-il active AVX (donc XSAVE) ?
pub fn avx_actif() -> bool { XSAVE_ACTIF.load(Ordering::Relaxed) }

unsafe fn enable_avx() {
    use x86_64::registers::control::{Cr4, Cr4Flags};
    if !etat_vectoriel::avx_possible(core::arch::x86_64::__cpuid(1).ecx) {
        return;
    }
    let mut cr4 = Cr4::read();
    cr4.insert(Cr4Flags::OSXSAVE);
    Cr4::write(cr4);
    asm!("xsetbv", in("ecx") 0u32, in("eax") etat_vectoriel::COMPOSANTES as u32, in("edx") 0u32, options(nostack));
    if !XSAVE_ACTIF.swap(true, Ordering::AcqRel) {
        crate::serial_println!("BOUCHAUD_AVX_ACTIF composantes={:#x} zone={}", etat_vectoriel::COMPOSANTES, etat_vectoriel::OCTETS);
    }
}

pub fn set_fs_base(base: u64) { unsafe { write_msr(MSR_FS_BASE, base) }; }
/// BOUCHAUD_GS_PROGRAMME_V1 -- le GS du programme (Windows 64 bits y range les
/// donnees de chaque fil ; Wine le pose par `arch_prctl`).
///
/// Toute entree dans le noyau depuis l'anneau 3 passe par `swapgs` : tant que le
/// noyau travaille, la valeur du programme attend dans KERNEL_GS_BASE et le
/// `swapgs` du retour la lui rend. FSGSBASE reste ferme : un programme ne peut
/// la changer que par l'appel systeme, qui refuse toute adresse du noyau --
/// `slot_designe` ne peut donc pas la prendre pour un slot. Sans rien a
/// changer (tous les programmes sauf Wine), aucune ecriture de MSR.
///
/// Interruptions coupees, ou depuis un fil qui ne peut changer de coeur.
pub fn pose_gs_programme(base: u64) {
    let pcpu = per_cpu();
    if pcpu.gs_programme != base {
        pcpu.gs_programme = base;
        unsafe { write_msr(MSR_KERNEL_GS_BASE, base) };
    }
}
pub fn fs_base() -> u64 { read_msr(MSR_FS_BASE) }
/// Sauve les registres de calcul du fil dans sa zone (voir `etat_vectoriel`).
pub unsafe fn sauve_vecteurs(area: *mut u8) {
    if XSAVE_ACTIF.load(Ordering::Relaxed) {
        asm!("xsave64 [{}]", in(reg) area, in("eax") etat_vectoriel::COMPOSANTES as u32, in("edx") 0u32, options(nostack));
    } else {
        asm!("fxsave64 [{}]", in(reg) area, options(nostack));
    }
}
pub unsafe fn restaure_vecteurs(area: *const u8) {
    if XSAVE_ACTIF.load(Ordering::Relaxed) {
        asm!("xrstor64 [{}]", in(reg) area, in("eax") etat_vectoriel::COMPOSANTES as u32, in("edx") 0u32, options(nostack));
    } else {
        asm!("fxrstor64 [{}]", in(reg) area, options(nostack));
    }
}
pub unsafe fn swapgs() { asm!("swapgs", options(nomem, nostack, preserves_flags)); }

#[unsafe(naked)]
unsafe extern "C" fn syscall_entry() {
    naked_asm!(
        "swapgs", "mov gs:[8], rsp", "mov rsp, gs:[0]",
        "push {user_ss}", "push qword ptr gs:[8]", "push r11", "push {user_cs}", "push rcx",
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
        "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
        "sti", "mov rdi, rsp", "call {dispatch}", "cli",
        // SYSRET consomme RCX et R11. Apres un signal synchrone ces deux
        // registres appartiennent a l'instruction interrompue.
        "test al, al", "jz 2f", "mov rdi, rsp", "jmp {reprise}", "2:",
        "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
        "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax", "pop rcx",
        "add rsp, 8", "pop r11", "pop rsp", "swapgs", "sysretq",
        dispatch = sym syscall_dispatch, reprise = sym resume_usermode, user_cs = const USER_CS, user_ss = const USER_SS,
    )
}

#[inline]
unsafe fn execute_syscall(frame: *mut TrapFrame, native: bool) {
    crate::kernel::task::account_kernel_enter();
    // BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2 : ce fil passera par `deliver_pending`.
    crate::kernel::task::entre_appel_systeme();
    // BOUCHAUD_C68 : voir `impute_syscall`. Un appel qui ne rend pas la main
    // (`execve` reussi, `exit`) n'atteint jamais la borne de sortie et reste
    // donc absent de la table -- volontairement.
    let syscall_nr = (*frame).rax;
    let syscall_debut = crate::kernel::timer::monotonic_ns();

    // BOUCHAUD_SECURITY_V1
    // Security is a mandatory boundary in front of BOTH ABIs. It can reject or
    // fully handle an operation, but it never bypasses the common ring3 tail.
    let (number, args) = (*frame).syscall_args();
    let decision = crate::kernel::security::syscall::gate(number, args, native);

    match decision {
        crate::kernel::security::syscall::GateDecision::Allow => {
            if native {
                crate::kernel::native::abi::handle(&mut *frame);

                // The Linux dispatcher normally owns this common ring3 tail.
                crate::kernel::task::sert_demande_differee();
                crate::kernel::abi::proc::deliver_pending(&mut *frame);
            } else {
                crate::kernel::abi::handle(&mut *frame);
            }
        }
        crate::kernel::security::syscall::GateDecision::Return(result) => {
            (*frame).rax = result as u64;
            crate::kernel::task::sert_demande_differee();
            crate::kernel::abi::proc::deliver_pending(&mut *frame);
        }
    }

    let result = (*frame).rax as i64;
    crate::kernel::security::syscall::after_syscall(number, result, native);

    let syscall_duree =
        crate::kernel::timer::monotonic_ns().saturating_sub(syscall_debut);
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    crate::kernel::task::forensic_syscall_result(syscall_nr, result, syscall_duree);
    crate::kernel::task::impute_syscall(syscall_nr, syscall_duree);
    // BOUCHAUD_APPELS_PAR_PROCESSUS_V1 : qui appelle quoi.
    if let Some(courante) = crate::kernel::task::try_current() {
        courante.process.appels.note(syscall_nr);
    }
    crate::kernel::task::sort_appel_systeme();
    crate::kernel::task::account_kernel_exit();
    crate::kernel::task::retire_current_if_zombie();
}

unsafe extern "C" fn syscall_dispatch(frame: *mut TrapFrame) -> bool {
    let number = (*frame).rax;
    crate::kernel::task::stall_syscall_enter(number);
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    // Dernier contexte USER connu. Ce n'est pas presente comme un RIP noyau :
    // c'est l'adresse de retour qui permet de retrouver l'appelant ring 3.
    crate::kernel::task::forensic_user_frame(&*frame);

    // BOUCHAUD_C39_PORTEES_ABANDONNEES
    //
    // Le repere est pose AVANT toute portee : il retient ce que ce CPU avait
    // d'ouvert au moment ou l'on revient de ring 3. Les deux chemins qui ne
    // repassent jamais par le `drop` d'en bas -- `execve` reussi et le retrait
    // d'un zombie -- s'en servent pour refermer ce que leur `Drop` ne fermera
    // pas. Voir `kernel::sync::referme_portees_abandonnees`.
    // BOUCHAUD_NATIVE_ABI_V1
    // Native calls are recognized BEFORE Linux compatibility. They never
    // acquire the BKL: each native object owns its synchronization domain.
    let native = crate::kernel::native::abi::is_native_syscall(number);

    // BOUCHAUD_AIGUILLEUR_SANS_BKL_V1
    //
    // Il y avait ici deux chemins : sans verrou pour les appels audites
    // (`SANS_BKL`), sous le gros verrou pour tout le reste -- les numeros
    // inconnus, et TOUS les appels des que la trace etait active. Depuis le
    // lot B9, chaque appel aiguille a son audit ; ce qui restait sous verrou
    // ne le justifiait plus :
    //   * un numero inconnu fait un `store` atomique (LAST_UNKNOWN), une ligne
    //     COM1 avec le nom du processus (lu sous `metadata`) et rend ENOSYS ;
    //   * la trace n'ecrit que sur COM1, qui a son jeton d'emission. La
    //     serialiser sous le gros verrou faisait pire que rien : en mode trace,
    //     le noyau ne tournait plus comme en production, et une course ne se
    //     reproduisait plus des qu'on cherchait a l'observer.
    crate::kernel::task::stall_syscall_sans_verrou();
    execute_syscall(frame, native);

    let _ = crate::kernel::scheduler::preempt::safe_point();
    crate::kernel::task::stall_syscall_exit();
    number == crate::kernel::abi::nr::RT_SIGRETURN
}

#[unsafe(naked)]
pub unsafe extern "C" fn resume_usermode(frame: *const TrapFrame) -> ! {
    naked_asm!(
        "cli", "swapgs", "mov rsp, rdi",
        "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
        "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax", "iretq",
    )
}
