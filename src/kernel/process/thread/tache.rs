/// Le motif ecrit dans la PAGE DE GARDE de chaque pile noyau.
///
/// # Ce que la garde attrape, et ou est le temoin
///
/// La pile descend. Un debordement touche donc d'abord le HAUT de la garde,
/// juste sous le premier octet utilisable -- et c'est la que sont relus les
/// `CANARI_MOTS` mots a chaque election de la tache. Le canari precedent vivait
/// au BAS de l'allocation, c'est-a-dire a l'endroit qu'un debordement atteint
/// en DERNIER : il ne temoignait que des depassements de plus de soixante
/// kibioctets.
///
/// Le reste de la page porte le meme motif et se relit entierement quand une
/// rupture est constatee : la PROFONDEUR du debordement se lit alors dans le
/// nombre de mots reecrits, ce qui distingue « quelques centaines d'octets de
/// trop » de « `RSP` s'est perdu ».
///
/// Un double fault a ete observe sur la machine de reference avec un `RSP` qui
/// ne designait aucune pile ; sans ce motif, rien ne permet de distinguer « la
/// pile a deborde » de « quelqu'un a ecrase RSP ».
///
/// La valeur est volontairement non nulle et non repetitive : une zone remise a
/// zero, ou remplie d'un octet unique, lui ressemblerait par accident.
pub const CANARI_PILE: u64 = 0xB0C4_0D5A_FEED_1E55;

/// Mots relus a CHAQUE election de la tache, en haut de la page de garde.
///
/// Huit plutot qu'un : un debordement n'ecrit pas forcement le tout premier
/// mot, et une ecriture qui saute par-dessus un seul temoin passerait
/// inapercue. La page entiere n'est pas relue a chaque commutation -- cinq
/// cent douze lectures par changement de contexte se paieraient sur la latence
/// que le chantier ordonnanceur cherche a reduire.
pub const CANARI_MOTS: usize = 8;

