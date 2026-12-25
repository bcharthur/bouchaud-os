// La table des taches vit desormais dans `registre.rs` : un tableau
// d'emplacements a adresse stable, lisibles sans verrou. `static mut TASKS`
// etait un `Vec` que rien ne protegeait -- c'est le gros verrou, pris par tous
// ses appelants, qui le rendait sur, et c'est precisement ce dont on sort.
/// Tous les processus vivants ou zombies.
static PROCESSES: SpinLock<Vec<Arc<Process>>> = SpinLock::new(Vec::new());


const NO_TASK: usize = usize::MAX;
const MAX_CPUS: usize = smp::MAX_CPUS;
static CURRENT: [AtomicUsize; MAX_CPUS] = [const { AtomicUsize::new(NO_TASK) }; MAX_CPUS];
/// Comptabilite du temps CPU de la tache en cours, tenue PAR CPU.
///
/// # Pourquoi elle ne vit plus sur la `Task`
///
/// `account_kernel_enter`/`account_kernel_exit` encadrent chaque appel systeme.
/// Ils passaient par `current()`, donc par `TASKS`, donc exigeaient le gros
/// verrou -- et un appel systeme LIBERE le prenait alors deux fois, une a
/// l'entree et une a la sortie, la ou un appel non libere le prend une seule
/// fois et le garde. La mesure du lot precedent l'a chiffre : 130 000
/// acquisitions contre 387 000 pour le meme travail, sans gain de debit. Tant
/// que la comptabilite reste la, liberer un appel court ne peut pas payer.
///
/// # Ce que ce bloc contient
///
/// Le strict minimum pour dater les frontieres et cumuler les deltas :
///
///  * `COMPTA_DEBUT_NS` -- instant de la derniere frontiere sur ce CPU ;
///  * `COMPTA_USER_NS` / `COMPTA_NOYAU_NS` -- deltas accumules, pas encore
///    replies dans la `Task` ;
///  * `COMPTA_EN_NOYAU` -- de quel cote du mur on se trouve maintenant.
///
/// Aucune `Task` n'est touchee : ni lecture, ni ecriture, ni reference.
///
/// # Quand cela redevient durable
///
/// Au changement de contexte, sous la transition locale qui garantit la
/// propriete des deux taches : [`account_slice_end`] replie les compteurs dans
/// la tache sortante, [`finalise_task_running`] les rearme pour l'entrante. Les
/// totaux `user_cpu_ns`, `kernel_cpu_ns` et `cpu_ns[cpu]` restent donc EXACTS ;
/// seule leur cadence de mise a jour change.
///
/// Et cela ne se voit nulle part, parce que le seul lecteur, `mesure_processus`,
/// ajoute deja la tranche en cours : `live = now - task.last_account_ns`.
/// `last_account_ns` marquant desormais le debut de la tranche non repliee,
/// `live` couvre exactement ce que les compteurs par CPU retiennent. La somme
/// rendue est identique a l'octet pres.
static COMPTA_DEBUT_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

/// BOUCHAUD_PREUVE_HOTE_V1 : l'indice + 1 de la tache courante (contexte
/// de tache), tel que `courant_imputable` le range dans le journal.
pub fn indice_courant() -> u32 {
    let index = current_index_raw();
    if index == NO_TASK || index >= u32::MAX as usize { 0 } else { index as u32 + 1 }
}

