#[inline]
fn set_current_index(index: usize) {
    CURRENT[local_cpu()].store(index, Ordering::Release);
}

/// Ce coeur execute-t-il precisement cette tache ?
///
/// `CURRENT[cpu]` est l'AUTORITE : c'est ce que le scheduler y a installe.
/// `Task::on_cpu` n'est qu'une trace laissee par la tache elle-meme, et elle
/// peut survivre a son proprietaire.
#[inline]
pub(crate) fn cpu_execute(cpu: usize, index: usize) -> bool {
    cpu < CURRENT.len() && CURRENT[cpu].load(Ordering::Acquire) == index
}

/// L'emplacement de la tache que ce coeur execute, ou `NO_TASK`.
#[inline]
pub(crate) fn courant_du_coeur(cpu: usize) -> usize {
    if cpu >= CURRENT.len() { return NO_TASK; }
    CURRENT[cpu].load(Ordering::Acquire)
}

#[inline]
fn set_current_is_kernel(value: bool) {
    CURRENT_IS_KERNEL[local_cpu()].store(value, Ordering::Release);
}

/// Publie le profil de la tache que ce coeur vient d'installer.
#[inline]
fn set_current_profil(sensible: bool, interactive: bool, depuis_ns: u64) {
    let cpu = local_cpu();
    CURRENT_SENSIBLE[cpu].store(sensible, Ordering::Release);
    CURRENT_INTERACTIVE[cpu].store(interactive, Ordering::Release);
    CURRENT_DEPUIS_NS[cpu].store(depuis_ns, Ordering::Release);
}

/// P13_ACTIVATION_MINIMALE_V1 : la tache installee de CE coeur reprend sur
/// place apres un sommeil sans commutation. Son activation commence ici :
/// sans cela, la residence lue par la cession comptait son sommeil.
///
/// Le coeur et sa case sont lus interruptions masquees : une migration entre
/// les deux ecrirait le profil de l'occupant d'un AUTRE coeur.
#[inline]
fn note_reprise_installee() {
    ::x86_64::instructions::interrupts::without_interrupts(|| {
        CURRENT_DEPUIS_NS[local_cpu()].store(crate::kernel::timer::monotonic_ns(), Ordering::Release);
    });
}

/// Ce coeur n'execute plus de tache.
#[inline]
fn efface_current_profil() {
    let cpu = local_cpu();
    CURRENT_SENSIBLE[cpu].store(false, Ordering::Release);
    CURRENT_INTERACTIVE[cpu].store(false, Ordering::Release);
    CURRENT_DEPUIS_NS[cpu].store(0, Ordering::Release);
}

/// L'occupant d'un coeur, vu depuis n'importe quel autre : sensible a la
/// latence, interactif, et depuis quand il tient le coeur.
///
/// Trois lectures atomiques. AUCUN acces a la table des taches : ce chemin
/// s'execute aussi depuis une IRQ, sur un coeur qui n'est pas celui-la.
pub fn profil_occupant(cpu: usize) -> (bool, bool, u64) {
    if cpu >= MAX_CPUS {
        return (false, false, 0);
    }
    (
        CURRENT_SENSIBLE[cpu].load(Ordering::Acquire),
        CURRENT_INTERACTIVE[cpu].load(Ordering::Acquire),
        CURRENT_DEPUIS_NS[cpu].load(Ordering::Acquire),
    )
}

#[inline]
fn kernel_ctx() -> &'static mut Context {
    unsafe { &mut KERNEL_CTX[local_cpu()] }
}

/// RSP gare du fil noyau de CE coeur, pour les temoins de reprise.
///
/// Lecture seule : sert a dire si le saut de `switch_to_kernel` vise bien le
/// contexte ou `run` s'est gare, et rien d'autre.
pub(crate) fn kernel_ctx_rsp() -> u64 {
    unsafe { KERNEL_CTX[local_cpu()].rsp }
}

// ---------------------------------------------------------------------------
// BOUCHAUD_CONTINUATION_SYNCHRONE_V1
// ---------------------------------------------------------------------------

/// La tache courante de CE coeur est-elle deja marquee zombie ?
///
/// BOUCHAUD_SORTIE_NON_PREEMPTEE_V1. Lu par `preemption_noyau_sure` : une
/// tache noyau qui execute sa propre sortie ne doit pas etre coupee. Une fois
/// commutee, `complete_switch_handoff` ne la republie pas (seul `Ready` l'est),
/// et le reste de sa sortie -- notification, reprise de continuation -- est
/// perdu avec sa pile.
pub fn sortie_en_cours_locale() -> bool {
    RETRAITE_DEMANDEE[local_cpu()].load(Ordering::Acquire)
}

/// Sorties menees a la boucle idle pendant qu'une continuation etait garee.
///
/// C'est l'evenement qui, avant ce lot, REPRENAIT la continuation d'un autre.
/// Le banc `continuation-banc` s'en sert pour prouver qu'il l'a provoque.
pub fn detours_idle() -> u64 {
    DETOURS_IDLE.load(Ordering::Relaxed)
}

/// Instant (ms) de la derniere reprise d'une continuation synchrone.
pub fn derniere_reprise_continuation_ms() -> u64 {
    DERNIERE_REPRISE_MS.load(Ordering::Acquire)
}

