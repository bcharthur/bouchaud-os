// --- Preemption --------------------------------------------------------------

/// Appele par IRQ0 quand le timer a interrompu du code ring 3.
///
/// On ne commute que si une autre tache est prete : sinon on economise deux
/// changements de contexte par tick.

pub fn preempt_from_irq(anticipe: bool) {
    debug_assert!(
        !cpu::interrupts_enabled(),
        "task: preempt_from_irq appelee hors contexte IRQ"
    );

    stall_site_set(40, 0);

    // BOUCHAUD_C26_IRQ_NE_VOLE_PAS_LA_PORTE
    //
    // CE TEST PASSE AVANT `complete_switch_handoff`, et l'ordre est tout.
    //
    // `complete_switch_handoff` REND la porte de transition, sans condition.
    // Il etait appele en premier, et la porte n'etait examinee qu'ensuite --
    // si bien qu'une IRQ tombant entre le `commence_` d'une tache et sa
    // commutation rendait une porte qui ne lui appartenait pas, puis
    // renoncait poliment a preempter. La tache interrompue poursuivait alors
    // sa transition SANS porte : la protection dont elle se croyait munie
    // avait ete retiree par l'IRQ meme qu'elle devait exclure.
    //
    // La trace visible de ce vol etait une panique dans le journal des
    // verrous, environ quatre executions sur dix sous charge multi-fils :
    //
    //     LOCKDEP release without acquisition: scheduler-transition
    //
    // `lockdep::acquired` lit la profondeur du CPU puis l'ecrit ; quand
    // l'IRQ s'intercale entre les deux et rend la porte, le rendu voit une
    // profondeur encore nulle et l'assertion tombe. La panique n'etait donc
    // pas un defaut de comptage : c'etait le symptome du vol.
    //
    // Une passation EN ATTENTE reste a terminer par l'IRQ -- c'est le
    // comportement historique et il est correct. Seule la porte sans
    // passation appartient a quelqu'un d'autre.
    if transition_ouverte_sans_passation(local_cpu()) {
        note_renonce_battement(local_cpu(), RENONCE_TRANSITION);
        stall_site_clear();
        request_deferred_preempt();
        return;
    }

    // BOUCHAUD_CYCLE_DE_VIE_V1 : LA FRONTIERE DE L'ESPACE UTILISATEUR.
    //
    // Une tache utilisateur n'arrive ici qu'interrompue EN ESPACE UTILISATEUR
    // (le timer et l'IPI ne preemptent une tache utilisateur que dans ce
    // cas) : elle ne tient rien dans le noyau. Condamnee, elle meurt ici --
    // sans quoi un calcul pur, qui ne fait aucun appel systeme, survivrait a
    // son processus jusqu'a la fin de sa boucle. Le tueur envoie l'IPI qui
    // l'amene ici. Les fils NOYAU, preemptes en mode noyau, ne passent jamais
    // par cette porte.
    if current_index_raw() != NO_TASK && !current_is_kernel_task() && condamnee_courante() {
        stall_site_clear();
        meurt_a_la_frontiere();
    }

    complete_switch_handoff();
    if !commence_transition_ordonnanceur() {
        note_renonce_battement(local_cpu(), RENONCE_PORTE);
        stall_site_clear();
        request_deferred_preempt();
        return;
    }
    stall_site_set(41, 0);

    let cur = current_index_raw();
    if cur == NO_TASK {
        termine_transition_ordonnanceur();
        stall_site_clear();
        return;
    }

    wake_sleepers_depuis_irq();

    // BOUCHAUD_REVEIL_PRECIS_OCCUPE_V1 : un tir anticipe sert un sommeil, pas
    // la fin du quantum. Sans demande pour ce coeur (la tache reveillee a ete
    // placee ailleurs, ou ne preempte pas), la tache courante garde le reste
    // de son quantum : aucune rotation des calculs a chaque reveil servi.
    if anticipe
        && !crate::kernel::scheduler::preempt::pending()
        && !crate::kernel::scheduler::preempt::demande_ciblee_pendante()
    {
        note_renonce_battement(local_cpu(), RENONCE_ANTICIPE);
        termine_transition_ordonnanceur();
        stall_site_clear();
        return;
    }

    let cpu_id = local_cpu();
    // Une IRQ de quantum signifie que la tâche courante est encore runnable :
    // ce CPU n'est donc PAS idle. Voler ici une tâche distante échangeait deux
    // tâches actives entre CPU à chaque quantum et produisait le ping-pong NG4.
    // Le pull distant reste réservé au chemin schedule() lorsque la tâche
    // courante s'est réellement bloquée.
    if ready_count_cpu(cpu_id) == 0 {
        if let Some(accueil) = accueil_coeur_physique_libre(cur, cpu_id) {
            part_vers(cur, cpu_id, accueil);
            return;
        }
        note_renonce_battement(cpu_id, RENONCE_FILE_VIDE);
        termine_transition_ordonnanceur();
        stall_site_clear();
        return;
    }
    // BOUCHAUD_EQUITE_PONDEREE_V1 : une tache normale qui n'a pas encore consomme sa part
    // (temps virtuel pas plus avance que celui des taches en attente) garde le coeur.
    // Borne dure : au plus `GARDE_PARTAGE_MAX_TICS` tics de suite, quoi qu'en dise le temps virtuel
    // (une comptabilite en defaut ne doit jamais pouvoir geler les autres taches).
    if tasks()[cur].priorite.charge() == Priorite::Normale {
        if let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu_id) {
            let serie = GARDE_PARTAGE_SERIE[cpu_id.min(MAX_CPUS - 1)].load(Ordering::Relaxed);
            if serie < GARDE_PARTAGE_MAX_TICS && crate::arch::x86_64::cpu_local::local(id).courante_normale_a_la_main(cur) {
                GARDE_PARTAGE_SERIE[cpu_id.min(MAX_CPUS - 1)].store(serie + 1, Ordering::Relaxed);
                note_renonce_battement(cpu_id, RENONCE_MEME);
                termine_transition_ordonnanceur();
                stall_site_clear();
                return;
            }
        }
    }

    GARDE_PARTAGE_SERIE[cpu_id.min(MAX_CPUS - 1)].store(0, Ordering::Relaxed);

    // BOUCHAUD_CESSION_PAR_CLASSE_V1 : une interactive sous budget ne cede
    // pas son coeur a un calcul normal (`scheduler::reveil::cession`).
    if courante_garde_le_coeur(cur, cpu_id) {
        note_renonce_battement(cpu_id, RENONCE_GARDE);
        termine_transition_ordonnanceur();
        stall_site_clear();
        return;
    }

    let Some(next) = pick_next(cur, cpu_id) else {
        note_renonce_battement(cpu_id, RENONCE_RIEN);
        termine_transition_ordonnanceur();
        stall_site_clear();
        return;
    };
    if next == cur {
        note_renonce_battement(cpu_id, RENONCE_MEME);
        termine_transition_ordonnanceur();
        stall_site_clear();
        return;
    }

    let (from_ptr, to_ptr) = unsafe {
        let list = tasks();
        let from_ptr = unsafe { registre_pointeur_ordonnanceur(cur) }.expect("registre: tache absente");
        let to_ptr = unsafe { registre_pointeur_ordonnanceur(next) }.expect("registre: tache absente");

        IRQ_PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
        CONTEXT_SWITCHES.fetch_add(1, Ordering::Relaxed);
        account_slice_end(&mut *from_ptr);

        usermode::sauve_vecteurs((*from_ptr).fpu_ptr() as *mut u8);
        (*from_ptr).fs_base = usermode::fs_base();
        quitte_espace(&*from_ptr, &*to_ptr, cpu_id);
        prepare_switch_handoff(cur, &mut *from_ptr, cpu_id);
        // Meme si drop(kernel) precede le switch, l'outgoing reste resident.
        finalise_task_running(&mut *to_ptr, cpu_id);

        set_current_index(next);
        install(&mut *to_ptr);
        (from_ptr, to_ptr)
    };

    // La porte locale reste publiee pendant le `mov rsp`. La continuation
    // entrante la rend dans `complete_switch_handoff`, avant toute execution
    // normale de la tache.
    stall_site_clear();
    note_commutation_registre(unsafe { (*from_ptr).tid });
    unsafe { switch_context(&mut (*from_ptr).ctx.rsp, (*to_ptr).ctx.rsp); }

    // Quand cette pile IRQ reprend plus tard, la passation qui vient de la
    // remettre en service est deja acquittee par la continuation precedente.
    stall_site_set(42, 0);
    complete_switch_handoff();
    stall_site_clear();
}