/// BOUCHAUD_PREUVE_HOTE_V1 : la tache installee sur `cpu` (indice + 1 ; 0 :
/// aucune) et le debut de sa tranche en cours (aucune tranche armee : coeur
/// arrete sur `hlt`, rien a imputer). Deux atomiques, rien d'autre :
/// appelable en interruption, avant la frontiere du mode amorcage.
pub fn courant_imputable(cpu: usize) -> crate::kernel::attribution_reveil::Courant {
    use crate::kernel::attribution_reveil::Courant;
    if cpu >= MAX_CPUS {
        return Courant::default();
    }
    let depuis_ns = COMPTA_DEBUT_NS[cpu].load(Ordering::Relaxed);
    let index = CURRENT[cpu].load(Ordering::Acquire);
    if depuis_ns == 0 || index == NO_TASK || index >= u32::MAX as usize {
        return Courant::default();
    }
    Courant { tache: index as u32 + 1, depuis_ns }
}
/// Temps CUMULE par processeur, utilisateur et noyau, depuis le demarrage.
///
/// BOUCHAUD_C29_PROC_STAT_CUMULATIF
///
/// Les compteurs `COMPTA_*` ci-dessous sont des FRAGMENTS : remis a zero a
/// chaque repli de tranche, parce qu'ils servent a imputer le temps a la
/// TACHE. Le total de `/proc/stat` etait donc calcule en sommant les
/// `user_cpu_ns` des taches VIVANTES -- une somme d'ou une tache disparait
/// quand elle meurt, en emportant tout ce qu'elle avait consomme.
///
/// Ces compteurs-ci ne peuvent pas reculer : ils sont alimentes au moment ou
/// le temps est impute, et rien ne les relit pour les diminuer. Une tache qui
/// meurt ne retire rien.
///
/// Pourquoi cela compte pour un navigateur : `user` et `system` sont lus pour
/// EUX-MEMES par un moniteur de charge, et des processus y meurent sans
/// cesse -- un onglet qu'on ferme, un WebWorker qui finit, un ImageDecoder
/// recycle. Une courbe de charge utilisateur qui recule a chaque fermeture
/// d'onglet est fausse, meme si le total `user+system+idle` continue de
/// croitre parce que `idle` domine.
pub static CUMUL_USER_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
pub static CUMUL_NOYAU_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

/// Le temps qu'un RECYCLAGE D'EMPLACEMENT retire de la somme des vivants.
///
/// BOUCHAUD_C33_L_ECART_INEXPLIQUE
///
/// `TEMPS_MORT_NS` n'expliquait que 18 ms d'un ecart mesure a 1113 ms entre
/// le cumulatif et la somme des vivants. Le reste vient d'ailleurs, et tant
/// qu'on ne sait pas d'ou, on ne sait pas non plus si le cumulatif est juste.
///
/// `registre_ajoute` recycle un emplacement en ECRASANT l'incarnation
/// precedente (`*ancienne = *tache`). Ses compteurs disparaissent alors de la
/// somme des vivants. Si elle etait deja zombie, `TEMPS_MORT_NS` l'avait
/// comptee -- l'ajouter ici la compterait deux fois. Ce compteur-ci ne prend
/// donc QUE les incarnations ecrasees sans etre passees par la mort.
pub static TEMPS_RECYCLE_NS: AtomicU64 = AtomicU64::new(0);

/// Combien de fois `user + system` a depasse la capacite CPU ecoulee.
///
/// BOUCHAUD_C30_PAS_DE_SATURATION_MUETTE
///
/// `idle = capacite - (user + system)` est calcule par `saturating_sub`. Ce
/// choix est juste -- une inactivite negative n'a pas de sens -- mais il est
/// MUET : le jour ou un double comptage ferait passer `user + system`
/// au-dessus du temps reellement ecoule, la soustraction rendrait zero et
/// `/proc/stat` aurait l'air parfaitement sain.
///
/// Un compteur cumulatif ne peut se tromper que d'une facon : compter deux
/// fois. C'est exactement le defaut qui a ete corrige dans le livre des
/// fautes, et il n'y a aucune raison de croire ce chemin-ci a l'abri.
///
/// Ce compteur rend le depassement VISIBLE au lieu de le saturer en silence.
/// Sa valeur normale est zero.
pub static DEPASSEMENT_CAPACITE: AtomicU64 = AtomicU64::new(0);

/// Le pire depassement observe, en nanosecondes.
///
/// Le nombre d'occurrences ne dit pas l'ampleur : un depassement d'une
/// microseconde est un arrondi entre deux horloges, un depassement d'une
/// seconde est un bogue de comptabilite.
pub static DEPASSEMENT_PIRE_NS: AtomicU64 = AtomicU64::new(0);

