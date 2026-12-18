// PIT handler V8 + P0-NG1 deferred kernel preemption request.

// BOUCHAUD_TIMER_NG_BALANCED_V2
//
// Variante compatible TRIGKEY BLACKBOX.
// Les reveils restent actifs a chaque tick sur CPU0 pour garder le bureau
// fluide, tandis que les scans/diagnostics lourds sont exclus du hard IRQ BSP
// lorsque plusieurs CPU sont réellement disponibles.
/// BOUCHAUD_ATTRIBUTION_REVEIL_V1 : a la sortie du gestionnaire (tous ses
/// chemins, commutation comprise), la section masquee depuis la derniere
/// entree d'interruption SUR LE COEUR OU L'ON SORT.
///
/// Le coeur est lu A LA SORTIE, pas a l'entree : un gestionnaire qui a
/// commute ne reprend que lorsque sa tache est reelue -- peut-etre sur un
/// autre coeur. Le coeur de l'entree designerait alors l'emplacement d'un
/// autre coeur, et la duree serait fausse (vu en endurance SMP8 : 10 ms
/// « masquees » imputees au quantum).
struct SortieIrqMesuree {
    vecteur: u8,
}

impl Drop for SortieIrqMesuree {
    fn drop(&mut self) {
        crate::kernel::attribution_reveil::sortie_irq(
            crate::arch::x86_64::usermode::cpu_index(),
            crate::arch::x86_64::cpu::rdtsc(),
            self.vecteur,
            crate::kernel::timer::cycles_par_ms(),
        );
    }
}

/// P13_REVEIL_COEUR_MUET_V3 -- RAFALE DE TICS DE RATTRAPAGE DU PIT.
///
/// Apres une longue section masquee du BSP (3 s au banc, un vCPU retire par
/// l'hote), le PIT -- seul a battre sur le BSP -- livre les tics perdus les
/// uns apres les autres : sous KVM (`kvm-pit`, politique `delay` par defaut)
/// plus de 3 000 interruptions CONSECUTIVES (mesure : `tics_rafale=3100..3300`
/// sur 3 000 ms masquees). Meme court-circuite, chaque tic coute 5 a 25 us
/// d'entree/sortie de VM : le coeur zero restait 5 a 100 ms en IRQ, et tout ce
/// qui l'attendait derriere (fils noyau historiques, tous epingles au BSP)
/// reprenait d'autant plus tard ; les AP, sans PIT, reprenaient en 20 us.
///
/// Un tic arrive a moins du huitieme de sa periode du precedent n'est pas un
/// battement : c'est un tic du passe. Il n'avance que l'horloge. Des la
/// `RAFALE_PURGE`-ieme, le noyau reprogramme le PIT -- ce qui jette les tics
/// en retard de l'hote -- et ajoute lui-meme au compteur ceux qu'il n'a pas
/// rejoues (l'ecart mesure avant la rafale), pour que `ticks()` reste juste.
static DERNIERE_ENTREE_PIT_TSC: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static RAFALE_CONSECUTIVE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static TICS_PERDUS_AVANT_RAFALE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static TICS_RAFALE_PIT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static PURGES_PIT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
const RAFALE_PURGE: u64 = 8;

/// `true` si l'entree a `entree_tsc` est un tic de rattrapage.
#[inline]
pub fn tic_de_rafale(precedente_tsc: u64, entree_tsc: u64, cycles_par_ms: u64) -> bool {
    precedente_tsc != 0 && cycles_par_ms >= 8 && entree_tsc.wrapping_sub(precedente_tsc) < cycles_par_ms / 8
}

/// Tics perdus entre deux entrees a cadence normale (`0` sous 50 ms d'ecart).
#[inline]
pub fn tics_perdus(precedente_tsc: u64, entree_tsc: u64, cycles_par_ms: u64) -> u64 {
    if precedente_tsc == 0 || cycles_par_ms == 0 {
        return 0;
    }
    let ecart = entree_tsc.wrapping_sub(precedente_tsc);
    if ecart < cycles_par_ms.saturating_mul(50) { 0 } else { (ecart / cycles_par_ms).saturating_sub(1) }
}

