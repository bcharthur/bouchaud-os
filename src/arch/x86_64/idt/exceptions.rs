extern "x86-interrupt" fn breakpoint_handler(stack: InterruptStackFrame) {
    let _gs = GsGuard::enter(&stack);
    // Chemin de faute FATALE : ce gestionnaire tue la tache fautive ou
    // panique. BOUCHAUD_FAUTE_SANS_BKL_V1 : il prenait le gros verrou « pour
    // la coherence du diagnostic ». Ce verrou ne gelait plus rien -- aucun
    // appel systeme ne le prend depuis le lot B9 -- et il avait un cout reel :
    // un coeur en faute pendant qu'un autre le tenait attendait avant meme de
    // pouvoir publier sa panique. Ce qu'il faut ici a ses propres gardes :
    // `exit_group` (lifecycle, lot B8), la console (son verrou borne), la
    // panique (`PANIC_GLOBAL`).
    println!("exception: breakpoint (int3) capturee, on continue");
    serial_println!("[cpu] breakpoint at {:?}", stack.instruction_pointer);
}

static PANIC_GLOBAL: AtomicBool = AtomicBool::new(false);
static CPU_FAUTIF: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn panique_globale_en_cours() -> bool {
    PANIC_GLOBAL.load(Ordering::Acquire)
}

pub fn prends_la_panique(cpu: usize) -> bool {
    if PANIC_GLOBAL
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    CPU_FAUTIF.store(cpu, Ordering::Release);
    true
}

pub fn arret_definitif() -> ! {
    // BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : les lignes que le fil `console`
    // n'a pas encore emises sortent avant l'arret (hors panique, qui vide
    // elle-meme).
    crate::drivers::serial::vide_console_avant_arret();
    loop {
        unsafe { core::arch::asm!("cli; hlt", options(nomem, nostack)) };
    }
}

/// Le numero de vecteur d'une faute, deduit du nom qu'on lui donne.
///
/// Les gestionnaires n'ont pas leur vecteur sous la main -- `x86-interrupt`
/// ne le passe pas. Le deduire ici evite de changer sept signatures pour un
/// seul chiffre affiche.
fn vecteur_du_nom(nom: &str) -> u8 {
    match nom {
        "DOUBLE FAULT" => 8,
        "GENERAL PROTECTION FAULT" => 13,
        "PAGE FAULT" => 14,
        "INVALID OPCODE" => 6,
        "STACK SEGMENT FAULT" => 12,
        "DIVIDE ERROR" => 0,
        _ => 0xFF,
    }
}

/// `CR2` ne veut dire quelque chose que pour une faute de page.
fn cr2_si_faute_de_page(nom: &str) -> Option<u64> {
    if nom == "PAGE FAULT" || nom == "DOUBLE FAULT" {
        // Dans une double faute CR2 n'est qu'un indice : s'il a change juste
        // avant l'echec de livraison, il designe souvent la premiere #PF.
        Some(x86_64::registers::control::Cr2::read_raw())
    } else {
        None
    }
}

fn releve_faute_fatale(nom: &str, stack: &InterruptStackFrame, code: u64) {
    let cpu = smp::cpu_index();
    let rsp_frame = stack.stack_pointer.as_u64();

    // L'ecran AVANT le releve serie. Sur la machine de reference il n'y a pas
    // de cable serie : si le releve fautait a son tour, la seule sortie
    // visible n'aurait jamais ete ecrite.
    crate::platform::pc::ecran_faute::affiche(
        vecteur_du_nom(nom),
        nom,
        stack.instruction_pointer.as_u64(),
        rsp_frame,
        stack.cpu_flags,
        code,
        cr2_si_faute_de_page(nom),
        stack.code_segment,
        stack.stack_segment,
    );

    serial_println!("");
    serial_println!("======== [{}] ========", nom);
    serial_println!(
        "[FAULT] cpu={} apic={} code={:#x}",
        cpu,
        crate::arch::x86_64::cpu_local::CpuId::from_index(cpu)
            .and_then(crate::arch::x86_64::cpu_local::descriptor)
            .map(|d| d.apic_id)
            .unwrap_or(u32::MAX),
        code,
    );
    serial_println!(
        "[FAULT] rip={:#x} cs={:#x} rflags={:#x} rsp={:#x} ss={:#x}",
        stack.instruction_pointer.as_u64(),
        stack.code_segment,
        stack.cpu_flags,
        rsp_frame,
        stack.stack_segment,
    );

    let (cr2, cr3) = unsafe {
        let cr2: u64;
        let cr3: u64;
        core::arch::asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack));
        core::arch::asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack));
        (cr2, cr3)
    };
    serial_println!("[FAULT] cr2={:#x} cr3={:#x}", cr2, cr3);

    releve_contexte_courant(cpu, Some(rsp_frame));
    serial_println!("======== fin du releve ========");
}

