// Election de la prochaine tache prete.
//
// LE TOURNIQUET A DEUX ETAGES VIT MAINTENANT DANS LA STRUCTURE
//
// Cet en-tete decrivait deja un tourniquet a deux etages -- interactive
// d'abord, normale garantie par une borne anti-famine. Il n'existait pas :
// la file etait une seule FIFO (`Vec<u64>`), et `pick_next` en tirait la tete
// sans jamais consulter la classe. Une tache interactive attendait derriere le
// rendu, et la promesse ne tenait que dans ce commentaire.
//
// Le chantier 2 la deplace dans `kernel::scheduler::runqueue` : deux BANDES de
// bitmaps par CPU, `defile()` sert l'interactive tant que
// `TOURS_INTERACTIFS_MAX` n'est pas atteint, puis rend un tour a la normale.
// Ce fichier ne fait plus qu'appeler ce contrat -- et le vol, lui, prend
// d'abord dans la bande normale.
// BOUCHAUD_GATE0_POST_SWITCH_HANDOFF_V2
//
// La tache sortante n'est plus publiee au moment ou `ctx.rsp` change.
// Elle devient schedulable uniquement depuis la continuation entrante, donc
// APRES le changement physique de pile. `ctx.rsp` redevient un simple contexte
// machine et n'est plus un drapeau de synchronisation.
fn runnable_local(task: &Task, cpu: usize) -> bool {
    task.state == TaskState::Ready
        && task.on_cpu < 0
        && !task.switching_out.charge()
        && task.runq_cpu.charge() as usize == cpu
        && allowed_on(task, cpu)
}

/// P13_REVEIL_COEUR_MUET_V1 : un fil noyau MIGRABLE se vole comme une tache
/// utilisateur. `migrable` est la declaration qu'il ne depend d'aucun coeur
/// (`spawn_noyau` : placement libre a l'enregistrement, secours des coeurs
/// muets). L'exclure du vol le laissait en file derriere un occupant qui ne
/// cede pas -- interruptions masquees, vCPU retire, fil sans point
/// cooperatif --, trois coeurs au repos a cote. Les fils noyau historiques
/// (non migrables) restent epingles par leur affinite et ne se volent pas.
#[cfg(not(feature = "banc-reveil-historique"))]
fn runnable_steal(task: &Task, cpu: usize) -> bool {
    task.state == TaskState::Ready
        && task.on_cpu < 0
        && !task.switching_out.charge()
        && (!task.noyau || task.migrable)
        && task.runq_cpu.charge() as usize != cpu
        && allowed_on(task, cpu)
}

/// BANC TEMOIN (option `banc-reveil-historique`) : aucun fil noyau ne se vole.
#[cfg(feature = "banc-reveil-historique")]
fn runnable_steal(task: &Task, cpu: usize) -> bool {
    task.state == TaskState::Ready
        && task.on_cpu < 0
        && !task.switching_out.charge()
        && !task.noyau
        && task.runq_cpu.charge() as usize != cpu
        && allowed_on(task, cpu)
}

/// La bande d'une tache : sa classe d'ordonnancement, materialisee.
#[inline]
fn bande_de(task: &Task) -> crate::kernel::scheduler::runqueue::Bande {
    match task.priorite.charge() {
        Priorite::Interactive => crate::kernel::scheduler::runqueue::Bande::Interactive,
        Priorite::Normale => crate::kernel::scheduler::runqueue::Bande::Normale,
    }
}

/// Revendique une incarnation pendant que son garde generationnel est encore
/// vivant. Renvoyer seulement l'indice puis revendiquer plus tard rouvrirait
/// une fenetre ABA : le recycleur pourrait installer une nouvelle tache dans
/// le meme emplacement entre les deux operations.
fn revendique_candidate(task: &Task, cpu: usize) -> bool {
    if task
        .on_cpu
        .compare_exchange(-1, cpu as i8)
        .is_err()
    {
        return false;
    }

    // Un kill concurrent peut gagner juste apres la premiere lecture Ready.
    // Dans ce cas, rendre la revendication sans republier : un zombie n'entre
    // jamais dans une runqueue.
    if task.state != TaskState::Ready || task.switching_out.charge() {
        let rendu = task.on_cpu.compare_exchange(cpu as i8, -1);
        debug_assert_eq!(rendu, Ok(cpu as i8));
        return false;
    }
    true
}

// Ce que l'election JETTE, par CPU.
//
// `pick_next` consomme une entree de file et peut la rejeter pour deux raisons
// tres differentes. Aucune des deux ne laissait la moindre trace, alors que la
// seconde -- une entree valide rejetee -- retire definitivement la tache de
// toute file : personne ne la republie.
static PICK_JETEE_GENERATION: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static PICK_JETEE_NON_ELIGIBLE: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];