/// Gare la continuation d'un lancement synchrone. Contexte d'amorcage seul.
///
/// Fail-fast : une continuation deja garee voudrait dire deux lancements
/// synchrones a la fois, donc une pile d'amorcage ecrasee.
fn gare_continuation(cpu: usize, racine: u32, tid: u32) {
    assert_eq!(
        CONTINUATION_ETAT.load(Ordering::Acquire),
        CONTINUATION_LIBRE,
        "task: continuation synchrone deja garee (racine={})",
        CONTINUATION_RACINE.load(Ordering::Relaxed),
    );
    CONTINUATION_RACINE.store(racine, Ordering::Relaxed);
    CONTINUATION_CPU.store(cpu, Ordering::Relaxed);
    CONTINUATION_EPOQUE_VUE.store(u64::MAX, Ordering::Relaxed);
    CONTINUATION_ETAT.store(CONTINUATION_GAREE, Ordering::Release);
    crate::kernel::dmesg::log_fmt(format_args!(
        "RUN_NOYAU_CTX t={} cpu={} owner_pid={} owner_tid={} rsp={:#x}",
        crate::kernel::timer::monotonic_ms(),
        cpu,
        racine,
        tid,
        rsp_courant_passation(),
    ));
}

/// La racine de la continuation garee est-elle terminee ?
///
/// Terminee : plus AUCUNE tache non zombie du PROCESSUS racine. C'est la
/// seule condition qui rend une continuation reprenable, quel que soit le
/// contexte qui la constate.
///
/// La descendance n'en fait pas partie, et c'est voulu : le teardown de
/// session l'a deja marquee, et l'attendre bloquait le shell
/// (`session-probe` : des fils endormis ne meurent jamais).
fn racine_terminee(racine: u32) -> bool {
    !tasks()
        .iter()
        .any(|t| t.state != TaskState::Zombie && t.process.pid == racine)
}

/// La continuation garee peut-elle etre reprise ICI, maintenant ?
fn continuation_due(cpu: usize) -> bool {
    // Courts-circuits AVANT tout balayage des taches : pas de continuation
    // garee, pas le coeur proprietaire, ou aucune mort depuis le dernier
    // constat negatif. La boucle idle passe ici a chaque reveil.
    if CONTINUATION_ETAT.load(Ordering::Acquire) != CONTINUATION_GAREE
        || CONTINUATION_CPU.load(Ordering::Relaxed) != cpu
    {
        return false;
    }
    let epoque = MORTS.load(Ordering::Acquire);
    if CONTINUATION_EPOQUE_VUE.load(Ordering::Relaxed) == epoque {
        return false;
    }
    let due = crate::kernel::continuation::reprenable(
        true,
        racine_terminee(CONTINUATION_RACINE.load(Ordering::Relaxed)),
        cpu,
        CONTINUATION_CPU.load(Ordering::Relaxed),
    );
    if !due {
        CONTINUATION_EPOQUE_VUE.store(epoque, Ordering::Relaxed);
    }
    due
}

/// Consomme la continuation (GAREE -> LIBRE) et rend sa pile.
///
/// Fail-fast si elle n'est pas due : reprendre la continuation d'une racine
/// vivante est EXACTEMENT la corruption que ce lot ferme, et la masquer
/// transformerait de nouveau un defaut local en extinction globale.
fn consomme_continuation(cpu: usize, raison: &'static str) -> u64 {
    let racine = CONTINUATION_RACINE.load(Ordering::Relaxed);
    let garee = CONTINUATION_ETAT.load(Ordering::Acquire) == CONTINUATION_GAREE;
    if !crate::kernel::continuation::reprenable(
        garee,
        racine_terminee(racine),
        cpu,
        CONTINUATION_CPU.load(Ordering::Relaxed),
    ) {
        panic!(
            "task: reprise de la continuation de pid={} alors qu'elle n'est pas due (cpu={} raison={})",
            racine, cpu, raison
        );
    }
    assert!(
        CONTINUATION_ETAT
            .compare_exchange(
                CONTINUATION_GAREE,
                CONTINUATION_LIBRE,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok(),
        "task: continuation consommee deux fois (racine={})",
        racine,
    );
    let rsp = unsafe { CONTINUATION.rsp };
    let maintenant = crate::kernel::timer::monotonic_ms();
    DERNIERE_REPRISE_MS.store(maintenant, Ordering::Release);
    crate::kernel::dmesg::log_fmt(format_args!(
        "CONTINUATION_REPRISE t={} cpu={} owner_pid={} rsp={:#x} raison={}",
        maintenant,
        cpu,
        racine,
        rsp,
        raison,
    ));
    rsp
}

/// Le temoin de `switch_to_kernel`, borne : seulement quand une continuation
/// est garee sur ce coeur, donc l'evenement qui la reprenait a tort.
fn temoin_switch_to_kernel(cpu: usize, cur: usize, raison: &'static str) {
    if CONTINUATION_ETAT.load(Ordering::Acquire) != CONTINUATION_GAREE
        || CONTINUATION_CPU.load(Ordering::Relaxed) != cpu
    {
        return;
    }
    DETOURS_IDLE.fetch_add(1, Ordering::Relaxed);
    let (pid, tid) = registre_tache(cur)
        .map(|t| (t.process.pid, t.tid))
        .unwrap_or((0, 0));
    if TEMOINS_SWITCH_KERNEL
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        crate::kernel::dmesg::log_fmt(format_args!(
            "SWITCH_TO_KERNEL t={} cpu={} pid={} tid={} current={} target_rsp={:#x} \
cible=idle continuation_owner={} raison={}",
            crate::kernel::timer::monotonic_ms(),
            cpu,
            pid,
            tid,
            cur,
            unsafe { KERNEL_CTX[cpu].rsp },
            CONTINUATION_RACINE.load(Ordering::Relaxed),
            raison,
        ));
    }
}