pub fn releve_contexte_courant(cpu: usize, rsp_connu: Option<u64>) {
    match crate::kernel::task::identite_pour_faute() {
        Some((index, pid, tid, kstack_top, kstack_base, in_kernel)) => {
            serial_println!(
                "[FAULT] task={} pid={} tid={} nom={} in_kernel={}",
                index, pid, tid, crate::kernel::task::nom_pour_faute(), in_kernel,
            );
            serial_println!(
                "[FAULT] kstack base={:#x} top={:#x} taille={}",
                kstack_base, kstack_top, kstack_top.saturating_sub(kstack_base),
            );
            match rsp_connu {
                Some(rsp) => serial_println!(
                    "[FAULT] rsp_dans_kstack={} ecart_sous_base={}",
                    rsp >= kstack_base && rsp <= kstack_top,
                    kstack_base.saturating_sub(rsp),
                ),
                None => serial_println!("[FAULT] rsp_dans_kstack=<pas de trame>"),
            }
        }
        None => serial_println!("[FAULT] task=<aucune> (idle ou avant premier switch)"),
    }

    serial_println!(
        "[FAULT] tss_rsp0={:#x} gs_cpu_index={}",
        gdt::rsp0_courant(cpu),
        usermode::cpu_index(),
    );

    // Etat syscall DU CPU FAUTIF. Ce releve lisait la provenance du gros
    // verrou -- c'est-a-dire l'appel du CPU qui le tenait, pas forcement
    // celui-ci (`task_bkl=`) : sur le smoke #377, il designait une autre
    // tache. Le verrou n'existe plus (BOUCHAUD_BKL_SUPPRIME_V1).
    let (tache, syscall_nr, phase, site, aux) = crate::kernel::task::stall_probe_context_pour(cpu);
    serial_println!(
        "[FAULT] syscall_nr={} phase={} site={} aux={:#x} tache={}",
        syscall_nr, phase, site, aux, tache,
    );
    serial_println!(
        "[FAULT] need_resched={} irq_profondeur={}",
        crate::kernel::task::besoin_de_replanifier(),
        crate::arch::x86_64::cpu_local::local(
            crate::arch::x86_64::cpu_local::CpuId::from_index(cpu).unwrap()).irq_depth(),
    );
}

/// BOUCHAUD_RELEVE_NMI_V1 (#283) : note ou ce coeur s'executait.
///
/// Servie meme interruptions masquees. Lectures et ecritures atomiques
/// seulement : le code interrompu peut tenir n'importe quel verrou.
extern "x86-interrupt" fn nmi_handler(stack: InterruptStackFrame) {
    crate::kernel::task::note_nmi(
        stack.instruction_pointer.as_u64(),
        stack.code_segment as u64,
        stack.stack_pointer.as_u64(),
        stack.cpu_flags as u64,
    );
}

extern "x86-interrupt" fn panic_stop_handler(_stack: InterruptStackFrame) {
    arret_definitif();
}

extern "x86-interrupt" fn double_fault_handler(stack: InterruptStackFrame, code: u64) -> ! {
    let cpu = smp::cpu_index();
    if !prends_la_panique(cpu) {
        arret_definitif();
    }

    // BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : une double faute est une panique --
    // les lignes en attente du fil `console` sortent d'abord, et les
    // suivantes ne dependent plus d'aucun fil (les autres coeurs s'arretent).
    crate::drivers::serial::passe_en_panique();
    releve_faute_fatale("DOUBLE FAULT", &stack, code);
    smp::arrete_les_autres_cpu();
    serial_println!("*** KERNEL PANIC *** double faute, cpu={}", cpu);
    crate::kernel::blackbox::fatal_best_effort(
        cpu,
        8,
        stack.instruction_pointer.as_u64(),
        stack.stack_pointer.as_u64(),
        code,
    ); // BOUCHAUD_TRIGKEY_BLACKBOX_V1
    arret_definitif();
}

fn from_user(stack: &InterruptStackFrame) -> bool {
    stack.code_segment & 3 == 3
}

struct GsGuard { swapped: bool, irq_active: bool }

impl GsGuard {
    fn enter(stack: &InterruptStackFrame) -> Self {
        let swapped = from_user(stack);
        if swapped {
            unsafe { crate::arch::x86_64::usermode::swapgs() };
        }
        crate::arch::x86_64::cpu_local::local(
            crate::arch::x86_64::cpu_local::CpuId::from_index(usermode::cpu_index()).unwrap()
        ).irq_enter();
        GsGuard { swapped, irq_active: true }
    }

    /// Continuation fatale d'une faute de page ring 3, apres abandon du
    /// peuplement. Les vraies IRQ gardent enter/exit et leur EOI.
    fn trappe_utilisateur(&mut self) {
        assert!(self.swapped && self.irq_active);
        debug_assert!(!x86_64::instructions::interrupts::are_enabled());
        crate::arch::x86_64::cpu_local::local(
            crate::arch::x86_64::cpu_local::CpuId::from_index(usermode::cpu_index()).unwrap()
        ).irq_context.quitte_trappe_utilisateur();
        self.irq_active = false;
    }
}

impl Drop for GsGuard {
    fn drop(&mut self) {
        // La faute utilisateur a pu rouvrir IF. Aucune IRQ CPL0 ne doit
        // arriver apres SWAPGS avec le GS utilisateur ; IRET restaure IF.
        x86_64::instructions::interrupts::disable();
        // A suspended handler may resume on another CPU. switch_context
        // restored this stack's depth there before allowing interrupts.
        if self.irq_active {
            crate::arch::x86_64::cpu_local::local(
                crate::arch::x86_64::cpu_local::CpuId::from_index(usermode::cpu_index()).unwrap()
            ).irq_exit();
        }
        if self.swapped {
            unsafe { crate::arch::x86_64::usermode::swapgs() };
        }
    }
}