/// BOUCHAUD_COEUR_PHYSIQUE_LIBRE_V1 : compte des battements ou l'autre fil de ce
/// coeur physique travaillait, et migrations faites pour cette raison.
static BATTEMENTS_SERRES: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static MIGRATIONS_COEUR_LIBRE: AtomicU64 = AtomicU64::new(0);

pub fn migrations_coeur_libre() -> u64 {
    MIGRATIONS_COEUR_LIBRE.load(Ordering::Relaxed)
}

/// La tache utilisateur `cur`, seule sur ce coeur, y est-elle a l'etroit depuis
/// assez longtemps, et ou irait-elle ? Lectures atomiques seulement (IRQ).
fn accueil_coeur_physique_libre(cur: usize, cpu_id: usize) -> Option<usize> {
    use crate::arch::x86_64::cpu_local::jumeau;
    use crate::kernel::scheduler::equilibrage::{
        battements_avant_depart, coeur_physique_libre, compte_serre, REPIT_MIGRATION_NS,
    };
    let voisin = jumeau(cpu_id)?;
    let compte = compte_serre(BATTEMENTS_SERRES[cpu_id].load(Ordering::Relaxed), !cpu::is_idle(voisin));
    BATTEMENTS_SERRES[cpu_id].store(compte, Ordering::Relaxed);
    let tache = &tasks()[cur];
    if compte < battements_avant_depart(cpu_id, voisin)
        || tache.noyau
        || tache.state != TaskState::Ready
        || (cpu_id == 0 && !IDLE_BSP_PRET.load(Ordering::Acquire))
    {
        return None;
    }
    let derniere = tache.last_migration_ns.charge();
    if derniere != 0 && crate::kernel::timer::monotonic_ns().saturating_sub(derniere) < REPIT_MIGRATION_NS {
        return None;
    }
    let accueil = coeur_physique_libre(
        cpu_id,
        smp::schedulable_cpus().min(MAX_CPUS),
        jumeau,
        coeur_electeur_au_repos,
        |c| allowed_on(tache, c),
    )?;
    BATTEMENTS_SERRES[cpu_id].store(0, Ordering::Relaxed);
    Some(accueil)
}