extern "x86-interrupt" fn timer_interrupt_handler(stack: InterruptStackFrame) {
    let entree_tsc = crate::arch::x86_64::cpu::rdtsc();
    smp::note_premiere_irq(InterruptIndex::Timer.as_u8(), stack.instruction_pointer.as_u64(), stack.stack_pointer.as_u64());
    let _gs = GsGuard::enter(&stack);
    let interrupted_user = from_user(&stack);
    let blackbox_cpu = crate::arch::x86_64::usermode::cpu_index();
    crate::kernel::attribution_reveil::entree_irq(blackbox_cpu, entree_tsc);
    let _sortie_mesuree = SortieIrqMesuree { vecteur: InterruptIndex::Timer.as_u8() };
    let _blackbox_irq = crate::kernel::blackbox::timer_irq(
        blackbox_cpu,
        stack.instruction_pointer.as_u64(),
        interrupted_user,
    );

    timer::tick();
    if blackbox_cpu == 0 {
        let precedente = DERNIERE_ENTREE_PIT_TSC.swap(entree_tsc, core::sync::atomic::Ordering::Relaxed);
        let cpm = crate::kernel::timer::cycles_par_ms();
        if tic_de_rafale(precedente, entree_tsc, cpm) {
            use core::sync::atomic::Ordering::Relaxed;
            TICS_RAFALE_PIT.fetch_add(1, Relaxed);
            if RAFALE_CONSECUTIVE.fetch_add(1, Relaxed) + 1 == RAFALE_PURGE {
                PURGES_PIT.fetch_add(1, Relaxed);
                crate::kernel::timer::purge_pit_en_retard(
                    TICS_PERDUS_AVANT_RAFALE.load(Relaxed).saturating_sub(RAFALE_PURGE + 1),
                );
            }
            notify_end_of_interrupt(InterruptIndex::Timer.as_u8());
            return;
        }
        RAFALE_CONSECUTIVE.store(0, core::sync::atomic::Ordering::Relaxed);
        TICS_PERDUS_AVANT_RAFALE.store(tics_perdus(precedente, entree_tsc, cpm), core::sync::atomic::Ordering::Relaxed);
    }
    // BOUCHAUD_GARDE_REDEMARRAGE_V1 : atomiques seulement (mode amorcage).
    crate::kernel::garde_redemarrage::surveille();
    // BOUCHAUD_ATTRIBUTION_REVEIL_V1 : un tic perdu, et ce qu'il interrompt.
    crate::kernel::attribution_reveil::note_tic_tsc(
        blackbox_cpu,
        timer::monotonic_ns(),
        entree_tsc,
        stack.instruction_pointer.as_u64(),
        interrupted_user,
        crate::kernel::timer::cycles_par_ms(),
        // BOUCHAUD_PREUVE_HOTE_V1 : le vol prouve de l'hote et la tache
        // installee. Atomiques et memoire publiee par l'hote : rien qui
        // suppose une tache.
        crate::kernel::vol_hote::vole_ns(blackbox_cpu),
        crate::kernel::task::courant_imputable(blackbox_cpu),
    );
    crate::kernel::blackbox::timer_stage(blackbox_cpu, 2);

    let idle = crate::arch::x86_64::cpu::account_timer_tick(interrupted_user);
    notify_end_of_interrupt(InterruptIndex::Timer.as_u8());
    crate::kernel::blackbox::timer_stage(blackbox_cpu, 3);

    // =======================================================================
    // BOUCHAUD_TIMER_DEUX_MODES_V1 : la frontiere du contrat d'IRQ0
    // =======================================================================
    //
    // MODE AMORCAGE -- au-dessus de cette ligne :
    //     horloge, comptabilite atomique, fin d'interruption. Rien d'autre.
    //     Aucun appel ne suppose une tache courante.
    //
    // MODE RUNTIME -- au-dessous :
    //     reveils, watchdog, echantillonnage de tache, preemption,
    //     ordonnancement. Tout cela suppose que `CURRENT` existe.
    //
    // Le passage de l'un a l'autre est `smp::enable_scheduler()`, et lui seul.
    //
    // # LE DEFAUT QUE CETTE LIGNE CORRIGE
    //
    // Le test ne portait que sur `bootstrap_in_progress()`. Or ce drapeau
    // tombe dans `Drop for SmpBootstrapGuard`, JUSTE AVANT le `sti` -- alors
    // que `scheduler_enabled` est encore faux et qu'aucune tache n'est
    // installee sur le BSP. La toute premiere IRQ0 apres la restauration de
    // l'IF entrait donc dans le chemin complet, dans un etat ou `CURRENT`
    // n'existe pas : c'est exactement la frontiere ou le releve physique du
    // 14 septembre place sa double faute, `task=<aucune>`.
    //
    // Les deux drapeaux sont desormais consultes ensemble, et la barriere est
    // placee aussi tot que possible : tout ce qui la precede a ete verifie
    // ligne a ligne comme ne touchant que des atomiques.
    //
    // `account_timer_tick` RESTE au-dessus, et ce n'est pas un oubli : sa
    // lecture a montre qu'il ne manipule que des compteurs atomiques et les
    // drapeaux d'inactivite par CPU -- il ne dereference aucune tache. Le
    // laisser au-dessus garde une comptabilite de temps juste pendant tout
    // l'amorcage.
    if !politique_vecteurs::timer_runtime_pret(
        smp::bootstrap_in_progress(),
        smp::scheduler_enabled(),
    ) {
        crate::kernel::blackbox::timer_stage(blackbox_cpu, 99);
        return;
    }

    // BOUCHAUD_FREQUENCE_EFFECTIVE_V1 : APERF/MPERF du coeur, une fois par seconde.
    crate::arch::x86_64::frequence::echantillonne(blackbox_cpu, entree_tsc);
    crate::kernel::task::note_rip_timer(
        stack.instruction_pointer.as_u64(),
        interrupted_user,
    );
    // BOUCHAUD_SONDE_GEL_V1 : rangement en RAM, aucune impression.
    crate::kernel::task::sonde_gel_tic(
        stack.instruction_pointer.as_u64(),
        interrupted_user,
        crate::kernel::task::GEL_SOURCE_PIT,
    );

    let ticks = timer::ticks();
    let quantum = ticks % smp::SCHED_QUANTUM_TICKS == 0;
    let online = smp::schedulable_cpus().max(1).min(64);
    let balanced_bsp = blackbox_cpu == 0 && online > 1;

    if quantum && !smp::local_scheduler_timer_enabled() {
        let targets = crate::kernel::task::running_user_cpu_mask();
        let mut target_cpu = 1usize;
        while target_cpu < online {
            if targets & (1u64 << target_cpu) != 0 {
                smp::reschedule_cpu(target_cpu);
            }
            target_cpu += 1;
        }
    }

    // BOUCHAUD_SONDES_QUI_NE_TOURNENT_NULLE_PART_V1
    //
    // Cet appel etait garde par `!balanced_bsp`, c'est-a-dire saute des que le
    // coeur zero n'est pas seul. L'intention -- sortir les diagnostics lourds
    // du hard IRQ du BSP quand d'autres coeurs sont disponibles -- suppose que
    // QUELQU'UN D'AUTRE les execute. Personne ne le fait : IRQ0 n'est livree
    // qu'au BSP, et aucun chemin AP n'appelle cette sonde. Sur toute machine a
    // plus d'un coeur, elle ne tournait donc NULLE PART.
    //
    // Consequence, mesuree sur le releve TRIGKEY du 16 septembre : zero ligne
    // `[SMP-SNAPSHOT]`, `[SCHED-FILE]` et `[SCHED-TACHE]` sur seize coeurs en
    // ligne -- precisement les trois sondes dont le commentaire de
    // `signale_etat_ordonnancement` dit qu'elles sont les seules a distinguer
    // « la tache est en file et son coeur dort » de « la tache attend quelque
    // chose qui ne vient pas ».
    //
    // Le cout etait deja borne PAR LA SONDE : elle rend la main en trois
    // instructions 999 tics sur 1000, et n'imprime qu'une fois par periode.
    // Limiter par la frequence est le bon controle ; ne jamais appeler ne l'est
    // pas.
    crate::kernel::task::stall_probe_from_timer();
    // BOUCHAUD_VEILLE_ATTENTE_VIVE_V1 : une lecture atomique par tic.
    crate::kernel::task::veille_attentes_vives();
    // P13_REVEIL_COEUR_MUET_V2 : un coeur vivant reloge les taches pretes en
    // file sur un coeur muet ; une lecture par coeur dans le cas courant.
    crate::kernel::task::secours_coeurs_muets();
    crate::kernel::blackbox::timer_stage(blackbox_cpu, 4);

    let mut preempt_now = false;
    let mut preempt_ciblee = false;
    {
        let _site = crate::kernel::task::SiteIrq::enter(60, 0);
        crate::kernel::task::stall_site_set(61, 0);

        crate::kernel::blackbox::timer_stage(blackbox_cpu, 5);

        // Le point indispensable que le timer minimal avait retire.
        crate::kernel::sync::reveil::flush_interface_irq();
        // BOUCHAUD_ENTREES_RING3_V1 : les entrees confiees au compositeur
        // ring 3 reveillent ses attentes natives ici, hors IRQ d'entree.
        crate::kernel::native::activite::flush_differe();

        crate::kernel::blackbox::timer_stage(blackbox_cpu, 6);

        // L'ECHANTILLONNAGE RESTE GARDE, LE CHIEN DE GARDE NON.
        //
        // `echantillonne_tache_bsp` compte le temps CPU de la tache courante.
        // En SMP, le coeur zero recoit AUSSI les interruptions de quantum, et
        // `reschedule.rs` y appelle `echantillonne_quantum` : compter les deux
        // doublerait la comptabilite du BSP. Cette garde-ci est donc juste.
        //
        // `watchdog_from_timer` n'a rien a voir avec la comptabilite : il
        // surveille le battement du bureau et crie quand il s'arrete. Le
        // garder derriere la meme condition l'a desactive sur toute machine a
        // plus d'un coeur -- c'est-a-dire sur la machine de reference, et
        // exactement pendant le blocage qu'il existe pour nommer. Il coute
        // deux lectures atomiques par tic et n'imprime qu'une fois toutes les
        // dix secondes.
        if !balanced_bsp && !idle {
            crate::kernel::task::echantillonne_tache_bsp();
        }
        crate::kernel::blackbox::timer_stage(blackbox_cpu, 7);
        crate::kernel::task::watchdog_from_timer();

        crate::kernel::blackbox::timer_stage(blackbox_cpu, 8);

        if quantum && crate::kernel::task::in_user_task() {
            if interrupted_user {
                preempt_now = true;
            } else if !crate::kernel::task::current_is_kernel_task() {
                crate::kernel::scheduler::preempt::request_local();
                crate::kernel::task::request_deferred_preempt();
            } else if crate::kernel::scheduler::preempt::accorde_preemption_noyau() {
                // BOUCHAUD_P0_REVEIL_CIBLE_V1
                //
                // Le coeur zero ne recoit pas l'IPI qu'il envoie aux autres :
                // sans cette branche, un fil noyau sur le BSP resterait le
                // seul endroit du systeme ou une demande ciblee ne serait
                // jamais servie. C'est aussi la seconde chance des demandes
                // refusees sur les AP -- verrou tenu au moment de l'IPI --,
                // puisque `masque_cible` remet leur coeur dans le balayage.
                preempt_now = true;
                preempt_ciblee = true;
            }
        }
    }

    crate::kernel::blackbox::timer_stage(blackbox_cpu, 9);

    if preempt_now {
        dispatch_irq_preempt(PREEMPT_SOURCE_TIMER, preempt_ciblee);
    } else if !quantum && interrupted_user
        // Une borne interactive périmée (réveil par signal ou futex) ne
        // justifie aucune entrée si le prochain balayage global est futur.
        && crate::kernel::task::prochaine_echeance_interactive_ns(blackbox_cpu)
            .max(crate::kernel::task::prochaine_echeance_ns()) <= timer::monotonic_ns()
        && crate::kernel::task::in_user_task()
    {
        // Au tic du PIT entre deux quantums, servir un dormeur interactif
        // local déjà dû. Le chemin anticipé balaie sous la porte habituelle
        // et garde l'occupant en l'absence d'une demande de préemption.
        dispatch_irq_preempt_anticipe(PREEMPT_SOURCE_TIMER, false, true);
    }
}