static COMPTA_USER_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static COMPTA_NOYAU_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static COMPTA_EN_NOYAU: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
/// BOUCHAUD_COMPTA_SEQLOCK_V1 : sequence du bloc ci-dessus ET des cumuls
/// `CUMUL_USER_NS` / `CUMUL_NOYAU_NS` de ce coeur, impaire pendant leur mise
/// a jour (frontieres d'appel systeme, sections de tache). Un seul ecrivain :
/// le coeur lui-meme, interruptions masquees.
static COMPTA_SEQ_CPU: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

/// « Une tache qui etait sur ce CPU vient d'etre marquee zombie. »
///
/// `retire_current_if_zombie` s'execute a la sortie de CHAQUE appel systeme et
/// lisait `current().state`, donc la table des taches, donc le gros verrou --
/// pour une condition qui est fausse presque toujours. Le drapeau rend le
/// chemin commun a une seule lecture atomique.
///
/// Il est pose par [`marque_zombie`], qui connait le CPU de la tache (`on_cpu`), et efface par [`mark_task_running`] quand une
/// nouvelle tache prend le CPU. Une tache qui tourne ne peut pas changer de CPU
/// sans passer par un changement de contexte, et un zombie n'est jamais
/// reordonnance : le drapeau designe donc bien la tache courante de ce CPU.
static RETRAITE_DEMANDEE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];


/// Fois ou le domaine CPU-local n'a PAS su repondre, et ou l'appelant a du
/// retomber sur `current_process()`.
///
/// Sans ce compteur, « l'identite est servie sans verrou » est une intention.
/// Avec lui, c'est une mesure : si le repli est frequent, le gain annonce
/// n'existe pas, et on le voit dans `smpstat` au lieu de le deduire d'un
/// chronometre.
static IDENTITE_REPLI: AtomicU64 = AtomicU64::new(0);

/// Nombre de replis du domaine CPU-local vers `current_process()`.
pub fn identite_repli() -> u64 {
    IDENTITE_REPLI.load(Ordering::Relaxed)
}


static CURRENT_PROCESS: [SpinLockIrq<Option<Arc<Process>>>; MAX_CPUS] =
    [const { SpinLockIrq::new(None) }; MAX_CPUS];
// BOUCHAUD_GATE0_POST_SWITCH_HANDOFF_V2
/// Tache dont CE CPU est en train d'abandonner la pile.
///
/// Invariant Gate 0 : tant que cette case n'est pas completee depuis la pile
/// entrante, la tache sortante garde `on_cpu >= 0`, `switching_out = true` et
/// n'apparait dans AUCUNE runqueue. La publication n'arrive qu'apres le
/// `mov rsp, rsi` de switch_context, jamais apres le seul `mov [rdi], rsp`.
static SWITCH_PENDING: [AtomicUsize; MAX_CPUS] =
    [const { AtomicUsize::new(NO_TASK) }; MAX_CPUS];
/// P13_REMISE_SANS_DEMANDE_V1 : la sortante de `SWITCH_PENDING` etait-elle
/// deja prete a la preparation (preemptee ou cedee) ? Sinon elle se bloquait,
/// et une publication a la completion est un reveil concurrent.
/// BOUCHAUD_COEUR_PHYSIQUE_LIBRE_V1 : ou publier la sortante, sinon ici (`NO_TASK`).
static SWITCH_ACCUEIL: [AtomicUsize; MAX_CPUS] = [const { AtomicUsize::new(NO_TASK) }; MAX_CPUS];
static SWITCH_REMISE: [AtomicBool; MAX_CPUS] =
    [const { AtomicBool::new(false) }; MAX_CPUS];
