// --- Changement de contexte --------------------------------------------------

unsafe fn switch_context(from: *mut u64, to: u64) {
    use crate::arch::x86_64::cpu_local::{self, CpuId};
    let enabled = interrupts::are_enabled();
    interrupts::disable();
    let depth = cpu_local::local(CpuId::from_index(local_cpu()).unwrap()).irq_context.suspend();
    // depth and IF are saved on the outgoing stack. The raw frame always
    // saves IF=0: no interrupt may observe the incoming stack before restore.
    switch_context_raw(from, to);
    cpu_local::local(CpuId::from_index(local_cpu()).unwrap()).irq_context.restore(depth);
    if enabled { interrupts::enable(); }
}

#[unsafe(naked)]
unsafe extern "C" fn switch_context_raw(from: *mut u64, to: u64) {
    core::arch::naked_asm!(
        "pushfq", "push r15", "push r14", "push r13", "push r12", "push rbx", "push rbp",
        "mov [rdi], rsp", "mov rsp, rsi",
        "pop rbp", "pop rbx", "pop r12", "pop r13", "pop r14", "pop r15", "popfq", "ret",
    )
}

extern "C" fn task_trampoline() -> ! {
    let frame = {
        complete_switch_handoff();
        // BOUCHAUD_CYCLE_DE_VIE_V1 : un fil condamne avant d'avoir jamais
        // tourne (clone pendant un exit_group) n'entre pas en espace
        // utilisateur. C'est sa premiere frontiere.
        if current().condamnee.est_condamnee() {
            meurt_a_la_frontiere();
        }
        // `install` ecrit la trame de la tache : contenu prive, acces exclusif.
        let mut task = current_exclusif();
        install(&mut task);
        task.frame
    };
    unsafe { usermode::resume_usermode(&frame) }
}

extern "C" fn kernel_task_trampoline() -> ! {
    crate::platform::pc::ecran_faute::point_silencieux("fil-noyau-trampoline");
    complete_switch_handoff();
    let entree = {
        let mut task = current_exclusif();
        task.fresh = false;
        task.entree_noyau.expect("task: fil noyau sans point d'entree")
    };
    entree()
}

/// Piles noyau trouvees corrompues. Zero est l'invariant.
static PILES_CORROMPUES: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// Nombre de debordements de pile noyau detectes depuis le demarrage.
pub fn piles_corrompues() -> u64 {
    PILES_CORROMPUES.load(core::sync::atomic::Ordering::Relaxed)
}

/// Verifie le haut de la page de garde d'une tache qu'on remet sur un coeur.
///
/// # Pourquoi ici, et pourquoi c'est assez
///
/// `install` est l'entonnoir : toute tache qui reprend un coeur y passe. Un
/// debordement survenu pendant son quantum precedent est donc vu au plus tard
/// a sa prochaine election -- avant qu'elle ne recommence a ecrire.
///
/// Le controle coute huit lectures. C'est negligeable face a un changement de
/// contexte, qui recharge CR3, le TSS, FS_BASE et l'etat FPU.
///
/// La panique est deliberee. Une pile noyau qui a deborde a DEJA ecrit dans le
/// tas voisin ; continuer reviendrait a propager une corruption dont le
/// symptome apparaitra ailleurs, dans un sous-systeme sans rapport. L'ecran de
/// faute GOP porte le releve, et le journal nomme la tache.
#[inline]
fn verifie_le_canari(task: &Task) {
    if task.pile_intacte() {
        return;
    }
    PILES_CORROMPUES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    // La page entiere n'est relue qu'ICI, une fois la rupture constatee : la
    // profondeur atteinte distingue « quelques centaines d'octets de trop »
    // d'un `RSP` qui s'est perdu, et ces deux-la ne se cherchent pas au meme
    // endroit.
    let profondeur = task.profondeur_dans_la_garde();
    crate::serial_println!(
        "BOUCHAUD_PILE_NOYAU_DEBORDEE tid={} pid={} base={:#x} sommet={:#x} taille={} garde_entamee={} garde={}",
        task.tid,
        task.process.pid,
        task.kstack_base(),
        task.kstack_top,
        task.kstack_top - task.kstack_base(),
        profondeur,
        GARDE_PILE,
    );
    panic!(
        "pile noyau debordee : tid={} pid={} base={:#x} garde_entamee={}",
        task.tid, task.process.pid, task.kstack_base(), profondeur
    );
}