/// Ce qu'une faute de page avait AU MOMENT ou elle est arrivee.
///
/// BOUCHAUD_FAUTE_CR2_A_L_ENTREE_V1 : CR2 etait relu ici, en fin de chemin.
/// Pour un #PF ring 3, le gestionnaire a entre-temps rouvert les
/// interruptions et peut avoir cede le coeur (`fault_retry_yield`) : une
/// autre faute sur ce coeur reecrit CR2. Integration fa387b28 :
/// `persist-course-probe`, trois fils « fautifs » a `printf_core+0` (un
/// `push` sur leur pile) avec `cr2=0x45` -- adresse qu'un `push` ne peut pas
/// toucher. Le chiffre publie n'etait pas celui de la faute.
#[derive(Clone, Copy)]
struct FautePage {
    adresse: u64,
    code: u64,
    issue: &'static str,
}

fn kill_faulting_task(reason: &str, signal: u32, stack: &InterruptStackFrame) -> ! {
    kill_faulting_task_avec(reason, signal, stack, None)
}

fn kill_faulting_task_avec(
    reason: &str,
    signal: u32,
    stack: &InterruptStackFrame,
    faute: Option<FautePage>,
) -> ! {
    // Chemin de faute FATALE : ce gestionnaire tue la tache fautive ou
    // panique. BOUCHAUD_FAUTE_SANS_BKL_V1 : il prenait le gros verrou « pour
    // la coherence du diagnostic ». Ce verrou ne gelait plus rien -- aucun
    // appel systeme ne le prend depuis le lot B9 -- et il avait un cout reel :
    // un coeur en faute pendant qu'un autre le tenait attendait avant meme de
    // pouvoir publier sa panique. Ce qu'il faut ici a ses propres gardes :
    // `exit_group` (lifecycle, lot B8), la console (son verrou borne), la
    // panique (`PANIC_GLOBAL`).
    // Pour un #PF : l'adresse lue a l'ENTREE du gestionnaire. Pour les autres
    // exceptions, CR2 ne decrit rien ; il est relu comme avant.
    let cr2 = match faute {
        Some(f) => f.adresse,
        None => x86_64::registers::control::Cr2::read_raw(),
    };
    crate::println!(
        "{} dans le programme utilisateur (rip={:#x}) : processus termine",
        reason,
        stack.instruction_pointer.as_u64()
    );
    serial_println!(
        "[cpu] {} en ring 3 : rip={:#x} rsp={:#x} cr2={:#x} flags={:#x}",
        reason,
        stack.instruction_pointer.as_u64(),
        stack.stack_pointer.as_u64(),
        cr2,
        stack.cpu_flags
    );
    // P18_SERVICE_GUARDIAN_V1. La sortie 139 seule ne distingue pas
    // une exception CPU d'un exit(139); conserver le vecteur et les registres.
    let pid = crate::kernel::task::try_current().map(|t| t.process.pid).unwrap_or(0);
    // BOUCHAUD_SYMBOLISE_FAUTES_V1 : `base=` (fin de ligne) rapporte le rip
    // a l'image PIE ; tools/ci/symbolise_fautes.py le lit ici d'abord.
    // Les champs du #PF viennent APRES `base=` : symbolise_fautes.py lit
    // `cr2=... base=...` dans cet ordre.
    match faute {
        Some(f) => crate::kernel::dmesg::log_fmt(format_args!(
            "PROCESS_FAULT pid={} reason={} rip={:#x} rsp={:#x} cr2={:#x} base={:#x} code={:#x} issue={} cr2_relu={:#x}",
            pid, reason, stack.instruction_pointer.as_u64(),
            stack.stack_pointer.as_u64(), cr2, crate::kernel::vmm::user_load_base(),
            f.code, f.issue, x86_64::registers::control::Cr2::read_raw())),
        None => crate::kernel::dmesg::log_fmt(format_args!(
            "PROCESS_FAULT pid={} reason={} rip={:#x} rsp={:#x} cr2={:#x} base={:#x}",
            pid, reason, stack.instruction_pointer.as_u64(),
            stack.stack_pointer.as_u64(), cr2, crate::kernel::vmm::user_load_base())),
    }
    faute_detail(pid, stack.instruction_pointer.as_u64());
    // BOUCHAUD_PILE_DE_FAUTE_V1 : le RIP seul nomme `ak_trap`, pas qui l'a
    // appele (run 37667817559 : Compositor, `ak_trap (??:?)`, rien d'autre).
    // Les adresses de retour sont sur la pile : on la balaie et on publie les
    // mots qui tombent dans l'image, que symbolise_fautes.py resout.
    pile_de_faute(pid, stack.stack_pointer.as_u64(), crate::kernel::vmm::user_load_base());
    crate::kernel::blackbox::processus_faute(
        pid, reason, stack.instruction_pointer.as_u64(),
        stack.stack_pointer.as_u64(), cr2);
    crate::platform::pc::ecran_faute::sort_exception_resolue();

    // BOUCHAUD_P19_FATAL_USER_IRQ_EXIT_V1
    // Les handlers `extern "x86-interrupt"` debutent avec IF=0. Apres un
    // #UD/#GP/#DE/#SS ring 3, on ne revient pas par iretq : `exit_group`
    // attend l'extinction des freres (`attend_extinction_freres` ->
    // `sleep_ticks_noyau` -> schedule), et l'ordonnanceur exige IF=1 : un
    // processus multi-fils emportait le noyau (`ordonnancement.rs`,
    // « commutation demandee interruptions coupees », faute-multifil-probe).
    // Le #PF utilisateur a deja cette remise en route (page_fault_handler).
    //
    // Pourquoi c'est sur ICI, et seulement pour une faute venue du ring 3 :
    // une exception venue du ring 3 est une trappe SYNCHRONE, comme un appel
    // systeme. Elle s'execute sur la pile noyau de la tache (RSP0 du TSS :
    // aucun de ces vecteurs n'a d'IST, `idt.rs`), GS est deja celui du noyau
    // (`GsGuard`), aucun verrou n'est tenu a ce point (la pile de faute et
    // le diagnostic sont acheves), et une IRQ qui arrive voit CPL0 : elle
    // traite ce contexte exactement comme un appel systeme en cours. Une
    // faute du NOYAU n'arrive jamais ici (ses appelants exigent `from_user`)
    // -- la condition le rend structurel, et `verifie-preemption-noyau.py` le
    // garde.
    if from_user(stack) {
        x86_64::instructions::interrupts::enable();
    }
    // BOUCHAUD_SIGNAL_DE_FAUTE_V1 : le signal que Linux delivre pour cette
    // exception (#UD SIGILL, #DE SIGFPE, #SS SIGBUS, #GP/#PF SIGSEGV), pas
    // SIGSEGV pour toutes : un parent (le navigateur pour ses services) lit
    // la cause dans `WTERMSIG`. Le code `128 + signal` reste celui des
    // journaux ; `wait4` lit la mort par signal sur son drapeau
    // (BOUCHAUD_STATUT_SORTIE_V1).
    crate::kernel::task::exit_group_par_signal(signal as i32)
}