/// RSP physique courant, uniquement pour verifier l'invariant de passation.
#[inline]
fn rsp_courant_passation() -> u64 {
    let rsp: u64;
    unsafe {
        core::arch::asm!(
            "mov {}, rsp",
            out(reg) rsp,
            options(nomem, nostack, preserves_flags)
        );
    }
    rsp
}

/// Tente d'ouvrir une transition du scheduler sur le CPU local.
///
/// Une IRQ peut interrompre `schedule()` entre l'election et le changement de
/// pile. Elle ne doit alors ni elire une seconde tache ni ecraser
/// `SWITCH_PENDING`. Le BKL rendait ce cas impossible en serialisant tout le
/// noyau ; cette porte atomique fournit exactement la propriete locale dont le
/// scheduler a besoin, sans bloquer les autres CPU.
#[inline]
fn commence_transition_ordonnanceur() -> bool {
    // L'identite du CPU, la porte et lockdep forment une seule operation
    // locale : un fil noyau ne doit pas migrer au milieu de celle-ci.
    interrupts::without_interrupts(|| {
        let cpu = local_cpu();
        if TRANSITION_ORDONNANCEUR[cpu]
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            TRANSITIONS_ORDONNANCEUR_REFUSEES.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        crate::kernel::sync::lockdep::before_acquire(LockClass::SchedulerTransition);
        crate::kernel::sync::lockdep::acquired(LockClass::SchedulerTransition);
        TRANSITIONS_ORDONNANCEUR.fetch_add(1, Ordering::Relaxed);
        true
    })
}

/// Une transition est-elle OUVERTE sur ce CPU sans passation a terminer ?
///
/// BOUCHAUD_C26_IRQ_NE_VOLE_PAS_LA_PORTE
///
/// C'est le discriminant dont `preempt_from_irq` a besoin, et il distingue
/// deux situations que rien ne separait :
///
///   porte ouverte, passation EN ATTENTE
///       un changement de pile a eu lieu et la continuation entrante n'a pas
///       encore publie la sortante. Une IRQ qui arrive la DOIT terminer la
///       passation : c'est le comportement historique, et il est correct.
///
///   porte ouverte, AUCUNE passation
///       une tache de ce CPU a ouvert sa transition et n'a pas encore
///       commute. La porte lui APPARTIENT. Une IRQ qui la rend ici la lui
///       vole -- et c'est exactement ce que la porte existe pour empecher.
pub(super) fn transition_ouverte_sans_passation(cpu: usize) -> bool {
    TRANSITION_ORDONNANCEUR[cpu].load(Ordering::Acquire)
        && SWITCH_PENDING[cpu].load(Ordering::Acquire) == NO_TASK
}

/// Rend la porte locale si cette continuation est celle qui termine la
/// transition. L'appel est idempotent : plusieurs chemins de reprise peuvent
/// verifier une passation deja acquittee.
#[inline]
fn termine_transition_ordonnanceur() {
    // Meme invariant CPU-local pour rendre la porte et acquitter lockdep.
    interrupts::without_interrupts(|| {
        let cpu = local_cpu();
        if TRANSITION_ORDONNANCEUR[cpu].swap(false, Ordering::AcqRel) {
            crate::kernel::sync::lockdep::released(LockClass::SchedulerTransition);
        }
    });
}

/// Prepare la sortie d'une tache SANS la publier.
///
/// La transition locale du scheduler est tenue. La tache reste
/// `on_cpu == cpu` et n'est pas mise en file. C'est volontaire :
/// `switch_context` sauvegarde d'abord son RSP puis change de pile ; entre ces
/// deux instructions, l'ancien CPU utilise encore la pile.
#[inline]
fn prepare_switch_handoff(index: usize, task: &mut Task, cpu: usize) {
    debug_assert!(
        TRANSITION_ORDONNANCEUR[cpu].load(Ordering::Acquire),
        "task: preparation de passation hors transition scheduler"
    );
    assert_eq!(
        task.on_cpu,
        cpu as i8,
        "task: passation d'une tache non residente sur ce CPU tid={}",
        task.tid
    );
    assert!(
        !task.switching_out.charge(),
        "task: double preparation de passation tid={}",
        task.tid
    );
    // P13_PASSATION_SOUS_IF_COUPE_V1 (#264) : une passation n'est publiee
    // qu'interruptions coupees -- sinon une IRQ de ce coeur peut la terminer a
    // moitie publiee, ou depuis la pile meme de la tache sortante.
    assert!(
        !interrupts::are_enabled(),
        "task: passation publiee interruptions ouvertes tid={} cpu={}",
        task.tid,
        cpu
    );

    match SWITCH_PENDING[cpu].compare_exchange(
        NO_TASK,
        index,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => {
            SWITCH_REMISE[cpu].store(task.state == TaskState::Ready, Ordering::Relaxed);
            task.switching_out.range(true)
        }
        Err(previous) => panic!(
            "task: passation precedente non terminee cpu={} pending={} nouveau={}",
            cpu, previous, index
        ),
    }
}