// P13_ENTREE_VALIDE_JAMAIS_JETEE_V1 -- UNE TACHE PRETE N'EST JAMAIS PERDUE
// PAR CELUI QUI CONSOMME SON ENTREE
//
// `pick_next` (election locale) et le vol consomment une entree de file, puis
// la jugent. Une entree rejetee n'etait remise nulle part : si la tache etait
// encore PRETE, non revendiquee, hors commutation, elle n'etait plus dans
// aucune file et ne serait plus jamais elue. Banc console TCG SMP4 du 28/10
// (temoin `banc-reveil-historique`, rafale sur le coeur du fil) : la sonde
// des ecrivains, `[SCHED-ORPHELINE] tid=117 ... rq=3 en_file=Some(false)
// jetees_non_eligibles=1` -- le seul rejet du coeur 3 de tout le demarrage --,
// machine figee jusqu'a l'echeance du banc. La ligne de base en connaissait
// deja (`CYCLE_DE_VIE_TACHE.md` §4, 2 rapports sur 15 demarrages).
//
// L'une des conditions d'eligibilite etait fausse un instant au moment du
// rejet, vraie ensuite. Quelle que soit celle-la, celui qui a CONSOMME
// l'entree en porte la responsabilite : si la tache est, apres coup, prete,
// non revendiquee, hors commutation, et absente de la file de son coeur, il
// l'y remet. Une remise en trop est sans danger -- l'election revérifie
// l'eligibilite et revendique par compare-exchange ; une file deduplique --,
// une remise manquee fige la machine. Chaque remise est comptee
// (`[SCHED-RESUME] ... remises=`).
static PICK_REMISES: AtomicU64 = AtomicU64::new(0);

pub fn pick_remises() -> u64 {
    PICK_REMISES.load(Ordering::Relaxed)
}

// BANC (option `banc-rejet-election`) : rejets injectes et temoin sans remise.
#[cfg(feature = "banc-rejet-election")]
static BANC_REJETS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "banc-rejet-election")]
static BANC_REJETS_FAITS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "banc-rejet-election")]
static BANC_SANS_REMISE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "banc-rejet-election")]
pub fn banc_regle_rejets(n: u64, sans_remise: bool) {
    BANC_SANS_REMISE.store(sans_remise, Ordering::Release);
    BANC_REJETS.store(n, Ordering::Release);
}

#[cfg(feature = "banc-rejet-election")]
pub fn banc_rejets_faits() -> u64 {
    BANC_REJETS_FAITS.load(Ordering::Relaxed)
}

/// Une entree ELIGIBLE de tache utilisateur, rejetee quand meme (banc).
#[cfg(feature = "banc-rejet-election")]
fn banc_rejette(tache: &Task) -> bool {
    if tache.noyau {
        return false;
    }
    let pris = BANC_REJETS
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
        .is_ok();
    if pris {
        BANC_REJETS_FAITS.fetch_add(1, Ordering::Relaxed);
    }
    pris
}

#[cfg(not(feature = "banc-rejet-election"))]
#[inline(always)]
fn banc_rejette(_tache: &Task) -> bool {
    false
}

fn remet_si_perdue(tache: &Task, mot: u64) {
    #[cfg(feature = "banc-rejet-election")]
    if BANC_SANS_REMISE.load(Ordering::Acquire) {
        return;
    }
    if tache.state != TaskState::Ready || tache.on_cpu >= 0 || tache.switching_out.charge() {
        return;
    }
    let rq = tache.runq_cpu.charge() as usize;
    let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(rq) else { return };
    let file = crate::arch::x86_64::cpu_local::local(id);
    if file.file_contient(mot) == Some(true) {
        return;
    }
    if file.enqueue_bande(mot, bande_de(tache)) {
        PICK_REMISES.fetch_add(1, Ordering::Relaxed);
        if rq != local_cpu() && cpu::is_idle(rq) {
            smp::reschedule_cpu(rq);
        }
    }
}

pub fn pick_jetees(cpu: usize) -> (u64, u64) {
    if cpu >= MAX_CPUS {
        return (0, 0);
    }
    (
        PICK_JETEE_GENERATION[cpu].load(Ordering::Relaxed),
        PICK_JETEE_NON_ELIGIBLE[cpu].load(Ordering::Relaxed),
    )
}

// BOUCHAUD_CESSION_PAR_CLASSE_V1 : `pick_next` tire la tete de la file sans
// regarder la tache COURANTE, qui n'y est pas. Au quantum et aux points surs,
// la regle pure `scheduler::reveil::cession` decide d'abord si elle cede.
static CESSIONS_GARDEES: AtomicU64 = AtomicU64::new(0);
/// Sous la politique historique : les fois ou la regle aurait garde le coeur
/// et ou la courante l'a cede a un calcul normal (l'inversion mesuree).
static CESSIONS_INVERSEES: AtomicU64 = AtomicU64::new(0);
/// P13_ACTIVATION_MINIMALE_V1 : les fois ou seule l'activation minimale a
/// garde le coeur (une tache utilisateur reprise depuis moins d'une
/// milliseconde, face a des normales).
static ACTIVATIONS_GARDEES: AtomicU64 = AtomicU64::new(0);