/// Un fil d'execution utilisateur.
pub struct Task {
    pub tid: u32,
    pub process: Arc<Process>,
    pub state: EtatAtomique,
    /// BOUCHAUD_CYCLE_DE_VIE_V1 : tuee pendant qu'elle s'executait. Elle
    /// meurt a sa prochaine frontiere (`kernel::cycle_vie`).
    pub condamnee: Condamnation,
    /// L'attente en cours est interruptible : une tache condamnee n'y dort
    /// pas, et un tueur peut l'y tuer sur place. Pose par la tache elle-meme
    /// autour d'une attente d'appel systeme (sommeil, futex, wait4,
    /// descripteurs) ; faux pour les attentes internes du noyau.
    pub attente_interruptible: DrapeauAtomique,
    pub priorite: PrioriteAtomique,
    pub affinity_mask: u64,
    pub runq_cpu: CoeurAtomique,
    /// BOUCHAUD_ATTENTE_INTERACTIVE_OCCUPANT_V1 : la file choisie a la
    /// publication. Le vol reecrit `runq_cpu` vers le coeur voleur avant
    /// l'election ; sans ce champ, l'occupant du voleur passerait pour celui
    /// qui a fait attendre. Diagnostic seulement.
    pub file_au_pret: CoeurAtomique,
    /// Battements du vecteur de replanification de cette file a la
    /// publication (meme diagnostic).
    pub battements_au_pret: EcheanceAtomique,
    pub last_cpu: CoeurAtomique,
    pub on_cpu: CoeurSigneAtomique,
    switching_out: DrapeauAtomique,
    pub last_migration_ns: EcheanceAtomique,
    pub recent_runtime_ns: EcheanceAtomique,
    pub slice_start_ns: EcheanceAtomique,
    /// Instant ou la tache est devenue runnable sans encore avoir de CPU.
    /// Zero signifie "pas en file". Sert a la latence wake/ready-to-run NG.
    pub ready_since_ns: EcheanceAtomique,
    pub last_account_ns: EcheanceAtomique,
    /// BOUCHAUD_COMPTA_SEQLOCK_V1 : sequence de la comptabilite CPU. Impaire
    /// pendant qu'un CPU met a jour `last_account_ns`, `user_cpu_ns`,
    /// `kernel_cpu_ns` et `cpu_ns` ; un lecteur qui la voit impaire, ou
    /// changee, relit. Un seul ecrivain a la fois : le CPU de la tache.
    pub compta_seq: EcheanceAtomique,
    pub user_cpu_ns: EcheanceAtomique,
    pub kernel_cpu_ns: EcheanceAtomique,
    pub cpu_ns: [EcheanceAtomique; MAX_CPUS],
    pub in_kernel: DrapeauAtomique,
    /// BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2 : vrai de l'entree d'un appel
    /// systeme jusqu'APRES sa livraison de signaux (`deliver_pending`), en
    /// TEMPS REEL. `in_kernel` n'est qu'un instantane pris au repli de la
    /// tranche : pour un fil en cours d'execution il peut dater d'avant son
    /// appel systeme (mesure : 4 vols de SIGCHLD sur 30 passages de
    /// sigchld-multifil-probe, fil principal `Ready`, `in_kernel=false`,
    /// en train d'executer `poll`). Ecrit par son seul fil.
    pub en_appel_systeme: DrapeauAtomique,
    /// BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2 : le fil dort dans une attente qui
    /// REND LA MAIN sur signal (`poll`, `select`, `epoll_wait`, sommeil
    /// signalable, attente native) : un signal de processus peut l'y
    /// attendre. Pas `wait4` ni `futex`, qui se rendorment. Ecrit par son
    /// seul fil (garde `AttenteSignalable`).
    pub attente_signalable: DrapeauAtomique,
    /// BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2 : fin de la reservation d'un signal au
    /// fil principal, posee par CE fil quand il le lui laisse ; sa prochaine
    /// attente est bornee par elle (`borne_par_reservation`), pour qu'il
    /// livre lui-meme si le principal ne l'a pas pris. 0 : aucune. Ecrit et
    /// lu par son seul fil.
    pub echeance_reservation_ns: EcheanceAtomique,
    pub context_switches: EcheanceAtomique,
    pub migrations: EcheanceAtomique,
    pub frame: TrapFrame,
    pub ctx: Context,
    kstack: Vec<u8>,
    pub kstack_top: u64,
    fpu: Vec<u8>,
    fpu_area: u64,
    pub fs_base: u64,
    /// Voir `usermode::pose_gs_programme`.
    pub gs_base: u64,
    pub clear_child_tid: u64,
    /// `set_robust_list` : la liste des verrous robustes tenus, dans l'espace du
    /// programme (`abi::robuste`). Lue et ecrite par ce seul fil.
    pub liste_robuste: u64,
    pub futex_key: EcheanceAtomique,
    pub wait_queue_key: CleAtomique,
    pub wake_deadline_ns: EcheanceAtomique,
    /// BOUCHAUD_SIGMASQUE_PAR_FIL_V1 : signaux bloques par CE fil
    /// (`rt_sigprocmask`, masque du gestionnaire en cours, `rt_sigsuspend`).
    /// POSIX : le masque appartient au fil, les signaux en attente et les
    /// actions au processus. Ecrit par son seul fil ; lu par les autres pour
    /// choisir qui prend un signal de processus. Herite du createur
    /// (`clone`, `fork`), conserve par `execve`.
    pub masque_signaux: EcheanceAtomique,
    /// BOUCHAUD_SIGNAL_CIBLE_V1 : signaux adresses a CE fil (`tkill`,
    /// `tgkill`), bit n-1 pour le signal n. Lui seul les livre. Pose par
    /// n'importe quel fil (`fetch_or`), retire par le sien (`fetch_and`).
    ///
    /// Ce qu'ils disent est dans `infos_fil` ; un bit ne change que sous ce
    /// verrou, et se lit sans lui.
    pub signaux_fil: AtomicU64,
    pub infos_fil: SpinLock<crate::kernel::signal::FileSignaux>,
    /// Pile de signal alternative (`sigaltstack`) : propre au fil, perdue a
    /// l'`execve`, heritee par `fork`. Lue et ecrite par lui seul.
    pub pile_signaux: crate::kernel::signal::PileSignaux,
    /// Attente `futex` en cours : le parking relit `signaux_fil` apres s'etre
    /// publie. Ecrit par son seul fil.
    pub attente_futex: DrapeauAtomique,
    pub waiting_for_child: DrapeauAtomique,
    pub fresh: bool,
    pub ticks_cpu: EcheanceAtomique,
    pub noyau: bool,
    /// Cette tache noyau peut-elle etre executee par un autre coeur que le zero ?
    ///
    /// Faux par defaut, et ce defaut n'est pas de la prudence de facade : les
    /// taches noyau historiques -- le bureau au premier rang -- supposent le
    /// coeur zero, et leur affinite est ecrite en dur a l'enregistrement.
    ///
    /// Le mettre a vrai est une DECLARATION : ce travail ne depend d'aucun
    /// etat propre au coeur zero. Un travailleur ainsi marque peut etre pris
    /// par n'importe quel coeur en ligne, ce qui est la seule facon qu'il ait
    /// de tourner quand le coeur zero n'est pas, lui, dans l'ordonnanceur.
    pub migrable: bool,
    /// BOUCHAUD_P0_REVEIL_CIBLE_V1
    ///
    /// Cette tache exige-t-elle une LATENCE DE REVEIL courte ?
    ///
    /// C'est une PROPRIETE declaree, et non un nom reconnu par
    /// l'ordonnanceur. Le fil `usb-hid` la porte aujourd'hui ; l'audio, le
    /// compositeur et tout service temps reel souple la demanderont de la
    /// meme facon, sans qu'une seule ligne du scheduler ait a connaitre leur
    /// existence.
    ///
    /// Elle ne donne PAS une priorite permanente. Elle donne un placement au
    /// reveil et le droit de couper un occupant -- l'un et l'autre bornes par
    /// `scheduler::reveil::BUDGET_ACTIVATION_NS`, que la tache perd des
    /// qu'elle se met a calculer.
    pub latency_sensitive: DrapeauAtomique,
    /// Temps processeur consomme depuis le dernier reveil.
    ///
    /// Lu et remis a zero par `publish_ready` : sa valeur au moment d'une
    /// publication est donc exactement ce que l'activation PRECEDENTE a
    /// consomme. C'est le budget qui desarme le privilege.
    pub budget_reveil_ns: EcheanceAtomique,
    /// Temps processeur consomme depuis le dernier VRAI reveil : une remise en
    /// file apres preemption ne le remet pas a zero. Court pour un rendu qui
    /// dort entre deux images, sans borne pour un calcul : c'est la mesure que
    /// lit le repartiteur graphique (`charges_graphiques`).
    pub salve_ns: EcheanceAtomique,
    /// Emplacement de la tache dans le registre (pose a l'enregistrement) : la comptabilite du
    /// partage pondere facture CETTE tache, jamais celle que `CURRENT` designe au moment du repli.
    pub emplacement: core::sync::atomic::AtomicUsize,
    /// BOUCHAUD_ATTRIBUTION_REVEIL_V1 : l'instant ou le balayage des
    /// echeances a rendu cette tache prete (0 : pas encore, pour le sommeil
    /// en cours) ...
    pub reveil_pret_ns: EcheanceAtomique,
    /// ... et sa premiere election apres cet instant.
    pub reveil_elu_ns: EcheanceAtomique,
    /// BOUCHAUD_REPRISE_DECOUPEE_V1 : ... le retour de `switch_context` dans
    /// cette tache apres l'election, puis la fin de `complete_switch_handoff`.
    pub reveil_commute_ns: EcheanceAtomique,
    pub reveil_passe_ns: EcheanceAtomique,
    /// ... et qui tenait le coeur quand le balayage l'a reveillee
    /// (`attribution_reveil::empaquete_par`).
    pub reveil_par: EcheanceAtomique,
    /// BOUCHAUD_IPC_ATTRIBUTION_V1 (instrumentation SEULE, aucune decision
    /// d'ordonnancement ne la lit) : a chaque election, l'instant de mise en
    /// file (`ready_since_ns`) et l'instant d'election, gardes pour que
    /// l'attente native qui reprend puisse decouper sa latence.
    pub ipc_file_ns: EcheanceAtomique,
    pub ipc_elu_ns: EcheanceAtomique,
    /// Son pire reveil de sommeil depuis le dernier `/proc/self/reveil`.
    pub attribution_reveil: crate::kernel::attribution_reveil::Registre,
    /// BOUCHAUD_ATTRIBUTION_REVEIL_V2 : la ventilation de ses reveils en
    /// retard, et la liste de ceux que le temps manquant hors de l'invite a
    /// contamines.
    pub ventilation_reveil: crate::kernel::attribution_reveil::RegistreVentilation,
    /// BOUCHAUD_PREUVE_HOTE_V1 : comptes cumules du fil (`/proc/self/fil`).
    pub comptes_fil: crate::kernel::attribution_reveil::ComptesFil,
    entree_noyau: Option<fn() -> !>,
    /// BOUCHAUD_NOYAU_RELEVE_V1 : les verrous dormants tenus (`Dette`), et ou
    /// ce fil reprend s'il panique (0 : nulle part).
    pub dettes: core::sync::atomic::AtomicU32,
    suite_panique: core::sync::atomic::AtomicUsize,
}