/// Porte locale du changement de contexte.
///
/// Le BKL serialisait aussi, par accident, une tache et l'IRQ qui l'interrompt
/// sur le MEME CPU. Une porte par CPU suffit pour cette propriete : elle est
/// prise avant l'election, reste publiee pendant le changement de pile, puis
/// est rendue par la continuation entrante. Aucun verrou RAII ne traverse
/// `switch_context`.
static TRANSITION_ORDONNANCEUR: [AtomicBool; MAX_CPUS] =
    [const { AtomicBool::new(false) }; MAX_CPUS];
static TRANSITIONS_ORDONNANCEUR: AtomicU64 = AtomicU64::new(0);
static TRANSITIONS_ORDONNANCEUR_REFUSEES: AtomicU64 = AtomicU64::new(0);
static NEXT_TID: AtomicU32 = AtomicU32::new(100);
/// Le contexte IDLE de chaque coeur, et RIEN D'AUTRE.
///
/// BOUCHAUD_CONTINUATION_SYNCHRONE_V1. Sur un AP c'est la pile de
/// `secondary_cpu_loop` ; sur le BSP, celle de la boucle idle dediee que
/// `assure_idle_coeur_zero` amorce au premier lancement synchrone.
/// `switch_to_kernel` y mene TOUTE tache qui sort sans successeur pret.
///
/// Il servait aussi, sur le BSP, de continuation a `run` / `run_noyau` : la
/// mort de n'importe quelle tache du coeur zero, faute d'autre tache prete,
/// reprenait alors le lancement synchrone d'un autre -- incident TRIGKEY,
/// `RUN_NOYAU_RETOUR nom=desktop fil_mort=0` a T+60,519 s.
static mut KERNEL_CTX: [Context; MAX_CPUS] = [Context { rsp: 0 }; MAX_CPUS];

