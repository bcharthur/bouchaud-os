// Les signaux d'un programme qui calcule, livres au retour d'interruption.
//
// Un signal n'etait livre qu'en fin d'appel systeme. Un fil qui n'en fait aucun
// ne recevait donc jamais le sien : `pthread_cancel` d'une boucle attendait pour
// toujours (libc-test, figee), SIGTERM ne terminait pas un programme fige.
//
// L'horloge et l'IPI de replanification sont les deux interruptions qui
// atteignent tout coeur occupe. Prises en ring 3, elles sauvent les quinze
// registres generaux sous la forme d'une `TrapFrame`, exactement comme `#PF`
// (`exceptions.rs`), pour qu'un gestionnaire puisse etre installe avec l'etat
// complet. Prises en ring 0, elles suivent le chemin ordinaire.

macro_rules! entree_avec_registres {
    ($nom:ident, $utilisateur:ident, $noyau:ident, $corps:ident) => {
        core::arch::global_asm!(
            concat!(".global ", stringify!($nom)),
            concat!(stringify!($nom), ":"),
            "test qword ptr [rsp + 8], 3",
            "jz 2f",
            "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
            "push r8", "push r9", "push r10", "push r11",
            "push r12", "push r13", "push r14", "push r15",
            "mov rdi, rsp",
            "cld",
            "call {utilisateur}",
            "pop r15", "pop r14", "pop r13", "pop r12",
            "pop r11", "pop r10", "pop r9", "pop r8",
            "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
            "iretq",
            "2:",
            "jmp {noyau}",
            utilisateur = sym $utilisateur,
            noyau = sym $noyau,
        );
        extern "C" {
            fn $nom();
        }
        extern "x86-interrupt" fn $noyau(stack: InterruptStackFrame) {
            $corps(stack)
        }
        extern "C" fn $utilisateur(regs: &mut usermode::TrapFrame) {
            // SAFETY: `rip..ss` est la trame empilee par le CPU, dans le meme ordre.
            $corps(unsafe { core::ptr::read(&regs.rip as *const u64 as *const InterruptStackFrame) });
            livre_signaux_au_retour(regs);
        }
    };
}

entree_avec_registres!(bo_minuteur_entree, minuteur_utilisateur, minuteur_noyau, timer_interrupt_handler);
entree_avec_registres!(bo_replanifie_entree, replanifie_utilisateur, replanifie_noyau, reschedule_interrupt_handler);

/// L'interruption est acquittee et sa profondeur rendue : la tache courante est
/// celle que `regs` decrit, eventuellement reelue sur un autre coeur. Avec un
/// signal a livrer, ou une veille qui commence, c'est une fin d'appel systeme
/// comme une autre.
fn livre_signaux_au_retour(regs: &mut usermode::TrapFrame) {
    debug_assert!(!x86_64::instructions::interrupts::are_enabled());
    // SAFETY: IF est coupe et le GS actif est celui du programme ; les deux
    // echanges s'encadrent.
    unsafe { usermode::swapgs() };
    if smp::scheduler_enabled()
        && crate::kernel::task::doit_geler() | crate::kernel::task::signal_pending() {
        x86_64::instructions::interrupts::enable();
        let avant = crate::kernel::task::account_fault_enter();
        crate::kernel::task::entre_appel_systeme();
        crate::kernel::abi::proc::deliver_pending(regs);
        crate::kernel::task::point_de_gel();
        crate::kernel::task::sort_appel_systeme();
        crate::kernel::task::account_fault_exit(avant);
        crate::kernel::task::retire_current_if_zombie();
        x86_64::instructions::interrupts::disable();
    }
    unsafe { usermode::swapgs() };
}