fn install(task: &mut Task) {
    verifie_le_canari(task);
    unsafe {
        set_current_is_kernel(task.noyau);
        set_current_profil(
            task.latency_sensitive.charge(),
            task.priorite.charge() == Priorite::Interactive,
            crate::kernel::timer::monotonic_ns(),
        );
        *CURRENT_PROCESS[local_cpu()].lock() = if task.noyau { None } else { Some(Arc::clone(&task.process)) };
        if !task.noyau {
            debug_assert_eq!(
                current_process_local().map(|process| process.pid), Some(task.process.pid),
                "task: stale CPU-local current Process after install"
            );
        }
        if task.noyau { crate::kernel::vmm::activate_kernel(); }
        else { task.process.mm.activate(); }
        usermode::set_kernel_stack(task.kstack_top);
        usermode::set_fs_base(task.fs_base);
        if !task.noyau { usermode::pose_gs_programme(task.gs_base); }
        crate::arch::x86_64::frequence::applique_plafond(local_cpu(), task.process.plafond.load(Ordering::Relaxed));
        usermode::per_cpu().current = task.tid as u64;
        PID_LOCAL[local_cpu()].store(task.process.pid as u64, Ordering::Relaxed);
        usermode::restaure_vecteurs(task.fpu_ptr() as *const u8);

        // BOUCHAUD_C55_LES_QUARANTE_TROIS_SECONDES
        //
        // `install` est le point de passage UNIQUE : ses six appelants y
        // passent, et c'est ici que `fresh` tombe. La premiere version posait
        // la sonde dans `task_trampoline`, qui lit `fresh` APRES que
        // `switch_to` l'a deja efface -- elle ne tirait jamais.
        //
        // Cette borne separe « l'enfant attend un coeur » de « l'enfant
        // travaille ». Sans elle, les 43,4 s entre le retour du `fork` chez le
        // pere et l'entree dans `execve` chez le fils restent un seul bloc.
        //
        // `task.process.pid` et non `current_process_local()` : on tient deja
        // le garde exclusif de la tache, et reprendre le verrou du processus
        // ici serait une reentrance sur un chemin de commutation.
        if task.fresh && !task.noyau {
            crate::kernel::dmesg::log_fmt(format_args!(
                "CHILD_AFTER_FORK t={} pid={} tid={}",
                crate::kernel::timer::monotonic_ms(),
                task.process.pid,
                task.tid,
            ));
        }
        task.fresh = false;
    }
}

#[inline]
fn deactivate_task_space(task: &Task, cpu_id: usize) {
    if !task.noyau { task.process.mm.mark_inactive(cpu_id); }
}

/// BOUCHAUD_CR3_MEME_ESPACE_V1 -- quitter `from` pour `to` sans quitter son
/// espace d'adressage : deux fils du MEME processus, dont l'espace courant
/// est celui que ce coeur execute. Le coeur reste alors marque actif (les
/// shootdowns continuent de le viser) et `install` ne recharge pas CR3.
/// Sinon : la sortie habituelle de l'espace.
#[inline]
fn quitte_espace(from: &Task, to: &Task, cpu_id: usize) {
    let garde = !from.noyau
        && !to.noyau
        && Arc::ptr_eq(&from.process, &to.process)
        && from.process.mm.reste_charge_ici(cpu_id);
    if garde {
        crate::kernel::vmm::ESPACES_GARDES.fetch_add(1, Ordering::Relaxed);
    } else {
        deactivate_task_space(from, cpu_id);
    }
}

#[inline]
fn mark_task_running(task: &mut Task, cpu_id: usize) {
    assert_eq!(
        task.on_cpu.compare_exchange(-1, cpu_id as i8),
        Ok(-1),
        "task: tentative de double execution tid={} on_cpu={}",
        task.tid,
        task.on_cpu,
    );
    finalise_task_running(task, cpu_id);
}

