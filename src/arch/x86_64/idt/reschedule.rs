// Reschedule IPI handler V8.
//
// The AP behaviour remains direct. If CPU0 ever receives a reschedule IPI while
// it was running userland, the same BSP-defer policy applies.

extern "x86-interrupt" fn reschedule_interrupt_handler(stack: InterruptStackFrame) {
    let entree_tsc = crate::arch::x86_64::cpu::rdtsc();
    smp::note_premiere_irq(smp::RESCHEDULE_VECTOR, stack.instruction_pointer.as_u64(), stack.stack_pointer.as_u64());
    let _gs = GsGuard::enter(&stack);
    // BOUCHAUD_ATTRIBUTION_REVEIL_V1 : section masquee du quantum / de l'IPI.
    let cpu_mesure = crate::arch::x86_64::usermode::cpu_index();
    crate::kernel::attribution_reveil::entree_irq(cpu_mesure, entree_tsc);
    let _sortie_mesuree = SortieIrqMesuree { vecteur: smp::RESCHEDULE_VECTOR };
    // BOUCHAUD_TIMER_DEUX_MODES_V1
    //
    // Meme frontiere que pour IRQ0, et pour la meme raison : tout ce qui suit
    // suppose une tache courante. Un IPI de replanification arrive avant
    // l'activation du scheduler n'a rien a replanifier -- il ne doit
    // qu'acquitter.
    if !politique_vecteurs::timer_runtime_pret(
        smp::bootstrap_in_progress(),
        smp::scheduler_enabled(),
    ) {
        smp::eoi_local();
        return;
    }
    let interrupted_user = from_user(&stack);
    // BOUCHAUD_FREQUENCE_EFFECTIVE_V1 : les coeurs secondaires n'ont pas IRQ0.
    crate::arch::x86_64::frequence::echantillonne(cpu_mesure, entree_tsc);
    crate::kernel::task::stall_ipi_observe(
        stack.instruction_pointer.as_u64(),
        interrupted_user,
    );
    // BOUCHAUD_SONDE_GEL_V1 : rangement en RAM, aucune impression.
    crate::kernel::task::sonde_gel_tic(
        stack.instruction_pointer.as_u64(),
        interrupted_user,
        crate::kernel::task::GEL_SOURCE_QUANTUM,
    );
    smp::eoi_local();
    // BOUCHAUD_REVEIL_PRECIS_V1, diagnostic : classer l'interruption AVANT
    // que le quantum ne remplace l'echeance armee.
    smp::note_entree_vecteur_local(entree_tsc);
    // BOUCHAUD_REVEIL_PRECIS_OCCUPE_V1 : classe AVANT tout rearmement. Un tir
    // anticipe (sommeil interactif, quantum non echu) ne met pas fin au
    // quantum : ni nouveau quantum, ni temps impute, ni rotation sans demande.
    let mut anticipe = smp::tir_anticipe(entree_tsc);
    // Publish due sleepers BEFORE rearming and evaluating targeted kernel
    // preemption. Rearming an unserved deadline generated repeated early
    // IRQs while the kernel occupant had no ready candidate to preempt for.
    crate::kernel::task::sert_echeances_au_vecteur_local();
    if smp::local_scheduler_timer_enabled() {
        if anticipe {
            // P13_QUANTUM_ECHU_PENDANT_TIR_V1 : un quantum echu depuis
            // l'entree est remplace par un neuf -- c'est alors une fin de
            // quantum (imputation, battement, rotation), pas un tir anticipe.
            anticipe = smp::rearme_reste_du_quantum();
        } else {
            smp::arm_local_scheduler_timer();
        }
    }
    // BOUCHAUD_ATTRIBUTION_REVEIL_V2 : le battement du quantum local ; une
    // absence au-dela de sa periode est journalisee.
    if !anticipe {
        crate::kernel::attribution_reveil::note_quantum(
            cpu_mesure,
            crate::kernel::timer::monotonic_ns(),
            entree_tsc,
            smp::SCHED_QUANTUM_TICKS * 1_000_000,
            crate::kernel::timer::cycles_par_ms(),
            crate::kernel::vol_hote::vole_ns(cpu_mesure),
            crate::kernel::task::courant_imputable(cpu_mesure),
        );
    }

    let mut preempt_now = false;
    let mut preempt_ciblee = false;
    {
        let _site = crate::kernel::task::SiteIrq::enter(30, 0);
        crate::kernel::task::stall_site_set(31, 0);

        // UN COEUR QUI DORT NE CONSOMME LE TEMPS DE PERSONNE.
        //
        // Ce vecteur ne servait qu'aux IPI de reschedule, rares et toujours
        // envoyes a un coeur qu'on veut voir travailler. Depuis que le timer
        // local y tire A CHAQUE QUANTUM, il atteint aussi un coeur arrete sur
        // `hlt` -- et il imputait alors `SCHED_QUANTUM_TICKS` a la tache
        // installee, qui dort dans un appel bloquant.
        //
        // Quatre millisecondes imputees par quatre millisecondes ecoulees :
        // une attente de cinq secondes sans rien faire se comptait cinq
        // secondes de processeur. `dns-probe` CAS 3 le mesure en comparant
        // deux horloges, et c'est ainsi que le defaut s'est vu :
        // `cpu_ms=5025` pour `mur_ms=5002`.
        //
        // Le handler du PIT posait deja la garde -- `if !idle` -- et c'est la
        // meme ici. Le drapeau est encore vrai pendant le handler : il n'est
        // rendu qu'apres le retour du `hlt`.
        if !anticipe && !crate::arch::x86_64::cpu::is_idle(
            crate::arch::x86_64::cpu::hardware_cpu_index(),
        ) {
            crate::kernel::task::echantillonne_quantum(
                interrupted_user,
                smp::SCHED_QUANTUM_TICKS,
            );
        }

        // BOUCHAUD_VEILLE_ATTENTE_VIVE_V1 : les AP veillent aussi -- c'est
        // ce qui voit un coeur zero pris.
        crate::kernel::task::veille_attentes_vives();
        // P13_REVEIL_COEUR_MUET_V2 : un coeur vivant reloge les taches pretes en
        // file sur un coeur muet ; une lecture par coeur dans le cas courant.
        crate::kernel::task::secours_coeurs_muets();

        // Un tir precis avant le quantum peut seulement reveiller la tache
        // deja installee, sans publier de candidat. En contexte noyau, il
        // ne doit pas fabriquer need_resched : cela imposait une election
        // au retour du sommeil/appel, meme sans demande de la politique.
        // Conserver toute demande existante et une echeance encore due
        // (scan refuse sous verrou). Le chemin ring 3 reste aussi ouvert
        // pour retirer une tache condamnee avant son test anticipe.
        let reelection = !anticipe
            || crate::kernel::scheduler::preempt::pending()
            || crate::kernel::scheduler::preempt::demande_ciblee_pendante()
            || crate::kernel::task::prochaine_echeance_ns() <= crate::kernel::timer::monotonic_ns();
        if crate::kernel::task::in_user_task() && (interrupted_user || reelection) {
            if interrupted_user {
                preempt_now = true;
            } else if !crate::kernel::task::current_is_kernel_task() {
                crate::kernel::task::note_renonce_battement_local(crate::kernel::task::RENONCE_DIFFEREE_APPEL);
                crate::kernel::task::request_deferred_preempt();
            } else if crate::kernel::scheduler::preempt::accorde_preemption_noyau() {
                // BOUCHAUD_P0_REVEIL_CIBLE_V1 -- LA DEUXIEME EXCLUSION
                //
                // Cette branche n'existait pas. Quand l'IPI interrompait une
                // tache NOYAU, le gestionnaire ne faisait RIEN : ni
                // commutation, ni meme demande differee. Le reveil tombait,
                // sans compteur et sans trace.
                //
                // Il ne suffisait pas de poser `request_deferred_preempt` :
                // un fil noyau n'atteint aucun point sur -- les huit sites
                // existants sont tous sur le chemin des appels systeme --, et
                // la demande serait restee pendante pour toujours.
                //
                // `accorde_preemption_noyau` n'ouvre ce chemin que pour une
                // demande CIBLEE, posee par la politique de reveil pour une
                // tache qui declare `latency_sensitive` et qui est restee sous
                // son budget, et seulement quand le contexte est verifie sur :
                // aucun verrou, aucune section rangee, aucune IRQ imbriquee.
                //
                // `preempt_from_irq` ne lit rien de la tache sortante que
                // `switch_to` ne lise aussi. Commuter un fil noyau depuis une
                // IRQ, ces conditions verifiees, est la MEME operation que le
                // `schedule()` qu'il appelle lui-meme a chaque milliseconde
                // dans `sleep_ticks`.
                preempt_now = true;
                preempt_ciblee = true;
            } else {
                crate::kernel::task::note_renonce_battement_local(crate::kernel::task::RENONCE_DIFFEREE_FIL_NOYAU);
                crate::kernel::task::request_deferred_preempt();
            }
        }
    }

    if preempt_now {
        dispatch_irq_preempt_anticipe(PREEMPT_SOURCE_RESCHEDULE, preempt_ciblee, anticipe);
    }
}