/// Balaie au plus 8 Kio de pile utilisateur au-dessus de `rsp` et publie les
/// mots qui ressemblent a une adresse de code de l'image (le premier Gio
/// apres sa base) : `PROCESS_FAULT_PILE pid= base= adresses=`.
///
/// Lecture par les tables de pages du processus (`AddressSpace::read`) : ni
/// faute, ni lecture disque ; la premiere page absente arrete le balayage.
/// Heuristique assumee -- des valeurs de pointeurs de fonction peuvent s'y
/// glisser -- mais les adresses de retour y sont, dans l'ordre des appels.
/// BOUCHAUD_FAUTE_DETAIL_V1 : S1 (persist-course-probe `fa387b28`,
/// compta-stress-probe `ca968270`, CI TCG seulement) -- trois fils fautent au
/// meme `rip` (`printf_core+0`, un `push`) avec `cr2=0x45`, ce qu'un `push`
/// ne peut pas produire avec une pile saine. Le fil, sa base FS (le registre
/// ET la valeur rangee par l'ordonnanceur) et les octets de l'instruction
/// disent si la faute est mal attribuee (autre instruction, autre fil) ou si
/// l'etat du fil est abime (base TLS perdue a la commutation).
fn faute_detail(pid: u32, rip: u64) {
    let Some(tache) = crate::kernel::task::try_current() else { return };
    let mut octets = [0u8; 16];
    // Jusqu'a la fin de la page : la suivante peut ne pas exister. Un `rip`
    // hors de la moitie utilisateur (saut non canonique de
    // faute-noncanonique-probe) ne se lit pas : ni debordement, ni octet du
    // noyau dans le journal.
    let longueur = ((rip | 0xfff).saturating_add(1).saturating_sub(rip) as usize).min(octets.len());
    let lus = rip < 0x0000_8000_0000_0000
        && tache.process.mm.lock().space.read(rip, &mut octets[..longueur]);
    let mut insn = alloc::string::String::new();
    if lus {
        for o in &octets[..longueur] {
            let _ = core::fmt::Write::write_fmt(&mut insn, format_args!("{:02x}", o));
        }
    } else {
        insn.push('?');
    }
    crate::kernel::dmesg::log_fmt(format_args!(
        "PROCESS_FAULT_DETAIL pid={} tid={} cpu={} fs_base={:#x} fs_base_range={:#x} insn={}",
        pid, tache.tid, crate::arch::x86_64::usermode::cpu_index(),
        crate::arch::x86_64::usermode::fs_base(), tache.fs_base, insn,
    ));
}