// LA CONTINUATION D'UN LANCEMENT SYNCHRONE, ET SON PROPRIETAIRE.
//
// `run` / `run_noyau` garent ici la pile d'amorcage qui les a appeles. Elle
// n'est reprise QUE lorsque sa racine est terminee (`continuation_due`), et
// seulement sur le coeur qui l'a garee : soit par la mort meme qui la rend
// due (`reprend_continuation`), soit par la boucle idle de ce coeur.
//
// Racine = le PROCESSUS racine (ses fils d'execution), pas sa descendance.
//
// Propriete : posee par le contexte d'amorcage (LIBRE -> GAREE), consommee
// une fois (GAREE -> LIBRE) par le coeur `CONTINUATION_CPU`. Un seul
// lancement synchrone a la fois : `run_noyau` refuse depuis une tache, et le
// contexte d'amorcage est unique.
static mut CONTINUATION: Context = Context { rsp: 0 };
const CONTINUATION_LIBRE: u8 = 0;
const CONTINUATION_GAREE: u8 = 1;
static CONTINUATION_ETAT: AtomicU8 = AtomicU8::new(CONTINUATION_LIBRE);
/// Pid de la racine attendue.
static CONTINUATION_RACINE: AtomicU32 = AtomicU32::new(0);
static CONTINUATION_CPU: AtomicUsize = AtomicUsize::new(0);
/// Sorties menees a la boucle idle PENDANT qu'une continuation etait garee :
/// exactement l'evenement qui, avant, la reprenait a tort.
static DETOURS_IDLE: AtomicU64 = AtomicU64::new(0);
/// Morts (passages a `Zombie`) depuis le demarrage. Seule une mort peut rendre
/// une racine terminee : la boucle idle ne rebalaie les taches que si ce
/// compteur a bouge depuis son dernier constat negatif.
static MORTS: AtomicU64 = AtomicU64::new(0);
/// Valeur de `MORTS` au dernier constat « continuation pas encore due ».
static CONTINUATION_EPOQUE_VUE: AtomicU64 = AtomicU64::new(u64::MAX);
/// Instant (ms) de la derniere reprise de continuation, pour les bancs.
static DERNIERE_REPRISE_MS: AtomicU64 = AtomicU64::new(0);
/// Lignes `SWITCH_TO_KERNEL` encore permises : evenements rares, borne dure.
static TEMOINS_SWITCH_KERNEL: AtomicU32 = AtomicU32::new(32);
/// La boucle idle du coeur zero est-elle amorcee ?
static IDLE_BSP_PRET: AtomicBool = AtomicBool::new(false);
static NEED_RESCHED: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static CURRENT_IS_KERNEL: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
// BOUCHAUD_P0_REVEIL_CIBLE_V1
//
// LE PROFIL DE L'OCCUPANT, EN ATOMIQUES PAR COEUR
//
// `publish_ready` doit savoir QUI occupe le coeur d'accueil pour decider s'il
// faut le couper. Lire `tasks()[CURRENT[cible]]` depuis un autre coeur
// reviendrait a dereferencer la tache d'autrui pendant qu'elle commute --
// exactement ce que `running_user_cpu_mask` evite deja, et pour la meme
// raison : ce chemin s'execute aussi depuis une IRQ.
//
// Trois atomiques ecrites a l'installation suffisent, et elles sont ecrites
// par le coeur qui installe, donc sans course avec lui-meme.
static CURRENT_SENSIBLE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static CURRENT_INTERACTIVE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static CURRENT_DEPUIS_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static TOURS_INTERACTIFS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static RUNQ_STEALS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static CPU_MIGRATIONS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static STEAL_ATTEMPTS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static STEAL_REJECT_BALANCE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static STEAL_REJECT_AFFINITY: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
// BOUCHAUD_C2_REFUS_DE_VOL_DISTINCTS_V1
//
// Une tache RETIREE de la file du donneur puis REMISE : elle n'etait plus
// eligible, ou avait deja change de coeur. C'est du travail pur perdu -- le
// retrait, l'examen et la remise -- et ce chemin n'incrementait RIEN. La
// campagne qui a suivi l'abaissement du seuil montre 22 retraits pour 4 vols
// aboutis : les 18 autres etaient donc invisibles.
static STEAL_REJECT_INELIGIBLE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
// Course perdue : identite perimee entre le retrait et la lecture, ou tache
// revendiquee par un autre coeur. Distinct d'un refus d'EQUILIBRE -- ici il y
// avait bien du travail a prendre, quelqu'un a ete plus rapide.
static STEAL_REJECT_COURSE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// Echeance avant laquelle un CPU ne rescane pas les donneurs apres un echec.
/// Le reveil d'une tache locale contourne naturellement ce chemin.
static STEAL_RETRY_AFTER_NS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

/// Temporisation apres un scan de donneurs qui n'avait rien a prendre.
///
/// Ce scan est en O(nombre de CPU) et se fait sous la transition locale a
/// chaque `pick_next` dont la file locale est vide -- c'est-a-dire en
/// permanence sur un CPU peu charge. Deux millisecondes, la meme valeur que le
/// refus de candidat qui existait deja : assez pour ne pas rescaner a chaque
/// commutation, assez court pour qu'un desequilibre reel soit repris avant un
/// quantum.
///
/// Cette temporisation ne peut pas retarder du travail LOCAL : la file locale
/// est videe avant elle, sans condition. Elle ne differe qu'un reequilibrage.
const STEAL_BACKOFF_STERILE_NS: u64 = 2_000_000;

#[derive(Clone, Copy)]
struct SmpSamplePrevious {
    t_ns: u64,
    ctx: u64,
    migrations: [u64; MAX_CPUS],
    steal_ok: [u64; MAX_CPUS],
    steal_try: [u64; MAX_CPUS],
    reject_balance: [u64; MAX_CPUS],
    reject_affinity: [u64; MAX_CPUS],
    page_faults: [u64; MAX_CPUS],
    tlb: u64,
    gpu_presents: u64,
    gpu_bytes: u64,
    irq_preemptions: u64,
    deferred_preemptions: u64,
}

static mut SMP_SAMPLE_PREVIOUS: Option<SmpSamplePrevious> = None;