/// Quitte ce coeur pour `accueil` : la boucle idle d'ici termine la passation,
/// qui publie la tache la-bas APRES l'abandon de sa pile. Porte de transition
/// tenue, interruptions coupees ; rend la main sur l'autre coeur.
fn part_vers(cur: usize, cpu_id: usize, accueil: usize) {
    MIGRATIONS_COEUR_LIBRE.fetch_add(1, Ordering::Relaxed);
    IRQ_PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
    CONTEXT_SWITCHES.fetch_add(1, Ordering::Relaxed);
    unsafe {
        let ptr = registre_pointeur_ordonnanceur(cur).expect("registre: tache absente");
        usermode::sauve_vecteurs((*ptr).fpu_ptr() as *mut u8);
        (*ptr).fs_base = usermode::fs_base();
        // Datee au DEPART : sinon la boucle idle d'ici, qui n'a plus rien a faire,
        // la reprend dans la file d'accueil avant que l'autre coeur ne s'eveille.
        (*ptr).last_migration_ns.range(crate::kernel::timer::monotonic_ns());
        SWITCH_ACCUEIL[cpu_id].store(accueil, Ordering::Relaxed);
        let ptr = abandonne_la_tache_courante(cpu_id, cur);
        let idle = kernel_ctx().rsp;
        stall_site_clear();
        note_commutation_registre((*ptr).tid);
        switch_context(&mut (*ptr).ctx.rsp, idle);
    }
    // Elue sur le coeur d'accueil : meme reprise qu'une preemption ordinaire.
    stall_site_set(42, 0);
    complete_switch_handoff();
    stall_site_clear();
}

/// Tics consecutifs ou la courante normale a garde le coeur grace a son temps virtuel, par coeur.
static GARDE_PARTAGE_SERIE: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
const GARDE_PARTAGE_MAX_TICS: u32 = 200;

fn add_current_ticks(delta: u64) {
    let index = current_index_raw();
    if index == NO_TASK { return; }
    if let Some(task) = tasks().get(index) {
        task.ticks_cpu.range(task.ticks_cpu.charge().wrapping_add(delta));
    }
}

pub fn echantillonne(interrupted_user: bool) {
    if cpu::account_timer_tick(interrupted_user) { return; }
    add_current_ticks(1);
}

/// Compte uniquement la tache BSP apres que l'accounting machine a deja ete
/// fait hors BKL dans l'IRQ PIT.
pub fn echantillonne_tache_bsp() {
    add_current_ticks(1);
}

/// Echantillon des AP, cadence par IPI de quantum. Le PIT reste l'unique
/// horloge murale ; ici on ne fait que comptabiliser le temps CPU de la tache.
pub fn echantillonne_quantum(_interrupted_user: bool, ticks: u64) {
    add_current_ticks(ticks.max(1));
}