fn pile_de_faute(pid: u32, rsp: u64, base: u64) {
    const OCTETS: u64 = 8192;
    const MAX: usize = 32;
    let Some(tache) = crate::kernel::task::try_current() else { return };
    let mut adresses = alloc::string::String::new();
    #[cfg(volume_rr)]
    let mut bibliotheques = alloc::string::String::new();
    let mut n = 0usize;
    let mut tampon = [0u8; 512];
    let mut adr = rsp & !7;
    let fin = adr.saturating_add(OCTETS);
    'balayage: while adr < fin {
        let fin_page = (adr | 0xfff).saturating_add(1).min(fin).min(adr.saturating_add(tampon.len() as u64));
        let longueur = (fin_page - adr) as usize;
        if !tache.process.mm.lock().space.read(adr, &mut tampon[..longueur]) {
            break;
        }
        for mot in tampon[..longueur].chunks_exact(8) {
            let v = u64::from_le_bytes([mot[0], mot[1], mot[2], mot[3], mot[4], mot[5], mot[6], mot[7]]);
            // Le premier Gio ne couvre pas les bibliothèques chargées par
            // musl. Résoudre seulement les projections exécutables connues.
            #[cfg(volume_rr)]
            if v >= base.saturating_add(0x4000_0000) && v < 0x0000_8000_0000_0000
                && bibliotheques.len() < 384
            {
                use crate::kernel::{vma, vmm};
                let zone = vma::trouve(&tache.process.mm.lock().promesses, v);
                if let Some(vma::Vma {
                    drapeaux, backing: vma::Backing::File { node, file_offset, mapping_start, .. }, ..
                }) = zone {
                    if drapeaux & (vmm::PTE_NO_EXEC | vmm::PTE_USER) == vmm::PTE_USER {
                        if let Some(nom) = crate::fs::ramfs::bibliotheque_rr(node) {
                            let off = file_offset.saturating_add(v.saturating_sub(mapping_start));
                            let _ = core::fmt::Write::write_fmt(&mut bibliotheques,
                                format_args!(" {}+{:#x}", nom, off));
                        }
                    }
                }
            }
            if v > base && v < base + 0x4000_0000 {
                if n > 0 {
                    adresses.push(',');
                }
                let _ = core::fmt::Write::write_fmt(&mut adresses, format_args!("{:#x}", v));
                n += 1;
                if n >= MAX {
                    break 'balayage;
                }
            }
        }
        adr = fin_page;
    }
    #[cfg(volume_rr)]
    if !bibliotheques.is_empty() {
        crate::kernel::dmesg::log_fmt(format_args!(
            "PROCESS_FAULT_LIBS pid={} offsets_fichier={}", pid, bibliotheques));
    }
    // L'image : un fils de `fork` n'a pas de PERF_EXEC_PRET a lui, mais il
    // porte le nom de l'image de son pere. `try_lock` : un chemin de faute ne
    // doit attendre personne -- mais un seul essai perdait la course contre
    // un pere qui lit ses fils dans `wait4` (KVM, os-primitives 37744591052,
    // 3e demarrage : image=?, pile non symbolisee). Quelques essais BORNES.
    let mut image = alloc::string::String::new();
    for _ in 0..4096 {
        if let Some(m) = tache.process.metadata.try_lock() {
            image = m.name.clone();
            break;
        }
        core::hint::spin_loop();
    }
    crate::kernel::dmesg::log_fmt(format_args!(
        "PROCESS_FAULT_PILE pid={} image={} base={:#x} rsp={:#x} adresses={}",
        pid, if image.is_empty() { "?" } else { image.as_str() }, base, rsp,
        if n == 0 { "-" } else { adresses.as_str() },
    ));
}

extern "x86-interrupt" fn general_protection_handler(stack: InterruptStackFrame, code: u64) {
    crate::platform::pc::ecran_faute::entre_exception(
        13, stack.instruction_pointer.as_u64(), code, None,
    );
    let _gs = GsGuard::enter(&stack);
    // Chemin de faute FATALE : ce gestionnaire tue la tache fautive ou
    // panique. BOUCHAUD_FAUTE_SANS_BKL_V1 : il prenait le gros verrou « pour
    // la coherence du diagnostic ». Ce verrou ne gelait plus rien -- aucun
    // appel systeme ne le prend depuis le lot B9 -- et il avait un cout reel :
    // un coeur en faute pendant qu'un autre le tenait attendait avant meme de
    // pouvoir publier sa panique. Ce qu'il faut ici a ses propres gardes :
    // `exit_group` (lifecycle, lot B8), la console (son verrou borne), la
    // panique (`PANIC_GLOBAL`).
    if from_user(&stack) && crate::kernel::task::in_user_task() {
        kill_faulting_task("faute de protection generale", crate::kernel::signal::SIGSEGV, &stack);
    }
    releve_faute_fatale("GENERAL PROTECTION FAULT", &stack, code);
    panic!("EXCEPTION: general protection fault (code {})\n{:#?}", code, stack);
}

// #UD ne pousse pas de code d'erreur. Le CS est a +8, et le premier
// registre sauvegarde complete directement la TrapFrame utilisateur.
core::arch::global_asm!(
    ".global bo_ud_entree",
    "bo_ud_entree:",
    "test qword ptr [rsp + 8], 3",
    "jz 2f",
    "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
    "push r8", "push r9", "push r10", "push r11",
    "push r12", "push r13", "push r14", "push r15",
    "mov rdi, rsp",
    "cld",
    "call {core}",
    "pop r15", "pop r14", "pop r13", "pop r12",
    "pop r11", "pop r10", "pop r9", "pop r8",
    "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
    "iretq",
    "2:",
    "jmp {ancien}",
    core = sym opcode_utilisateur,
    ancien = sym invalid_opcode_handler,
);