/// Publie la tache sortante depuis la pile ENTRANTE.
///
/// C'est LE point qui ferme Gate 0 : `on_cpu` ne devient negatif qu'ici.
/// Un reveil concurrent pendant la commutation peut mettre `state=Ready`, mais
/// `publish_ready()` refuse encore la tache tant que `on_cpu >= 0`. Ici, apres
/// abandon physique de l'ancienne pile, on republie exactement une fois.
///
/// P13_COMPLETION_SOUS_IF_COUPE_V1 (#264, recidive du 12/11) : la completion
/// est ATOMIQUE vis-a-vis des IRQ de ce coeur, quel que soit l'appelant.
/// #285 avait coupe IF de la publication a la completion dans `switch_to`,
/// mais d'autres continuations terminent une passation interruptions
/// OUVERTES : `kernel_task_trampoline` (pile initiale RFLAGS=0x202),
/// `idle_bsp_trampoline` (idem), et l'entree de `schedule()`. Une IRQ de
/// quantum tombant entre la lecture de `SWITCH_PENDING` et le controle de
/// `switching_out` entrait dans `preempt_from_irq`, qui terminait la MEME
/// passation ; la completion reprise trouvait alors `switching_out == false`
/// et paniquait sur le tid SORTANT (« passation pending sans switching_out
/// tid=100 », piege du Compositor, 3fd7ada, cpu=3, juste apres un fork) --
/// ou, interrompue plus loin, republiait la sortante une seconde fois.
/// Une IRQ arrivee AVANT la completion reste correcte : elle termine la
/// passation, et cette completion-ci ne trouve plus rien (`NO_TASK`).
fn complete_switch_handoff() {
    interrupts::without_interrupts(complete_switch_handoff_if_coupe);
}

fn complete_switch_handoff_if_coupe() {
    debug_assert!(
        !interrupts::are_enabled(),
        "task: completion de passation interruptions ouvertes"
    );
    let cpu = local_cpu();
    let outgoing = SWITCH_PENDING[cpu].load(Ordering::Acquire);
    if outgoing == NO_TASK {
        // Une transition noyau -> tache n'a pas de sortante dans le registre,
        // mais elle doit tout de meme rendre la porte depuis la pile entrante.
        termine_transition_ordonnanceur();
        return;
    }

    debug_assert!(
        TRANSITION_ORDONNANCEUR[cpu].load(Ordering::Acquire),
        "task: completion de passation hors transition scheduler"
    );
    assert!(
        outgoing < tasks().len(),
        "task: passation vers slot invalide cpu={} slot={}",
        cpu,
        outgoing
    );

    let publish = {
        let task = &tasks()[outgoing];

        assert!(
            task.switching_out.charge(),
            "task: passation pending sans switching_out tid={}",
            task.tid
        );
        assert_eq!(
            task.on_cpu,
            cpu as i8,
            "task: outgoing publie avant completion tid={} on_cpu={} cpu={}",
            task.tid,
            task.on_cpu,
            cpu
        );

        #[cfg(debug_assertions)]
        {
            let rsp = rsp_courant_passation();
            let base = task.kstack_top.saturating_sub(KSTACK_SIZE as u64);
            debug_assert!(
                rsp < base || rsp >= task.kstack_top,
                "task: publication avant abandon physique de la pile tid={} rsp={:#x} pile={:#x}..{:#x}",
                task.tid,
                rsp,
                base,
                task.kstack_top
            );
        }

        task.last_cpu.range(cpu as u8);
        let accueil = SWITCH_ACCUEIL[cpu].swap(NO_TASK, Ordering::Relaxed);
        task.runq_cpu.range(if accueil == NO_TASK { cpu } else { accueil } as u8);
        task.on_cpu.range(-1);
        task.switching_out.range(false);
        // BOUCHAUD_PASSATION_REVEIL_ORDONNES_V1 : la lecture de l'etat ne
        // doit pas passer devant les deux ecritures ci-dessus. Sans cette
        // barriere, x86-TSO la sert pendant que `on_cpu` / `switching_out`
        // sont encore dans le tampon d'ecriture du coeur : la passation lit
        // `Blocked`, un reveilleur concurrent lit `switching_out == true`, et
        // personne ne publie la tache (`[SCHED-ORPHELINE]`, scheduler-ng-banc
        // SMP4). Pendant de la barriere de `publish_ready`.
        core::sync::atomic::fence(Ordering::SeqCst);
        task.state == TaskState::Ready
    };

    // Lue AVANT de rendre la case : la prochaine preparation sur ce coeur
    // la reecrit.
    let remise = SWITCH_REMISE[cpu].load(Ordering::Relaxed);
    SWITCH_PENDING[cpu].store(NO_TASK, Ordering::Release);

    if publish {
        publie_pret(outgoing, if remise { ReveilPublication::Remise } else { ReveilPublication::Reveil });
    }
    termine_transition_ordonnanceur();
}