/// Finalise les donnees privees apres une revendication CAS deja acquise par
/// `pick_next` (ou par `mark_task_running` pour les lancements noyau legacy).
fn finalise_task_running(task: &mut Task, cpu_id: usize) {
    let now = crate::kernel::timer::monotonic_ns();
    assert_eq!(
        task.on_cpu,
        cpu_id as i8,
        "task: finalisation sans propriete CPU tid={}",
        task.tid,
    );
    assert!(!task.switching_out.charge(),
        "task: tentative de reprendre une tache dont la passation n'est pas terminee tid={}", task.tid);
    debug_assert_eq!(task.last_account_ns, 0,
        "task: cursor CPU encore arme hors CPU tid={}", task.tid);

    if task.ready_since_ns != 0 {
        // BOUCHAUD_ATTENTE_INTERACTIVE_V1 : `install` n'a pas encore tourne,
        // CURRENT_IS_KERNEL designe l'occupant PRECEDENT de ce coeur.
        if task.priorite == Priorite::Interactive && !task.noyau {
            note_attente_interactive(
                now.saturating_sub(task.ready_since_ns.charge()),
                CURRENT_IS_KERNEL[cpu_id].load(Ordering::Acquire),
                CURRENT[cpu_id].load(Ordering::Acquire),
                cpu_id,
                task.file_au_pret.charge() as usize != cpu_id,
                crate::kernel::attribution_reveil::battements(cpu_id)
                    .saturating_sub(task.battements_au_pret.charge()),
            );
        }
        // BOUCHAUD_PREUVE_HOTE_V1 : toute attente pret -> elu, cumulee.
        task.comptes_fil.note_pret(now.saturating_sub(task.ready_since_ns.charge()));
        crate::kernel::scheduler::latency::record_attribue(
            now.saturating_sub(task.ready_since_ns.charge()),
            task.priorite == Priorite::Interactive,
            task.tid as u64,
            task.process.pid as u64,
            cpu_id,
            now,
        );
        // BOUCHAUD_IPC_ATTRIBUTION_V1 : copie pour l'attente native qui
        // reprend (lecture seule plus loin, jamais ici).
        task.ipc_file_ns.range(task.ready_since_ns.charge());
        task.ipc_elu_ns.range(now);
        task.ready_since_ns.range(0);
    }
    // BOUCHAUD_ATTRIBUTION_REVEIL_V1 : pret -> elu.
    if task.reveil_pret_ns != 0 && task.reveil_elu_ns == 0 {
        task.reveil_elu_ns.range(now);
    }

    if task.last_cpu != u8::MAX && task.last_cpu.charge() as usize != cpu_id {
        CPU_MIGRATIONS[cpu_id].fetch_add(1, Ordering::Relaxed);
        task.migrations.range(task.migrations.charge().saturating_add(1));
        task.last_migration_ns.range(now);
        if let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu_id) {
            crate::arch::x86_64::cpu_local::local(id).note_migration();
        }
    }
    // BOUCHAUD_P0_REVEIL_CIBLE_V1
    //
    // La demande ciblee a obtenu ce qu'elle voulait : une election sur ce
    // coeur. Elle est rendue ICI et non au moment ou elle est accordee, pour
    // qu'un refus -- verrou tenu, IRQ imbriquee -- laisse la demande pendante
    // et que le balayage de quantum la reexpedie. La rendre au refus rendrait
    // la tache invisible jusqu'a son prochain reveil, qui n'arrivera pas :
    // elle attend d'etre elue pour se rendormir.
    crate::kernel::scheduler::preempt::rend_demande_ciblee();
    task.last_cpu.range(cpu_id as u8);
    task.runq_cpu.range(cpu_id as u8);
    task.switching_out.range(false);
    // BOUCHAUD_COMPTA_SEQLOCK_V1 : le curseur ET le bloc par CPU s'arment
    // sous la sequence -- un lecteur qui voit le curseur arme lit le bloc.
    arme_tranche_comptable(task, ARMEMENT_ELECTION);
    task.context_switches.range(task.context_switches.charge().saturating_add(1));
    // BOUCHAUD_CYCLE_DE_VIE_V1 : une tache condamnee pendant qu'elle etait en
    // file doit mourir a sa premiere frontiere sur ce coeur.
    RETRAITE_DEMANDEE[cpu_id].store(
        task.state == TaskState::Zombie || task.condamnee.est_condamnee(),
        Ordering::Release,
    );
}