static CONTEXT_SWITCHES: AtomicU64 = AtomicU64::new(0);

/// Commutations de contexte depuis le demarrage (BOUCHAUD_CR3_MEME_ESPACE_V1).
pub fn context_switches() -> u64 { CONTEXT_SWITCHES.load(Ordering::Relaxed) }
static IRQ_PREEMPTIONS: AtomicU64 = AtomicU64::new(0);
static DEFERRED_PREEMPTIONS: AtomicU64 = AtomicU64::new(0);
static WM_HEARTBEAT_TICK: AtomicU64 = AtomicU64::new(0);
static WM_WATCHDOG_ARMED: AtomicBool = AtomicBool::new(false);
static WM_LAST_WARNING_TICK: AtomicU64 = AtomicU64::new(0);

// BOUCHAUD_SMP4_STALL_PROBE_V1
// phase: 0=hors syscall, 1=attente BKL, 2=dans ABI avec BKL.
const STALL_NO_SYSCALL: u64 = u64::MAX;
// BOUCHAUD_P0_BKL_ENREGISTREUR_V1
//
// PID de la tache installee sur ce CPU, lisible SANS verrou.
//
// `CURRENT_PROCESS[cpu]` est derriere un `Mutex` : le lire depuis le chemin
// chaud du gros verrou pourrait bloquer sur le verrou qu'on est en train
// d'instrumenter. `install()` connait deja le pid ; il le depose ici, ce qui
// coute un `store` relaxe par changement de contexte.
static PID_LOCAL: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

/// PID de la tache installee sur `cpu`, sans verrou et sans `rdmsr`.
///
/// L'index est passe par l'appelant : `local_cpu()` lit GS via `rdmsr`, et
/// l'enregistreur de vol du BKL connait deja son CPU. Le refaire lire coutait
/// une sortie de machine virtuelle par transition enregistree.
pub fn pid_pour_sonde(cpu: usize) -> u64 {
    PID_LOCAL[cpu.min(MAX_CPUS - 1)].load(Ordering::Relaxed)
}

static STALL_SYSCALL_NR: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(STALL_NO_SYSCALL) }; MAX_CPUS];
static STALL_SYSCALL_PHASE: [AtomicU32; MAX_CPUS] =
    [const { AtomicU32::new(0) }; MAX_CPUS];
static STALL_SYSCALL_TICK: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];

// BOUCHAUD_SMP4_OWNER_SITE_PROBE_V2
// Site noyau courant par CPU, uniquement pour diagnostic.
// 0=aucun/user, 21=page fault+BKL, 31=IPI+BKL, 41=preempt+BKL,
// 50=AP loop+BKL, 52=AP retour switch avant reacquire, 53=AP post-reacquire,
// 54=complete_switch_handoff, 55=activate_kernel, 61=timer+BKL.
static STALL_KERNEL_SITE: [AtomicU32; MAX_CPUS] =
    [const { AtomicU32::new(0) }; MAX_CPUS];
static STALL_KERNEL_AUX: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];

// BOUCHAUD_SMP4_OWNER_PROVENANCE_PROBE_V3
// Heartbeat IPI : capture avant toute tentative de BKL. Si l'age IPI du
// CPU proprietaire explose, il ne prend plus ses interruptions.
static STALL_IPI_COUNT: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static STALL_IPI_TICK: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static STALL_IPI_RIP: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static STALL_IPI_USER: [AtomicU32; MAX_CPUS] =
    [const { AtomicU32::new(0) }; MAX_CPUS];

// Compteurs page-fault. begin/done mesurent le handler ; file begin/done
// encadrent exactement fs::backing::read_at dans le demand paging.
static STALL_PF_BEGIN: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static STALL_PF_DONE: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static STALL_PF_FAIL: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static STALL_PF_FILE_BEGIN: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
static STALL_PF_FILE_DONE: [AtomicU64; MAX_CPUS] =
    [const { AtomicU64::new(0) }; MAX_CPUS];