/// PID du programme lance au premier plan par [`run`], 0 si aucun.
///
/// Un `exec` synchrone doit rendre la main quand CE programme se termine. Sans
/// ce reperage, `exit_current` n'avait qu'un seul critere -- « plus aucune
/// tache executable » -- et un programme qui laisse des fils vivants ne rendait
/// donc JAMAIS la main : les fils tournent, l'ordonnanceur a toujours quelqu'un
/// a servir, et l'invite ne revient pas.
///
/// C'est ce qui est arrive au run 32427953935. `BouchaudBrowserHost` quitte
/// proprement sur `window.close()`, mais ses services -- WebContent,
/// RequestServer, ImageDecoder, Compositor -- restent dans leur boucle
/// d'evenements. L'autorun ne reprenait pas, donc `power::shutdown` n'etait
/// jamais appele, donc /persist n'etait jamais ecrit a l'extinction.
static RACINE_PREMIER_PLAN: AtomicU32 = AtomicU32::new(0);

/// Le programme courant est-il celui qu'une ligne du shell attend, ou l'un de
/// ses descendants ? Lui seul ecrit dans la sortie de cette ligne.
pub fn du_premier_plan() -> bool {
    let racine = RACINE_PREMIER_PLAN.load(Ordering::Acquire);
    racine != 0 && descend_de(current().process.pid, racine)
}

/// Le processus `pid` descend-il de `racine` (ou est-il `racine`) ?
fn descend_de(pid: u32, racine: u32) -> bool {
    let mut courant = pid;
    // La table est finie et un cycle de filiation serait une corruption : la
    // borne evite d'y tourner sans fin.
    for _ in 0..processes().len() + 1 {
        if courant == racine {
            return true;
        }
        if courant == 0 {
            return false;
        }
        let parent = processes()
            .iter()
            .find(|p| p.pid == courant)
            .map(|p| p.parent);
        match parent {
            Some(suivant) => courant = suivant,
            None => return false,
        }
    }
    false
}

/// Vue du registre des taches conservant les usages du `Vec` d'origine.
///
/// `tasks()` rendait `&'static mut Vec<Box<Task>>` : la table entiere, en
/// acces exclusif, a qui la demandait. Rien ne la protegeait -- c'est le gros
/// verrou, pris par tous les appelants, qui rendait l'ensemble sur.
///
/// Cette vue s'appuie sur `registre`, dont les emplacements ont une adresse
/// stable et se lisent sans verrou. Elle garde les memes methodes pour que la
/// migration se fasse sous-systeme par sous-systeme plutot qu'en une fois : un
/// changement de cette taille, fait d'un coup, ne se relit pas.
pub struct VueRegistre {
    lecture: RegistreLecture,
}

impl VueRegistre {
    #[inline]
    pub fn len(&self) -> usize { registre_longueur() }