extern "C" {
    pub fn bo_ud_entree();
}

extern "C" fn opcode_utilisateur(regs: &mut crate::arch::x86_64::usermode::TrapFrame) {
    // SAFETY: les cinq mots a partir de RIP sont la trame empilee par le CPU.
    let stack = unsafe { core::ptr::read(&regs.rip as *const u64 as *const InterruptStackFrame) };
    opcode_invalide(stack, Some(regs));
}

extern "x86-interrupt" fn invalid_opcode_handler(stack: InterruptStackFrame) {
    opcode_invalide(stack, None);
}

fn opcode_invalide(stack: InterruptStackFrame, regs: Option<&mut crate::arch::x86_64::usermode::TrapFrame>) {
    crate::platform::pc::ecran_faute::entre_exception(
        6, stack.instruction_pointer.as_u64(), 0, None,
    );
    let _gs = GsGuard::enter(&stack);
    if from_user(&stack) && crate::kernel::task::in_user_task() {
        if let Some(r) = regs {
            const ILL_ILLOPN: i32 = 2;
            let rip = r.rip;
            if livre_faute(r, crate::kernel::signal::SIGILL, ILL_ILLOPN, rip) {
                crate::platform::pc::ecran_faute::sort_exception_resolue();
                return;
            }
        }
        kill_faulting_task("instruction illegale", crate::kernel::signal::SIGILL, &stack);
    }
    releve_faute_fatale("INVALID OPCODE", &stack, 0);
    panic!("EXCEPTION: instruction illegale\n{:#?}", stack);
}

extern "x86-interrupt" fn divide_error_handler(stack: InterruptStackFrame) {
    crate::platform::pc::ecran_faute::entre_exception(
        0, stack.instruction_pointer.as_u64(), 0, None,
    );
    let _gs = GsGuard::enter(&stack);
    // Chemin de faute FATALE : ce gestionnaire tue la tache fautive ou
    // panique. BOUCHAUD_FAUTE_SANS_BKL_V1 : il prenait le gros verrou « pour
    // la coherence du diagnostic ». Ce verrou ne gelait plus rien -- aucun
    // appel systeme ne le prend depuis le lot B9 -- et il avait un cout reel :
    // un coeur en faute pendant qu'un autre le tenait attendait avant meme de
    // pouvoir publier sa panique. Ce qu'il faut ici a ses propres gardes :
    // `exit_group` (lifecycle, lot B8), la console (son verrou borne), la
    // panique (`PANIC_GLOBAL`).
    if from_user(&stack) && crate::kernel::task::in_user_task() {
        kill_faulting_task("division par zero", crate::kernel::signal::SIGFPE, &stack);
    }
    releve_faute_fatale("DIVIDE ERROR", &stack, 0);
    panic!("EXCEPTION: division par zero\n{:#?}", stack);
}

extern "x86-interrupt" fn stack_segment_handler(stack: InterruptStackFrame, code: u64) {
    crate::platform::pc::ecran_faute::entre_exception(
        12, stack.instruction_pointer.as_u64(), code, None,
    );
    let _gs = GsGuard::enter(&stack);
    // Chemin de faute FATALE : ce gestionnaire tue la tache fautive ou
    // panique. BOUCHAUD_FAUTE_SANS_BKL_V1 : il prenait le gros verrou « pour
    // la coherence du diagnostic ». Ce verrou ne gelait plus rien -- aucun
    // appel systeme ne le prend depuis le lot B9 -- et il avait un cout reel :
    // un coeur en faute pendant qu'un autre le tenait attendait avant meme de
    // pouvoir publier sa panique. Ce qu'il faut ici a ses propres gardes :
    // `exit_group` (lifecycle, lot B8), la console (son verrou borne), la
    // panique (`PANIC_GLOBAL`).
    if from_user(&stack) && crate::kernel::task::in_user_task() {
        kill_faulting_task("faute de pile", crate::kernel::signal::SIGBUS, &stack);
    }
    releve_faute_fatale("STACK SEGMENT FAULT", &stack, code);
    panic!("EXCEPTION: faute de segment de pile (code {})", code);
}

/// Faute de page venue du NOYAU : le gestionnaire d'origine, inchange.
pub extern "x86-interrupt" fn page_fault_handler(
    stack: InterruptStackFrame,
    code: PageFaultErrorCode,
) {
    page_fault_corps(stack, code, None)
}

// BOUCHAUD_SIGSEGV_FAUTE_V1 : point d'entree du #PF. Une faute du noyau (CS ring 0)
// part telle quelle vers `page_fault_handler`. Une faute utilisateur sauvegarde les
// 15 registres generaux sous la forme d'une `TrapFrame` (le code d'erreur est
// echange avec rax : la trame est alors contigue avec celle du CPU), pour que le
// noyau puisse livrer SIGSEGV a un gestionnaire avec l'etat complet.
core::arch::global_asm!(
    ".global bo_pf_entree",
    "bo_pf_entree:",
    "test qword ptr [rsp + 16], 3",
    "jz 2f",
    "xchg rax, [rsp]",
    "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
    "push r8", "push r9", "push r10", "push r11",
    "push r12", "push r13", "push r14", "push r15",
    "mov rsi, rax",
    "mov rdi, rsp",
    "cld",
    "call {core}",
    "pop r15", "pop r14", "pop r13", "pop r12",
    "pop r11", "pop r10", "pop r9", "pop r8",
    "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx",
    "pop rax",
    "iretq",
    "2:",
    "jmp {ancien}",
    core = sym page_fault_utilisateur,
    ancien = sym page_fault_handler,
);