/// La tache courante `cur` garde-t-elle le coeur `cpu` face a sa file ?
fn courante_garde_le_coeur(cur: usize, cpu: usize) -> bool {
    use crate::kernel::scheduler::reveil::{activation_garde, cession, cession_par_classe, Cession};
    let table = tasks();
    let Some(tache) = table.get(cur) else { return false; };
    let classe = match tache.priorite.charge() {
        Priorite::Interactive => ReveilClasse::Interactive,
        Priorite::Normale => ReveilClasse::Normale,
    };
    // L'activation en cours : ce que les tranches closes depuis la derniere
    // publication ont deja range, plus la tranche ouverte.
    let maintenant = crate::kernel::timer::monotonic_ns();
    let debut = tache.slice_start_ns.charge();
    let tranche = if debut == 0 { 0 } else { maintenant.saturating_sub(debut) };
    let consomme = tache.budget_reveil_ns.charge().saturating_add(tranche);
    let (interactives, normales) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu)
        .map(|id| crate::arch::x86_64::cpu_local::local(id).attente_file())
        .unwrap_or((0, 0));
    // P13_ACTIVATION_MINIMALE_V1 : l'horloge de l'activation en cours --
    // `install`, ou la reprise sur place (`note_reprise_installee`).
    let depuis = profil_occupant(cpu).2;
    let residence = if depuis == 0 { u64::MAX } else { maintenant.saturating_sub(depuis) };
    if cession(classe, consomme, interactives, normales) != Cession::Garde {
        if !activation_garde(!tache.noyau, residence, interactives, normales) {
            return false;
        }
        if cession_par_classe() {
            ACTIVATIONS_GARDEES.fetch_add(1, Ordering::Relaxed);
        }
    }
    if cession_par_classe() {
        CESSIONS_GARDEES.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        CESSIONS_INVERSEES.fetch_add(1, Ordering::Relaxed);
        false
    }
}

/// Pour `preempt::safe_point` : la courante de CE coeur garde-t-elle la main ?
pub fn courante_garde_le_coeur_local() -> bool {
    let cur = current_index_raw();
    cur != NO_TASK && courante_garde_le_coeur(cur, local_cpu())
}

/// `(gardees, inversees)` depuis le demarrage.
pub fn compteurs_cession() -> (u64, u64) {
    (CESSIONS_GARDEES.load(Ordering::Relaxed), CESSIONS_INVERSEES.load(Ordering::Relaxed))
}

/// P13_ACTIVATION_MINIMALE_V1 : gardes dues a la seule activation minimale.
pub fn activations_gardees() -> u64 {
    ACTIVATIONS_GARDEES.load(Ordering::Relaxed)
}

/// BOUCHAUD_VOL_COURANTE_PRETE_V1 : `cur`, encore prete, ne fait que ceder son
/// tour. Elle le cede a sa propre file, jamais a une tache d'un autre coeur :
/// sa file vide, `pick_next` volait `console` a un coeur au repos pas encore
/// eveille, et la servait 1 ms a la place d'un programme reveille a l'heure.
/// Le vol reste a une tache bloquee ou terminee, et a la boucle de repos.
fn vole_permis(cur: usize) -> bool {
    tasks().get(cur).is_none_or(|t| t.state != TaskState::Ready)
}