    #[inline]
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = &Task> {
        (0..self.len()).filter_map(|index| {
            registre_tache_sous_lecture(&self.lecture, index)
        })
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<&Task> {
        registre_tache_sous_lecture(&self.lecture, index)
    }

    /// Acces EXCLUSIF, pris en exclusion mutuelle. Remplace l'ancien
    /// `get_mut`, qui fabriquait un `&mut` depuis une lecture partagee.
    #[inline]
    pub fn exclusif(&self, index: usize) -> Option<GardeTache> {
        registre_exclusif_attente(index)
    }
}

impl core::ops::Index<usize> for VueRegistre {
    type Output = Task;
    #[inline]
    fn index(&self, index: usize) -> &Task {
        registre_tache_sous_lecture(&self.lecture, index)
            .expect("registre: indice de tache invalide")
    }
}

#[inline]
fn tasks() -> VueRegistre {
    VueRegistre { lecture: RegistreLecture::acquire() }
}

/// Table des processus.
pub fn processes() -> Vec<Arc<Process>> {
    PROCESSES.lock().clone()
}

/// Retrouve un processus par son pid.
pub fn process_by_pid(pid: u32) -> Option<Arc<Process>> {
    PROCESSES.lock().iter().find(|p| p.pid == pid).cloned()
}

/// Retrouve le processus auquel appartient un thread donne.
pub fn process_of_tid(tid: u32) -> Option<Arc<Process>> {
    tasks()
        .iter()
        .find(|t| t.tid == tid)
        .map(|t| t.process.clone())
}

/// Un fil de ce numero peut-il encore s'executer ?
pub fn fil_vivant(tid: u32) -> bool {
    tasks().iter().any(|t| t.tid == tid && t.state != TaskState::Zombie)
}

/// Alloue un identifiant de tache.
pub fn alloc_tid() -> u32 {
    NEXT_TID.fetch_add(1, Ordering::Relaxed)
}

/// Y a-t-il une tache utilisateur en cours ?
pub fn in_user_task() -> bool {
    current_index_raw() != NO_TASK
}

// BOUCHAUD_P0_TARGETED_SCHED_IPI_V1
/// The BSP timer reads only atomics here, before any BKL attempt.
/// Idle CPUs and kernel threads are excluded. A user task temporarily inside a
/// syscall remains included so it can still receive its periodic quantum.
///
/// BOUCHAUD_P0_REVEIL_CIBLE_V1 -- LE TROU QUE CETTE EXCLUSION OUVRAIT
///
/// « Les fils noyau sont exclus » etait la troisieme des trois exclusions qui
/// laissaient une tache prete sans aucun chemin vers le processeur : un coeur
/// occupe par un fil noyau ne recevait jamais d'IPI periodique, donc ne
/// reexaminait jamais son `need_resched`.
///
/// L'exclusion reste -- un fil noyau qui travaille seul n'a aucune raison
/// d'etre interrompu quatre fois par seconde --, mais elle ne s'applique plus
/// aux coeurs ou une DEMANDE CIBLEE est pendante. Le masque en gagne un
/// pendant exactement le temps qu'une tache sensible y attend, et c'est ce qui
/// donne a une preemption refusee -- verrou tenu au moment de l'IPI -- une
/// seconde chance au quantum suivant plutot qu'a la prochaine publication.
pub fn running_user_cpu_mask() -> u64 {
    let online = smp::schedulable_cpus().min(MAX_CPUS).min(64);
    let mut mask = 0u64;
    let mut cpu = 1usize;

    while cpu < online {
        let current = CURRENT[cpu].load(Ordering::Acquire);
        let kernel_task = CURRENT_IS_KERNEL[cpu].load(Ordering::Acquire);
        if current != NO_TASK && !kernel_task {
            mask |= 1u64 << cpu;
        }
        cpu += 1;
    }

    mask | crate::kernel::scheduler::preempt::masque_cible()
}

/// Tache courante du CPU local.
/// La tache courante de ce CPU, en lecture PARTAGEE.
///
/// Rendait `&'static mut Task`. Ce n'etait pas tenable : n'importe quel
/// appelant obtenait une reference exclusive sur une tache que d'autres coeurs
/// observent -- l'ordonnanceur qui l'elit, le reveilleur qui la debloque.
///
/// Tous les champs qu'un autre coeur touche sont atomiques : les ecrire par une
/// reference partagee est correct, et c'est ce que font tous les appelants. Le
/// contenu prive -- pile noyau, contexte, zone FPU -- ne s'atteint plus par ici.
// P13_DIAG: preserve the caller of a NO_TASK lifecycle violation without
// weakening the assertion. Remove only after the root cause is qualified.
#[track_caller]
pub fn current() -> &'static Task {
    let index = exige_tache_courante();
    // Le recycleur exige `on_cpu < 0`; la tache courante est donc stable tant
    // que cette continuation s'execute.
    let pointeur = EMPLACEMENTS[index].tache.load(Ordering::Acquire);
    assert!(!pointeur.is_null(), "registre: tache courante absente");
    unsafe { &*pointeur }
}

/// Acces EXCLUSIF au contenu prive de la tache courante.
///
/// Pour les champs qui ne sont pas atomiques -- base FS, adresse de
/// `clear_child_tid`, trame de retour, drapeau de fraicheur. Ce sont des
/// donnees privees a la tache, ecrites par le coeur qui l'execute.
///
/// L'exclusivite est PRISE, pas supposee. Elle n'est jamais contestee en
/// pratique -- la tache est sur ce coeur, et le recyclage exige le meme
/// drapeau -- mais la prendre est ce qui rend le `&mut` legitime plutot que
/// simplement plausible.
pub fn current_exclusif() -> GardeTache {
    let index = exige_tache_courante();
    registre_exclusif_attente(index).expect("registre: tache courante absente")
}

/// Tache courante, si elle existe.
pub fn try_current() -> Option<&'static Task> {
    if in_user_task() {
        Some(current())
    } else {
        None
    }
}

/// Processus de la tache courante.
pub fn current_process() -> Arc<Process> {
    // Sans gros verrou. Le champ `process` d'une tache est pose a sa creation
    // et ne change plus ; l'emplacement, lui, ne peut pas etre recycle sous nos
    // pieds : le recyclage exige `on_cpu < 0`, et cette tache est justement
    // celle qui tourne. Cloner un `Arc` est atomique par construction.
    current().process.clone()
}

/// Clone the current process from CPU-local stable ownership. `SpinLockIrq`
/// prevents a same-CPU interrupt from observing a half-published Arc.
///
/// Les interruptions sont coupees autour de `local_cpu()` **et** de la prise du
/// verrou. Sans cela, l'index de CPU est lu, la tache migre, et l'on verrouille
/// la case d'un CPU qui n'est plus le notre — donc l'identite d'une autre
/// tache. Le verrou seul ne suffisait pas : il ne protege que ce qui vient
/// apres lui.
pub fn current_process_local() -> Option<Arc<Process>> {
    interrupts::without_interrupts(|| {
        CURRENT_PROCESS[local_cpu()].lock().as_ref().map(Arc::clone)
    })
}