extern "C" {
    pub fn bo_pf_entree();
}

extern "C" fn page_fault_utilisateur(regs: &mut crate::arch::x86_64::usermode::TrapFrame, erreur: u64) {
    // SAFETY: `rip..ss` se suivent dans `TrapFrame` (repr(C)) comme dans la trame du
    // CPU ; `InterruptStackFrame` en est la copie de ces cinq mots.
    let stack: InterruptStackFrame =
        unsafe { core::ptr::read(&regs.rip as *const u64 as *const InterruptStackFrame) };
    page_fault_corps(stack, PageFaultErrorCode::from_bits_truncate(erreur), Some(regs))
}

/// Livre une faute synchrone au gestionnaire du processus si un existe et n'est pas masque
/// (comme Linux : sinon la faute est mortelle). `true` : la tache reprendra dans
/// le gestionnaire.
fn livre_faute(regs: &mut crate::arch::x86_64::usermode::TrapFrame, signal: u32, code: i32, addr: u64) -> bool {
    use crate::kernel::signal as sig;
    let process = crate::kernel::task::current_process();
    let fil = crate::kernel::task::current();
    let bloques = fil.masque_signaux.charge();
    let action = process.signals.lock().actions[signal as usize - 1];
    if action.handler == sig::SIG_DFL || action.handler == sig::SIG_IGN
        || bloques & (1 << (signal - 1)) != 0
    {
        return false;
    }
    if signal == sig::SIGSEGV {
        static LIVRES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
        if LIVRES.fetch_add(1, core::sync::atomic::Ordering::Relaxed) < 24 {
            crate::serial_println!(
                "[signal] SIGSEGV_LIVRE pid={} addr={:#x} rip={:#x} rsp={:#x} gestionnaire={:#x}",
                process.pid, addr, regs.rip, regs.rsp, action.handler
            );
        }
    }
    let info = sig::InfoSignal::faute(signal, code, addr);
    if !sig::deliver(regs, &info, &action, bloques, &mut crate::kernel::task::current_exclusif().pile_signaux) {
        return false;
    }
    let mut masque = bloques | action.mask;
    if action.flags & sig::SA_NODEFER == 0 {
        masque |= 1 << (signal - 1);
    }
    fil.masque_signaux.range(sig::SignalState::masque_permis(masque));
    if action.flags & sig::SA_RESETHAND != 0 {
        process.signals.lock().actions[signal as usize - 1] = Default::default();
    }
    true
}