fn pick_next(after: usize, cpu: usize) -> Option<usize> {
    let len = tasks().len();
    if len == 0 { return None; }

    if let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu) {
        let local = crate::arch::x86_64::cpu_local::local(id);
        while let Some(mot) = local.dequeue() {
            // Une entree dont la generation ne correspond plus designe une
            // tache MORTE dont l'emplacement a ete recycle. La servir
            // ordonnancerait la tache suivante, qui n'a rien demande : on la
            // jette.
            let identite = TacheId::depuis_mot(mot);
            let Some(tache) = registre_tache_id(identite) else {
                PICK_JETEE_GENERATION[cpu.min(MAX_CPUS - 1)]
                    .fetch_add(1, Ordering::Relaxed);
                continue;
            };
            if identite.emplacement() < len
                && runnable_local(&tache, cpu)
                && !banc_rejette(&tache)
                && revendique_candidate(&tache, cpu)
            {
                return Some(identite.emplacement());
            }
            // L'entree vient d'etre CONSOMMEE et n'est pas servie. La tache
            // n'est plus dans aucune file : si elle est encore eligible, elle
            // y est remise (P13_ENTREE_VALIDE_JAMAIS_JETEE_V1).
            PICK_JETEE_NON_ELIGIBLE[cpu.min(MAX_CPUS - 1)].fetch_add(1, Ordering::Relaxed);
            remet_si_perdue(&tache, mot);
        }
    }

    if !vole_permis(after) {
        return None;
    }

    let now = crate::kernel::timer::monotonic_ns();
    if now < STEAL_RETRY_AFTER_NS[cpu].load(Ordering::Relaxed) {
        return None;
    }
    let online = smp::schedulable_cpus().min(MAX_CPUS);
    // La pression VOLABLE, pas la pression totale. Un coeur charge de trois
    // taches interactives n'a rien a offrir : les lui prendre leur coute une
    // migration -- cache froid, residence qui recommence -- au moment precis ou
    // elles doivent repondre. Le travail de fond est ce qui se deplace bien, et
    // c'est le seul que `FileCpu::vole` sert en premier.
    // La regle vit dans `scheduler::equilibrage`, ou un test hote peut la
    // contredire sans demarrer le systeme. Elle s'y ecrivait `pression > 1`
    // alors que `pression_volable` ne compte QUE les taches EN ATTENTE : il
    // fallait donc deux taches en attente EN PLUS de celle qui tourne, et un
    // coeur charge n'etait jamais deleste face a trois coeurs au repos. La
    // campagne SMP4 l'a mesure -- `steal=0/0`, zero tentative, `rej_bal`=2852.
    let donor = crate::kernel::scheduler::equilibrage::choisit_donneur(
        cpu,
        online,
        pression_volable,
    );
    let Some(donor) = donor else {
        // BOUCHAUD_P1_STEAL_STERILE_BACKOFF_V1
        // Personne n'est assez charge : c'est un refus d'EQUILIBRE. Il se
        // compte -- `rej_bal` etait publie et n'etait jamais incremente, donc
        // toujours nul -- et il se temporise : rescaner tous les CPU au
        // prochain `pick_next` ne repondra pas autre chose tant que personne
        // ne s'est charge, et ce scan allonge la transition locale.
        STEAL_REJECT_BALANCE[cpu].fetch_add(1, Ordering::Relaxed);
        STEAL_RETRY_AFTER_NS[cpu]
            .store(now.saturating_add(STEAL_BACKOFF_STERILE_NS), Ordering::Relaxed);
        return None;
    };

    STEAL_ATTEMPTS[cpu].fetch_add(1, Ordering::Relaxed);

    const MIN_MIGRATION_RESIDENCY_NS: u64 = 20_000_000;
    let Some(donor_id) = crate::arch::x86_64::cpu_local::CpuId::from_index(donor) else {
        // Sortie muette jusqu'ici. Un donneur designe mais introuvable est un
        // desaccord de topologie : il doit se voir, pas disparaitre.
        STEAL_REJECT_BALANCE[cpu].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    let donor_queue = crate::arch::x86_64::cpu_local::local(donor_id);
    let Some(mot) = donor_queue.steal() else {
        // La pression lue n'existait deja plus : la file s'est videe entre le
        // scan et le vol. Meme conclusion, meme temporisation.
        STEAL_REJECT_BALANCE[cpu].fetch_add(1, Ordering::Relaxed);
        STEAL_RETRY_AFTER_NS[cpu]
            .store(now.saturating_add(STEAL_BACKOFF_STERILE_NS), Ordering::Relaxed);
        return None;
    };
    let identite = TacheId::depuis_mot(mot);
    // Meme controle que ci-dessus : ne jamais voler une incarnation perimee.
    let Some(candidate) = registre_tache_id(identite) else {
        // Une incarnation perimee : il y avait du travail, il a disparu sous
        // nos doigts. C'est une COURSE, pas un defaut d'equilibre.
        STEAL_REJECT_COURSE[cpu].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    let index = identite.emplacement();
    if !runnable_steal(&candidate, cpu) || candidate.runq_cpu.charge() as usize != donor {
        // Retirer, examiner, remettre : le seul chemin de `try_steal` qui
        // rendait la tache au donneur SANS rien compter. Il est desormais
        // nomme, parce que c'est lui qui mesure le gaspillage du vol.
        STEAL_REJECT_INELIGIBLE[cpu].fetch_add(1, Ordering::Relaxed);
        donor_queue.enqueue_bande(mot, bande_de(&candidate));
        STEAL_RETRY_AFTER_NS[cpu].store(now.saturating_add(2_000_000), Ordering::Relaxed);
        return None;
    }
    {
        if candidate.last_migration_ns != 0
            && now.saturating_sub(candidate.last_migration_ns.charge()) < MIN_MIGRATION_RESIDENCY_NS
        {
            STEAL_REJECT_AFFINITY[cpu].fetch_add(1, Ordering::Relaxed);
            donor_queue.enqueue_bande(mot, bande_de(&candidate));
            STEAL_RETRY_AFTER_NS[cpu].store(
                now.saturating_add(MIN_MIGRATION_RESIDENCY_NS), Ordering::Relaxed,
            );
            return None;
        }
    }
    if !revendique_candidate(&candidate, cpu) {
        // La tache a ete revendiquee ou retiree pendant le vol : l'identite
        // consommee n'est PAS remise aveuglement chez le donneur. Mais si la
        // tache est restee prete et libre, elle n'est plus dans aucune file :
        // P13_ENTREE_VALIDE_JAMAIS_JETEE_V1, elle y est remise.
        STEAL_REJECT_COURSE[cpu].fetch_add(1, Ordering::Relaxed);
        remet_si_perdue(&candidate, mot);
        return None;
    }
    candidate.runq_cpu.range(cpu as u8);
    RUNQ_STEALS[cpu].fetch_add(1, Ordering::Relaxed);
    STEAL_RETRY_AFTER_NS[cpu].store(0, Ordering::Relaxed);
    Some(index)
}

/// Change la classe d'ordonnancement du processus courant.
///
/// Rend l'ancienne. Toutes les taches du processus suivent : une priorite
/// s'applique a un programme, pas a l'un de ses fils — un navigateur dont
/// seule la moitie des fils serait prioritaire aurait une interface qui saccade
/// une fois sur deux.
pub fn pose_priorite(priorite: Priorite) -> Priorite {
    let pid = current().process.pid;
    let ancienne = current().priorite.charge();
    for task in tasks().iter() {
        if task.process.pid == pid {
            task.priorite.range(priorite);
        }
    }
    ancienne
}

/// BOUCHAUD_EQUITE_PONDEREE_V1 : fixe la gentillesse (-20..=19) de tous les fils du
/// processus courant ; elle pese sur la part de CPU dans la bande normale.
pub fn pose_gentillesse(gentillesse: i8) {
    let pid = current().process.pid;
    let vue = tasks();
    for index in 0..vue.len() {
        if let Some(task) = vue.get(index) {
            if task.process.pid == pid {
                crate::kernel::scheduler::runqueue::pose_gentillesse(index, gentillesse);
            }
        }
    }
}

/// Gentillesse de la tache courante.
pub fn gentillesse_courante() -> i8 {
    let index = CURRENT[local_cpu()].load(Ordering::Relaxed);
    crate::kernel::scheduler::runqueue::gentillesse(index)
}

/// L'affinite d'un fil ou d'un processus que cree la tache courante.
pub fn affinite_heritee() -> u64 {
    // BOUCHAUD_AFFINITE_RACINE_V1 : la racine du premier plan n'est epinglee
    // que pour rendre la main sur la pile de son coeur (`run`). Ses enfants
    // n'ont pas cette contrainte ; en heriter enfermait `cargo` et tous ses
    // `rustc` sur un seul coeur. Zero : tous les coeurs, choisis par `register`.
    if current().process.pid == RACINE_PREMIER_PLAN.load(Ordering::Acquire) { 0 }
    else { current().affinity_mask }
}

/// BOUCHAUD_AFFINITE_VISIBLE_V1 : le masque d'affinite que voit l'espace
/// utilisateur (`sched_getaffinity`) -- celui de la tache, limite aux coeurs
/// en ligne. `tid == 0` designe la tache courante ; `None` si la tache
/// n'existe pas.
///
/// L'appel systeme rendait `1` en dur. musl calcule
/// `sysconf(_SC_NPROCESSORS_ONLN)` par cet appel : tout programme musl --
/// les pools de fils du navigateur compris -- croyait n'avoir qu'un coeur,
/// alors que `/sys/devices/system/cpu/online` en annoncait seize
/// (scheduler-ng-banc : `coeurs_sysconf=1` a SMP1/2/4/8/16).
pub fn masque_affinite_visible(tid: u32) -> Option<u64> {
    let masque = if tid == 0 {
        current().affinity_mask
    } else {
        tasks().iter().find(|t| t.tid == tid && t.state != TaskState::Zombie)?.affinity_mask
    };
    let en_ligne = online_affinity_mask();
    let visible = masque & en_ligne;
    Some(if visible == 0 { en_ligne } else { visible })
}

/// La classe d'ordonnancement du processus courant.
pub fn priorite() -> Priorite {
    current().priorite.charge()
}

/// Second invariant du meme point de passage : **on ne commute jamais
/// interruptions coupees**.
///
/// [`schedule`] n'est appelee que depuis du code de tache — un appel systeme,
/// une attente volontaire —, jamais depuis un gestionnaire d'interruption (la
/// preemption sur IRQ0 passe par [`preempt_from_irq`], qui ne vient pas ici).
/// Dans ce contexte `IF` vaut toujours 1, et il le faut : la tache qui attend
/// s'arrete sur un `hlt` dont seul le tick du timer la tirera.
///
/// Un `IF=0` a cet endroit signalerait une fuite du drapeau — un `cli` sans
/// `sti`, ou une commutation qui ne rendrait pas son RFLAGS a la tache reprise
/// (voir [`switch_context`]). La panique arrive alors dans le coupable, au lieu
/// du gel silencieux qu'on constaterait autrement plusieurs instructions plus
/// loin, sur le `hlt` de la victime.
#[inline]
fn debug_assert_interrupts_enabled() {
    #[cfg(debug_assertions)]
    debug_assert!(
        cpu::interrupts_enabled(),
        "task: commutation demandee interruptions coupees — le `hlt` d'attente \
         figerait la machine (invariant : voir switch_context)"
    );
}

/// Dort jusqu'a la prochaine interruption.
///
/// Cette primitive est la seule autorisee depuis les attentes ABI qui dorment
/// directement (sigsuspend/pause, WASI clock poll). Elle rendait le gros verrou
/// avant le `hlt` et le reprenait apres ; il n'existe plus (BOUCHAUD_BKL_SUPPRIME_V1).
pub fn attends_interruption() {
    debug_assert_interrupts_enabled();
    // BOUCHAUD_COMPTA_IDLE_V1 : replier AVANT le hlt.
    let rearmer = suspend_compta_pour_idle();
    // BOUCHAUD_P0_IDLE_WAKE_HANDSHAKE_V14
    cpu::prepare_scheduler_idle();
    cpu::commit_scheduler_idle();
    if rearmer {
        rearme_compta_apres_idle();
    }
}

/// Elit et commute depuis une pile qui ne doit plus jamais reprendre.
///
/// Ce chemin ne peut pas utiliser l'enveloppe `schedule()`: son appelant est
/// deja Zombie et tout retour apres une commutation serait une corruption.
/// Il doit neanmoins respecter exactement la meme porte locale que le coeur
/// ordinaire. La porte est ouverte AVANT `wake_sleepers` et `pick_next`, reste
/// publiee pendant le changement physique de pile, puis sera rendue par la
/// continuation entrante dans `complete_switch_handoff`.
///
/// Si aucune autre tache n'est prete, la porte est rendue et l'appelant peut
/// dormir ou revenir au contexte noyau.
fn commute_sortie_definitive_si_possible(cur: usize, cpu_id: usize) {
    complete_switch_handoff();
    assert!(
        commence_transition_ordonnanceur(),
        "task: transition scheduler deja active pendant une sortie definitive"
    );

    wake_sleepers();
    if let Some(next) = pick_next(cur, cpu_id) {
        if next != cur {
            switch_to(cur, next);
            unreachable!("task: reprise d'une tache definitivement sortie");
        }
    }

    termine_transition_ordonnanceur();
}

/// Rend la main : bascule sur une autre tache prete s'il y en a une.
///
/// Renvoie `true` si un changement de tache a eu lieu. Si la tache courante est
/// la seule prete, la fonction attend une interruption (`hlt`) et rend la main a
/// l'appelant, qui doit reevaluer sa condition d'attente.
pub fn schedule() -> bool {
    complete_switch_handoff();
    if !commence_transition_ordonnanceur() {
        request_deferred_preempt();
        return false;
    }
    let cur = current_index_raw();
    if cur == NO_TASK {
        termine_transition_ordonnanceur();
        return false;
    }
    debug_assert_interrupts_enabled();
    wake_sleepers();
    let cpu_id = local_cpu();
    let next = match pick_next(cur, cpu_id) {
        Some(next) if next != cur => next,
        _ => {
            if tasks()[cur].state != TaskState::Ready {
                // BOUCHAUD_COMPTA_IDLE_V1 : c'est ICI que le bureau passait
                // ses sommeils depuis Gate 1B, et c'est ce repli qui manquait.
                let rearmer = suspend_compta_pour_idle();
                // BOUCHAUD_P0_IDLE_WAKE_HANDSHAKE_V14
                cpu::prepare_scheduler_idle();
                termine_transition_ordonnanceur();
                // BOUCHAUD_REVEIL_TACHE_INSTALLEE_V1 : la tache reste
                // installee pendant le `hlt` ; un reveilleur d'un autre coeur
                // ne l'a pas mise en file. Relire son etat apres `IDLE`.
                cpu::commit_scheduler_idle_sauf(|| tasks()[cur].state == TaskState::Ready);
                // P13_ACTIVATION_MINIMALE_V1 : reveillee, elle reprend sur
                // place -- son activation commence ici, pas a son `install`.
                if tasks()[cur].state == TaskState::Ready {
                    note_reprise_installee();
                }
                if rearmer {
                    rearme_compta_apres_idle();
                }
            } else {
                termine_transition_ordonnanceur();
            }
            return false;
        }
    };
    switch_to(cur, next);
    true
}

fn switch_to(from: usize, to: usize) {
    debug_assert!(TRANSITION_ORDONNANCEUR[local_cpu()].load(Ordering::Acquire));
    // P13_PASSATION_SOUS_IF_COUPE_V1 (#264) : de la publication de la
    // passation (`prepare_switch_handoff`) jusqu'a sa completion par la
    // continuation entrante, AUCUNE interruption de ce coeur. `schedule()`
    // arrive ici IF=1 : une IRQ timer tombant apres le `compare_exchange` de
    // `SWITCH_PENDING` entrait dans `preempt_from_irq`, qui terminait une
    // passation a moitie publiee (`pending` sans `switching_out` : la panique
    // du soak SMP4, cpu=3, courant.rs) -- ou, un peu plus tard, publiait la
    // tache sortante (`on_cpu = -1`) alors qu'on tournait encore sur SA pile.
    // `switch_context` coupait deja les IRQ, mais seulement a son entree.
    // L'etat IF est rendu par CETTE pile, apres sa propre completion.
    let if_avant = interrupts::are_enabled();
    interrupts::disable();
    let cpu_id = local_cpu();
    let (from_ptr, to_ptr) = unsafe {
        let list = tasks();
        let from_ptr = unsafe { registre_pointeur_ordonnanceur(from) }.expect("registre: tache absente");
        let to_ptr = unsafe { registre_pointeur_ordonnanceur(to) }.expect("registre: tache absente");

        CONTEXT_SWITCHES.fetch_add(1, Ordering::Relaxed);
        account_slice_end(&mut *from_ptr);
        usermode::sauve_vecteurs((*from_ptr).fpu_ptr() as *mut u8);
        (*from_ptr).fs_base = usermode::fs_base();
        quitte_espace(&*from_ptr, &*to_ptr, cpu_id);
        prepare_switch_handoff(from, &mut *from_ptr, cpu_id);
        // PAS de on_cpu=-1, PAS d'enqueue ici. Cette pile est encore active.
        finalise_task_running(&mut *to_ptr, cpu_id);

        let appel_sortant = crate::kernel::task::stall_probe_context_pour(cpu_id).1;
        set_current_index(to);
        install(&mut *to_ptr);
        // BOUCHAUD_ELECTIONS_RECENTES_V1 : qui tient ce coeur, depuis quand.
        crate::kernel::scheduler::elections::note_avec_temps(
            cpu_id,
            ((*from_ptr).user_cpu_ns.charge(), (*from_ptr).kernel_cpu_ns.charge()),
            appel_sortant,
            (*to_ptr).tid, (&(*to_ptr).process).pid, (*to_ptr).noyau,
            ((*to_ptr).user_cpu_ns.charge(), (*to_ptr).kernel_cpu_ns.charge()),
            crate::kernel::timer::monotonic_ns(),
        );
        (from_ptr, to_ptr)
    };

    note_commutation_registre(unsafe { (*from_ptr).tid });
    // BOUCHAUD_ATTRIBUTION_REVEIL_V1 : hors interruption, l'entree d'IRQ de
    // ce coeur ne concerne pas la tache entrante. Une commutation faite DEPUIS
    // un gestionnaire a IF baisse (les gestionnaires ne le relevent jamais :
    // `verifie-preemption-noyau.py`) ; un `schedule()` volontaire, IF leve.
    if if_avant {
        crate::kernel::attribution_reveil::commutation_hors_irq(cpu_id);
    }
    unsafe { switch_context(&mut (*from_ptr).ctx.rsp, (*to_ptr).ctx.rsp); }
    // BOUCHAUD_REPRISE_DECOUPEE_V1 : ici, `from_ptr` est la tache qui reprend
    // (sa propre trame). Une election de reveil attend ses deux instants :
    // contexte repris, puis passation de la sortante finie.
    let elu = unsafe { (*from_ptr).reveil_elu_ns.charge() };
    let reprend = elu != 0 && unsafe { (*from_ptr).reveil_commute_ns.charge() } == 0;
    if reprend {
        unsafe { (*from_ptr).reveil_commute_ns.range(crate::kernel::timer::monotonic_ns()); }
    }
    complete_switch_handoff();
    if reprend {
        unsafe { (*from_ptr).reveil_passe_ns.range(crate::kernel::timer::monotonic_ns()); }
    }
    // P13_PASSATION_SOUS_IF_COUPE_V1 : la passation est terminee, l'etat IF
    // de CETTE tache revient (celui d'avant sa commutation).
    if if_avant {
        interrupts::enable();
    }
}

/// Abandonne la pile de la tache courante, terminee, et remet le coeur dans
/// l'etat « aucune tache ». La porte de transition doit etre tenue.
fn abandonne_la_tache_courante(cpu_id: usize, cur: usize) -> *mut Task {
    let from_ptr = unsafe {
        let ptr = unsafe { registre_pointeur_ordonnanceur(cur) }.expect("registre: tache absente");
        // Replier AVANT de rendre `on_cpu` negatif : depuis que la
        // comptabilite d'appel systeme vit par CPU, c'est ici -- et non plus a
        // chaque `account_kernel_exit` -- que la derniere tranche de cette
        // tache devient durable. Sans ce repli, le temps passe entre le dernier
        // changement de contexte et la fin de la tache serait perdu, et pire,
        // impute a la tache suivante installee sur ce CPU.
        account_slice_end(&mut *ptr);
        deactivate_task_space(&*ptr, cpu_id);
        prepare_switch_handoff(cur, &mut *ptr, cpu_id);
        ptr
    };
    set_current_index(NO_TASK);
    // BOUCHAUD_ELECTIONS_RECENTES_V1 : le coeur passe au repos (0/0).
    crate::kernel::scheduler::elections::note(cpu_id, 0, 0, false, crate::kernel::timer::monotonic_ns());
    clear_current_process_local();
    set_current_is_kernel(false);
    efface_current_profil();
    usermode::per_cpu().current = 0;
    crate::kernel::vmm::activate_kernel();
    from_ptr
}

/// Sortie definitive vers la boucle IDLE de ce coeur (la tache courante est
/// terminee et aucune autre n'est prete).
///
/// BOUCHAUD_CONTINUATION_SYNCHRONE_V1 : la cible est TOUJOURS l'idle du
/// coeur, jamais la continuation d'un lancement synchrone. Celle-ci n'est
/// reprise que par [`reprend_continuation`], quand sa racine est terminee.
fn switch_to_kernel(raison: &'static str) -> ! {
    complete_switch_handoff();
    assert!(commence_transition_ordonnanceur(), "transition scheduler deja active");
    let cpu_id = local_cpu();
    let cur = current_index_raw();
    assert!(
        cpu_id != 0 || IDLE_BSP_PRET.load(Ordering::Acquire),
        "task: sortie definitive sur le BSP sans boucle idle amorcee (raison={})",
        raison
    );
    temoin_switch_to_kernel(cpu_id, cur, raison);
    // P13_PASSATION_SOUS_IF_COUPE_V1 : aucune IRQ entre la publication de la
    // passation et l'abandon de la pile (cette pile ne reprend jamais).
    interrupts::disable();
    let from_ptr = abandonne_la_tache_courante(cpu_id, cur);
    let target_rsp = kernel_ctx().rsp;
    unsafe { switch_context(&mut (*from_ptr).ctx.rsp, target_rsp); }
    unreachable!("task: reprise d'une tache terminee")
}

/// Sortie definitive vers la continuation du lancement synchrone, depuis la
/// mort qui la rend due. Fail-fast si elle ne l'est pas.
fn reprend_continuation(raison: &'static str) -> ! {
    complete_switch_handoff();
    assert!(commence_transition_ordonnanceur(), "transition scheduler deja active");
    let cpu_id = local_cpu();
    let cur = current_index_raw();
    let target_rsp = consomme_continuation(cpu_id, raison);
    // P13_PASSATION_SOUS_IF_COUPE_V1 : idem `switch_to_kernel`.
    interrupts::disable();
    let from_ptr = abandonne_la_tache_courante(cpu_id, cur);
    unsafe { switch_context(&mut (*from_ptr).ctx.rsp, target_rsp); }
    unreachable!("task: reprise d'une tache terminee")
}

/// Amorce la boucle idle du coeur zero, une fois pour toutes.
///
/// Les AP ont `secondary_cpu_loop` ; le BSP n'avait que la pile d'amorcage,
/// donc rien d'autre ou mener une tache morte que la continuation de `run` /
/// `run_noyau`. Cette pile-ci lui donne le meme idle qu'aux autres coeurs.
/// Contexte d'amorcage seulement, avant de garer la premiere continuation.
fn assure_idle_coeur_zero() {
    if IDLE_BSP_PRET.load(Ordering::Acquire) {
        return;
    }
    let pile: &'static mut [u8] = Box::leak(vec![0u8; KSTACK_SIZE].into_boxed_slice());
    unsafe {
        // Meme trame que `amorce_pile` : RSP % 16 == 8 a l'entree du
        // trampoline, sept mots que `switch_context` depile.
        let mut sp = ((pile.as_ptr() as u64 + KSTACK_SIZE as u64) & !0xF) as *mut u64;
        sp = sp.sub(1); *sp = 0;
        sp = sp.sub(1); *sp = idle_bsp_trampoline as *const () as usize as u64;
        // IF=1, comme la boucle des AP : `prepare_scheduler_idle` l'exige.
        sp = sp.sub(1); *sp = 0x0000_0202;
        for _ in 0..6 { sp = sp.sub(1); *sp = 0; }
        KERNEL_CTX[0].rsp = sp as u64;
    }
    IDLE_BSP_PRET.store(true, Ordering::Release);
}

extern "C" fn idle_bsp_trampoline() -> ! {
    complete_switch_handoff();
    boucle_idle(0)
}

/// Boucle idle/scheduler des AP. Le contexte `KERNEL_CTX[cpu]` est la pile de
/// cette boucle ; `switch_to_kernel` y revient lorsqu'un processus local n'a
/// plus de tache executable.
pub fn secondary_cpu_loop() -> ! {
    let cpu_id = local_cpu();
    assert!(cpu_id != 0, "task: secondary_cpu_loop sur BSP");
    boucle_idle(cpu_id)
}

/// La boucle idle d'un coeur : AP, ou BSP depuis `assure_idle_coeur_zero`.
fn boucle_idle(cpu_id: usize) -> ! {
    set_current_index(NO_TASK);
    clear_current_process_local();
    set_current_is_kernel(false);
    efface_current_profil();
    usermode::per_cpu().current = 0;

    loop {
        complete_switch_handoff();
        if !commence_transition_ordonnanceur() {
            core::hint::spin_loop();
            continue;
        }
        stall_site_set(50, current_index_raw() as u64);
        // LA CONTINUATION DUE PASSE AVANT TOUT : sa racine est terminee
        // (morte ici ou sur un autre coeur), et ce coeur est le sien.
        if continuation_due(cpu_id) {
            let cible = consomme_continuation(cpu_id, "idle");
            let kernel_rsp = &mut kernel_ctx().rsp as *mut u64;
            stall_site_clear();
            unsafe { switch_context(kernel_rsp, cible); }
            reprise_de_la_boucle_idle(cpu_id);
            continue;
        }
        // Avant le premier register() du BSP, ne meme pas materialiser TASKS :
        // cela permet d'activer les AP juste avant l'autorun sans mettre le boot
        // historique en concurrence avec une allocation secondaire.
        let aucune_tache = registre_longueur() == 0;
        if aucune_tache {
            // BOUCHAUD_P0_IDLE_WAKE_HANDSHAKE_V14
            cpu::prepare_scheduler_idle();
            termine_transition_ordonnanceur();
            stall_site_clear();
            cpu::commit_scheduler_idle();
            stall_site_set(52, current_index_raw() as u64);
            stall_site_set(53, current_index_raw() as u64);
            continue;
        }
        wake_sleepers();
        if let Some(next) = pick_next(NO_TASK, cpu_id) {
            let to_ptr = unsafe {
                let list = tasks();
                let ptr = unsafe { registre_pointeur_ordonnanceur(next) }.expect("registre: tache absente");
                finalise_task_running(&mut *ptr, cpu_id);
                ptr
            };
            set_current_index(next);
            unsafe { install(&mut *to_ptr); }
            let kernel_rsp = &mut kernel_ctx().rsp as *mut u64;
            stall_site_clear();
            unsafe { switch_context(kernel_rsp, (*to_ptr).ctx.rsp); }
            reprise_de_la_boucle_idle(cpu_id);
        } else {
            // BOUCHAUD_P0_IDLE_WAKE_HANDSHAKE_V14
            cpu::prepare_scheduler_idle();
            termine_transition_ordonnanceur();
            stall_site_clear();
            cpu::commit_scheduler_idle();
            stall_site_set(52, current_index_raw() as u64);
            stall_site_set(53, current_index_raw() as u64);
        }
    }
}

/// Ce que la boucle idle refait chaque fois qu'on la reprend.
fn reprise_de_la_boucle_idle(cpu_id: usize) {
    stall_site_set(52, current_index_raw() as u64);
    stall_site_set(53, current_index_raw() as u64);
    stall_site_set(54, SWITCH_PENDING[cpu_id].load(Ordering::Acquire) as u64);
    complete_switch_handoff();
    stall_site_set(50, current_index_raw() as u64);
    set_current_index(NO_TASK);
    clear_current_process_local();
    set_current_is_kernel(false);
    efface_current_profil();
    usermode::per_cpu().current = 0;
    stall_site_set(55, 0);
    crate::kernel::vmm::activate_kernel();
    stall_site_set(50, NO_TASK as u64);
}