/// BOUCHAUD_PROCESSUS_COURANT_SANS_ARC_V1 -- le processus courant, PRETE.
///
/// Endurance 37667817559 (TCG, 600 s) : `current_process_local` porte 31 a
/// 41 % des echantillons noyau de CHAQUE processus du navigateur (WebContent,
/// Compositor, RequestServer, ImageDecoder, BrowserHost). Chaque appel masque
/// les interruptions, prend le verrou `CURRENT_PROCESS[cpu]` (cases voisines
/// dans la meme ligne de cache) et fait un aller-retour sur le compteur de
/// l'`Arc` -- partage par tous les fils du processus, sur tous les coeurs.
/// Et `user_read`/`user_write` l'appellent deux ou trois fois par copie,
/// `poll` quatre fois par descripteur.
///
/// Or la tache courante TIENT deja un `Arc<Process>` pour toute la duree de
/// l'appel : elle ne peut pas etre recyclee pendant qu'elle tourne
/// (`on_cpu`), et une tache utilisateur en mode noyau n'est jamais preemptee
/// sur place -- l'IRQ ne fait que demander une preemption differee, servie
/// au retour vers l'espace utilisateur (idt/timer.rs). Elle ne change donc de
/// coeur qu'a ses points de blocage explicites, ou `current()` la retrouve.
/// Une reference empruntee a `current().process` suffit : ni verrou, ni
/// compteur. La fermeture empeche de la conserver au-dela.
///
/// Meme semantique que [`current_process_local`] : `None` pour un fil noyau
/// ou un coeur sans tache.
#[inline]
pub fn avec_processus_courant<R>(f: impl FnOnce(&Process) -> R) -> Option<R> {
    let index = current_index_raw();
    if index == NO_TASK {
        return None;
    }
    let pointeur = EMPLACEMENTS[index].tache.load(Ordering::Acquire);
    if pointeur.is_null() {
        return None;
    }
    let tache = unsafe { &*pointeur };
    if tache.noyau {
        return None;
    }
    Some(f(&tache.process))
}

/// Identite de la tache courante, lue **sans le gros verrou noyau**.
///
/// C'est une COPIE, pas une vue : le `tid` est un entier, le processus est un
/// `Arc` dont le compteur est incremente. Rien ne pointe plus vers la table des
/// taches une fois la fonction rendue.
pub struct IdentiteCourante {
    pub tid: u32,
    pub process: Arc<Process>,
}

/// Lit l'identite de la tache courante depuis le domaine CPU-local.
///
/// # Le domaine
///
/// Deux emplacements, tous deux ecrits par [`install`] pendant un changement de
/// contexte, porte de transition de l'ordonnanceur ouverte :
///
///  * `usermode::per_cpu().current` — le `tid`, dans le bloc par-CPU adresse par
///    `GS`. Il y etait deja : `install` l'ecrit depuis toujours, pour que le
///    stub d'entree des appels systeme sache qui appelle.
///  * `CURRENT_PROCESS[cpu]` — un `Arc<Process>` (`None` pour un fil noyau).
///
/// Aucun des deux ne touche `TASKS`. C'est tout l'objet de cette fonction : la
/// table des taches est un `static mut Vec<Box<Task>>` sans verrou, et c'est
/// elle — pas le processus, pas le tid — qui obligeait `getpid` a prendre le
/// gros verrou.
///
/// # Preuve de duree de vie
///
/// *Publication.* `install` a six appelants — `task_trampoline`, `switch_to`,
/// `secondary_cpu_loop`, `run`, `run_noyau` et `preempt_from_irq` — et les six
/// tiennent le gros verrou au moment de l'appel (verifie un par un).
/// Un CPU ne peut donc jamais observer une publication a moitie faite : elle est
/// faite par lui-meme, ou sous un verrou qu'il devrait prendre pour la voir.
///
/// *Changement.* Les deux champs ne changent qu'a un changement de contexte sur
/// CE CPU. Comme cette fonction coupe les interruptions, aucun changement ne
/// peut s'intercaler entre la lecture du numero de CPU et celle des champs : ni
/// preemption par le PIT, ni IPI de quantum. Un autre CPU, lui, n'ecrit jamais
/// dans notre case.
///
/// *Destruction.* Le `tid` est une valeur : rien a detruire. Le `Process` est
/// tenu par un `Arc` dont on prend une part avant de rendre la main ; il survit
/// donc a la mort de la tache, meme si celle-ci se termine juste apres.
///
/// *Fin de tache, exec, idle.* `switch_to_kernel` et `secondary_cpu_loop`
/// remettent les deux champs a zero (`clear_current_process_local` et
/// `per_cpu().current = 0`) AVANT de quitter la pile de la tache. Un CPU au
/// repos rend donc `None`, il ne rend pas l'identite du dernier occupant.
///
/// # Pourquoi une identite copiee, et non une reference
///
/// Parce qu'un emplacement se RECYCLE. Une reference conservee designerait
/// l'emplacement, pas la tache : apres recyclage elle decrirait la suivante,
/// qui n'a rien demande. Une identite copiee ne peut pas mentir de cette
/// facon -- et quand il faut retrouver la tache, `TacheId` porte la
/// generation, qui refuse l'ancienne incarnation.
pub fn identite_courante() -> Option<IdentiteCourante> {
    let identite = interrupts::without_interrupts(|| {
        let cpu = local_cpu();
        let process = CURRENT_PROCESS[cpu].lock().as_ref().map(Arc::clone)?;
        let tid = usermode::per_cpu().current as u32;
        // `NEXT_TID` part de 100 et ne fait que croitre : aucune tache ne porte
        // le tid 0. C'est donc la valeur que `switch_to_kernel`,
        // `secondary_cpu_loop` et l'initialisation ecrivent pour dire « aucune
        // tache ici ». La rencontrer alors qu'un `Process` est publie voudrait
        // dire qu'une publication a ete coupee en deux, ce que le gros verrou
        // interdit : on refuse de deviner.
        if tid == 0 {
            return None;
        }
        Some(IdentiteCourante { tid, process })
    });
    if identite.is_none() {
        IDENTITE_REPLI.fetch_add(1, Ordering::Relaxed);
    }
    identite
}