fn page_fault_corps(
    stack: InterruptStackFrame,
    code: PageFaultErrorCode,
    mut regs: Option<&mut crate::arch::x86_64::usermode::TrapFrame>,
) {
    let mut _gs = GsGuard::enter(&stack);
    // BOUCHAUD_C66 : tout ce qui suit est du temps NOYAU. Sans cette
    // frontiere, l'attente d'une lecture ATA declenchee par une faute etait
    // comptee comme du calcul utilisateur -- et faisait lire `user_ms=92250
    // sys_ms=671` comme « limite par le CPU ». Voir `account_fault_enter`.
    let mur_avant_faute = crate::kernel::task::account_fault_enter();
    // BOUCHAUD_CR2_BRUT_V1 : `Cr2::read()` (x86_64 0.14) passe par
    // `VirtAddr::new`, qui PANIQUE sur une adresse non canonique. Le smoke
    // 37518121906 en est mort : `VirtAddrNotValid(0xffff413f021ee480)`
    // pendant une faute de WebContent (`in_kernel=false`) -- une faute d'un
    // programme utilisateur emportait le noyau. L'adresse est lue brute ;
    // une adresse qu'aucune projection ne couvre (non canonique comprise)
    // termine le programme fautif comme toute autre faute non resolue.
    let addr = x86_64::registers::control::Cr2::read_raw();
    crate::platform::pc::ecran_faute::entre_exception(
        14, stack.instruction_pointer.as_u64(), code.bits(), Some(addr),
    );
    let _site = crate::kernel::task::SiteIrq::enter(20, addr);
    crate::kernel::task::stall_pf_begin(addr);

    if from_user(&stack) {
        x86_64::instructions::interrupts::enable();
    }

    crate::kernel::task::stall_site_set(21, addr);
    // BOUCHAUD_COW_V1 : une ECRITURE sur une page presente en lecture seule
    // est d'abord une copie-a-l'ecriture possible. Resolue, la faute est
    // finie ; sinon elle suit son chemin habituel (et finit en SIGSEGV).
    if from_user(&stack)
        && crate::kernel::task::in_user_task()
        && code.contains(PageFaultErrorCode::PROTECTION_VIOLATION)
        && code.contains(PageFaultErrorCode::CAUSED_BY_WRITE)
        && crate::kernel::task::casse_cow_courant(addr) == crate::kernel::task::IssueCow::Resolue
    {
        crate::kernel::task::stall_pf_done(addr);
        crate::kernel::task::retire_current_if_zombie();
        crate::platform::pc::ecran_faute::sort_exception_resolue();
        crate::kernel::task::account_fault_exit(mur_avant_faute);
        return;
    }
    if from_user(&stack) && crate::kernel::task::in_user_task() {
        let mut retries = 0u32;
        let outcome = loop {
            // BOUCHAUD_PAGE_ZERO_V1 : une faute de LECTURE (ni ecriture ni
            // instruction) sur une page absente peut etre servie par la page
            // zero partagee.
            let lecture = !code.contains(PageFaultErrorCode::CAUSED_BY_WRITE)
                && !code.contains(PageFaultErrorCode::INSTRUCTION_FETCH);
            let outcome = if lecture && !code.contains(PageFaultErrorCode::PROTECTION_VIOLATION) {
                crate::kernel::task::peuple_en_lecture(addr)
            } else {
                crate::kernel::task::peuple_a_la_demande(
                    addr,
                    code.contains(PageFaultErrorCode::PROTECTION_VIOLATION),
                )
            };
            if outcome != crate::kernel::task::FaultOutcome::Retry {
                break outcome;
            }
            retries = retries.wrapping_add(1);
            if retries % 8 == 0 {
                crate::kernel::task::fault_retry_yield();
            } else {
                core::hint::spin_loop();
            }
        };
        crate::kernel::task::fault_retry_chain_complete(retries as u64);

        if outcome == crate::kernel::task::FaultOutcome::Resolved {
            crate::kernel::task::stall_pf_done(addr);
            // `retire_current_if_zombie` prend elle-meme ce qu'il lui faut, et
            // seulement lorsqu'une retraite est reellement demandee -- ce qui
            // est faux presque toujours. L'envelopper ici prenait le gros
            // verrou sur le chemin NORMAL d'une faute de page resolue, c'est-a-
            // dire a chaque page peuplee a la demande.
            crate::kernel::task::retire_current_if_zombie();
            crate::platform::pc::ecran_faute::sort_exception_resolue();
            crate::kernel::task::account_fault_exit(mur_avant_faute);
            return;
        }

        if outcome == crate::kernel::task::FaultOutcome::Retired {
            crate::kernel::task::retire_current_if_zombie();
        }

        // Faute fatale mais le programme a un gestionnaire SIGSEGV (JVM : detection des
        // references nulles) : on le lui livre et on reprend dans son gestionnaire.
        if let Some(r) = regs.as_deref_mut() {
            const SEGV_MAPERR: i32 = 1;
            if outcome != crate::kernel::task::FaultOutcome::Retired
                && livre_faute(r, crate::kernel::signal::SIGSEGV, SEGV_MAPERR, addr)
            {
                crate::kernel::task::stall_pf_done(addr);
                crate::kernel::task::retire_current_if_zombie();
                crate::platform::pc::ecran_faute::sort_exception_resolue();
                crate::kernel::task::account_fault_exit(mur_avant_faute);
                return;
            }
        }

        // Le peuplement est fini et cette continuation ne revient jamais
        // en ring 3. Autoriser la contre-pression des diagnostics, hors VMM.
        // Garder le contexte historique pendant les fautes resolubles : son
        // elargissement reste non qualifie (persist-course intermittent).
        x86_64::instructions::interrupts::without_interrupts(|| _gs.trappe_utilisateur());
        crate::kernel::task::stall_pf_fail(addr);
        crate::kernel::task::log_fault_mapping(addr);
        crate::println!(
            "faute de page utilisateur @ {:#x} ({:?})",
            addr,
            code
        );
        // Pas de `account_fault_exit` ici : `kill_faulting_task` ne rend pas
        // la main. `install()` reecrira `COMPTA_EN_NOYAU` depuis le
        // `in_kernel` de la tache entrante a la prochaine commutation.
        let issue = match outcome {
            crate::kernel::task::FaultOutcome::Invalid => "invalide",
            crate::kernel::task::FaultOutcome::IoError => "erreur_es",
            crate::kernel::task::FaultOutcome::Retired => "retiree",
            crate::kernel::task::FaultOutcome::Retry => "reessai",
            crate::kernel::task::FaultOutcome::Resolved => "resolue",
        };
        kill_faulting_task_avec(
            "faute de page",
            crate::kernel::signal::SIGSEGV,
            &stack,
            Some(FautePage { adresse: addr, code: code.bits(), issue }),
        );
    }

    serial_println!("[cpu] page fault @ {:#x} code {:?}", addr, code);
    releve_faute_fatale("PAGE FAULT", &stack, code.bits());
    panic!(
        "EXCEPTION: page fault @ {:#x}\ncode: {:?}\n{:#?}",
        addr, code, stack
    );
}

extern "x86-interrupt" fn tlb_shootdown_interrupt_handler(stack: InterruptStackFrame) {
    smp::note_premiere_irq(smp::TLB_SHOOTDOWN_VECTOR, stack.instruction_pointer.as_u64(), stack.stack_pointer.as_u64());
    let _gs = GsGuard::enter(&stack);
    smp::handle_tlb_shootdown();
}