fn clear_current_process_local() {
    *CURRENT_PROCESS[local_cpu()].lock() = None;
}

pub fn fault_retry_yield() {
    FAULT_RETRY_YIELDS.fetch_add(1, Ordering::Relaxed);
    if !schedule() {
        // BOUCHAUD_REESSAI_DORT_V1 : personne d'autre n'est pret. Dormir un
        // tick, avec une ECHEANCE. Un `hlt` nu declarait le coeur au repos,
        // tache prete installee : plus aucun battement ne lui etait destine et
        // le fil y restait pour toujours (endurance SMP8 native, Trigkey, 2
        // gels sur 22 demarrages, a2c9d49a).
        sleep_ticks_noyau(1);
    }
}

// BOUCHAUD_C68_LA_CHAINE_DE_REPRISE
//
// SONDE, PAS CORRECTION. `FAULT_RETRY_MAX_CHAIN` ne garde que le PIRE cas, et
// rien ne l'imprimait. Le pire cas ne dit pas le cout : mille chaines de deux
// reprises coutent plus qu'une chaine de mille.
//
// Ces deux compteurs-ci sont cumulatifs. Ils servent a trancher d'ou vient le
// temps noyau que la decomposition des fautes n'explique pas : une reprise
// tourne DANS le gestionnaire de faute, donc dans le temps noyau depuis
// BOUCHAUD_C66, mais elle ne produit aucune entree au livre des fautes --
// seule la tentative qui aboutit en pose une.
pub static FAULT_RETRY_TOTAL: AtomicU64 = AtomicU64::new(0);
/// Chaines qui ont repris au moins une fois. Le denominateur de la moyenne.
pub static FAULT_RETRY_CHAINES: AtomicU64 = AtomicU64::new(0);

pub fn fault_retry_chain_complete(chain: u64) {
    FAULT_RETRY_MAX_CHAIN.fetch_max(chain, Ordering::Relaxed);
    if chain != 0 {
        FAULT_RETRY_TOTAL.fetch_add(chain, Ordering::Relaxed);
        FAULT_RETRY_CHAINES.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn fault_retry_stats() -> (u64, u64) {
    (
        FAULT_RETRY_YIELDS.load(Ordering::Relaxed),
        FAULT_RETRY_MAX_CHAIN.load(Ordering::Relaxed),
    )
}

/// `yields, pire_chaine, reprises_totales, chaines_ayant_repris`
pub fn fault_retry_cumul() -> (u64, u64, u64, u64) {
    (
        FAULT_RETRY_YIELDS.load(Ordering::Relaxed),
        FAULT_RETRY_MAX_CHAIN.load(Ordering::Relaxed),
        FAULT_RETRY_TOTAL.load(Ordering::Relaxed),
        FAULT_RETRY_CHAINES.load(Ordering::Relaxed),
    )
}


/// Temps processeur consomme par un processus, en millisecondes.
///
/// Le profileur par echantillonnage incremente `ticks_cpu` de la tache courante
/// a chaque IRQ0. Le PIT battant a `TICKS_PER_SECOND` = 1000 Hz, un tick vaut
/// donc exactement une milliseconde de processeur — et la somme sur les taches
/// du processus est son temps CPU.
///
/// Sert a `clock_gettime(CLOCK_PROCESS_CPUTIME_ID)`. Sans cette horloge, un
/// programme ne peut pas distinguer une attente qui dort d'une attente qui
/// brule un cœur : les deux durent le meme temps au mur. C'est exactement la
/// question que posait la reparation de la couche UDP.
/// Temps processeur (utilisateur, noyau) en nanosecondes de la TACHE
/// courante. Le total d'un PROCESSUS se lit par `proc_processus_cumul`, qui
/// compte aussi les fils recycles et morts et la tranche en cours : une somme
/// des seules taches vivantes reculerait (revue #341).
pub fn cpu_ns_tache_courante() -> (u64, u64) {
    let tache = current();
    (tache.user_cpu_ns.charge(), tache.kernel_cpu_ns.charge())
}

pub fn cpu_time_ms(pid: u32) -> u64 {
    let mut total = 0u64;
    for task in tasks().iter() {
        if task.process.pid == pid {
            total = total.saturating_add(task.ticks_cpu.charge());
        }
    }
    total * (1000 / crate::kernel::timer::TICKS_PER_SECOND).max(1)
}
