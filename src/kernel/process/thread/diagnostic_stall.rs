#[inline]
pub fn stall_site_set(site: u32, aux: u64) {
    let cpu = local_cpu();
    STALL_KERNEL_AUX[cpu].store(aux, Ordering::Release);
    STALL_KERNEL_SITE[cpu].store(site, Ordering::Release);
    if site != 0 {
        STALL_SITE_TENUE[cpu].store(site, Ordering::Release);
    }
}

/// Dernier site NON NUL marque sur ce CPU depuis la prise du verrou.
///
/// `stall_site_courant` seul ne suffit pas a attribuer une tenue : le site est
/// souvent efface avant que le verrou soit relache, et la jauge de tenue
/// maximale rendait alors un zero orphelin. Celui-ci ne repart de zero qu'a
/// l'acquisition suivante.
static STALL_SITE_TENUE: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];

/// Site le plus recent marque pendant la tenue en cours.
#[inline]
pub fn stall_site_de_la_tenue() -> u32 {
    STALL_SITE_TENUE[local_cpu()].load(Ordering::Acquire)
}

/// Ouvre une nouvelle tenue : le site attribue repart de zero.
#[inline]
pub fn stall_site_tenue_reset() {
    STALL_SITE_TENUE[local_cpu()].store(0, Ordering::Release);
}

/// Site noyau marque sur CE CPU, pour attribuer une tenue de verrou.
#[inline]
pub fn stall_site_courant() -> u32 {
    STALL_KERNEL_SITE[local_cpu()].load(Ordering::Acquire)
}

#[inline]
pub fn stall_site_clear() {
    STALL_KERNEL_SITE[local_cpu()].store(0, Ordering::Release);
}

/// Marqueur de site pose depuis une interruption, rendu en sortant.
///
/// Une interruption s'execute *dans* le contexte qu'elle interrompt. Ecrire
/// `STALL_KERNEL_SITE` depuis le gestionnaire puis l'effacer detruit donc le
/// marqueur pose par la tache interrompue — et le timer le fait mille fois par
/// seconde. C'est exactement pourquoi `[SMP-STALL] site=0:0x0` n'a jamais rien
/// dit d'un blocage : au moment ou la sonde lit le champ, la derniere IRQ
/// vient de le remettre a zero. C'est aussi pourquoi `max_hold_site` designait
/// 31 (le marqueur de l'IPI) au lieu du code qui tenait reellement le verrou :
/// `stall_site_set` ecrase aussi `STALL_SITE_TENUE`.
///
/// Le gestionnaire sauve donc les trois champs a l'entree et les rend a la
/// sortie. Pendant l'interruption le site decrit l'interruption ; apres, il
/// decrit de nouveau la tache.
pub struct SiteIrq {
    cpu: usize,
    site: u32,
    aux: u64,
    tenue: u32,
}

impl SiteIrq {
    /// Sauve le site du contexte interrompu, puis marque celui de l'IRQ.
    #[inline]
    pub fn enter(site: u32, aux: u64) -> Self {
        let cpu = local_cpu();
        let garde = Self {
            cpu,
            site: STALL_KERNEL_SITE[cpu].load(Ordering::Acquire),
            aux: STALL_KERNEL_AUX[cpu].load(Ordering::Acquire),
            tenue: STALL_SITE_TENUE[cpu].load(Ordering::Acquire),
        };
        stall_site_set(site, aux);
        garde
    }
}

impl Drop for SiteIrq {
    #[inline]
    fn drop(&mut self) {
        STALL_KERNEL_AUX[self.cpu].store(self.aux, Ordering::Release);
        STALL_KERNEL_SITE[self.cpu].store(self.site, Ordering::Release);
        STALL_SITE_TENUE[self.cpu].store(self.tenue, Ordering::Release);
    }
}

#[inline]
fn local_cpu() -> usize {
    usermode::cpu_index().min(MAX_CPUS - 1)
}

// BOUCHAUD_INDICE_COURANT_ATOMIQUE_V1 -- C14 (registre de convergence).
//
// `CURRENT[local_cpu()]` se lit en DEUX temps : le coeur, puis sa case. Avec
// les interruptions ouvertes, une preemption entre les deux -- permise a un
// fil noyau autour du `hlt` (`accorde_preemption_noyau`) -- le migre, et il lit
// la case de son ANCIEN coeur : la tache qui y tourne maintenant, pas lui.
// `rearme_compta_apres_idle` et `suspend_compta_pour_idle`, qui lisent l'indice
// interruptions ouvertes, ouvraient ou fermaient alors la comptabilite d'une
// AUTRE tache, depuis un autre coeur : paniques `compta: ecrivain concurrent`
// (la victime) et `compta: ouverture par un autre coeur` (le fautif), TCG SMP2,
// campagne 2/3 40664393044 et 2 demarrages sur 576 (40675459416).
// Interruptions masquees, le coeur et sa case sont lus sans migration possible ;
// l'indice rendu est alors celui de la tache qui s'execute, et il le reste
// apres une migration (c'est elle qui migre). Meme forme que
// `contexte_execution`.
#[inline]
fn current_index_raw() -> usize {
    interrupts::without_interrupts(|| CURRENT[local_cpu()].load(Ordering::Acquire))
}

// BOUCHAUD_BUREAU_RELEVE_V1 : quel fil est le bureau.
static BUREAU: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(NO_TASK);

/// Le fil appelant devient le bureau.
pub fn declare_bureau() { BUREAU.store(current_index_raw(), Ordering::Release); }
pub fn bureau_parti() { BUREAU.store(NO_TASK, Ordering::Release); }
pub fn est_le_bureau() -> bool {
    let b = BUREAU.load(Ordering::Acquire);
    b != NO_TASK && b == current_index_raw()
}

/// BOUCHAUD_NOYAU_RELEVE_V1 : ce que le fil tient et devra rendre. Une panique
/// n'execute aucun destructeur ; ce compte dit si elle laisse un verrou pris.
pub struct Dette(Option<&'static Task>);

impl Dette {
    pub fn prend() -> Self {
        let t = try_current();
        if let Some(t) = t { t.dettes.fetch_add(1, Ordering::Relaxed); }
        Self(t)
    }
    /// Le porteur, comme `moi` le rend.
    pub fn porteur(&self) -> usize { self.0.map_or(0, |t| t as *const Task as usize) }
}

impl Drop for Dette {
    fn drop(&mut self) { if let Some(t) = self.0 { t.dettes.fetch_sub(1, Ordering::Relaxed); } }
}

/// Le fil appelant, pour le comparer a un porteur (0 : aucun).
pub fn moi() -> usize { try_current().map_or(0, |t| t as *const Task as usize) }

/// Si le fil appelant panique sans rien laisser derriere lui, il reprend a
/// `suite`, au sommet de sa pile, au lieu d'arreter la machine.
pub fn si_panique(suite: fn() -> !) {
    if let Some(t) = try_current() { t.suite_panique.store(suite as usize, Ordering::Release); }
}

impl Task {
    pub fn suite_de_panique(&self) -> Option<fn() -> !> {
        let p = self.suite_panique.load(Ordering::Acquire);
        // SAFETY : seul `si_panique` l'ecrit, depuis un `fn() -> !`.
        (p != 0).then(|| unsafe { core::mem::transmute::<usize, fn() -> !>(p) })
    }
}

/// Contexte uniquement atomique, lu au moment exact ou un CPU
/// devient proprietaire. Aucun domaine Process verrouille n'est touche ici.
// BOUCHAUD_DF_FORENSIC_V1
//
// Identite de la tache courante pour un gestionnaire de faute fatale.
//
// Aucun verrou, aucune allocation, aucun `Arc::clone` : ce chemin s'execute
// apres qu'une faute a rendu l'etat du noyau douteux. Prendre un verrou qui se
// trouverait deja tenu par le CPU fautif transformerait un diagnostic en gel,
// et un gel ne se lit pas.
//
// Rend `None` si aucune tache n'est installee sur ce CPU -- ce qui est en soi
// une information : la faute a eu lieu dans la boucle idle ou avant le premier
// ordonnancement.
pub fn identite_pour_faute() -> Option<(usize, u32, u32, u64, u64, bool)> {
    let index = CURRENT[local_cpu()].load(Ordering::Acquire);
    if index == NO_TASK {
        return None;
    }
    // `tasks()` materialise le Vec global. Le lire sans verrou est un pari
    // assume ici et seulement ici : l'alternative est de ne rien pouvoir dire.
    let table = tasks();
    let task = table.get(index)?;
    Some((
        index,
        task.process.pid,
        task.tid,
        task.kstack_top,
        // La base UTILISABLE, pas celle de l'allocation : `exceptions.rs`
        // publie `base - rsp`, qui devient ainsi la profondeur du debordement
        // et non un ecart qui inclut la page de garde.
        task.kstack_base(),
        task.in_kernel.charge(),
    ))
}

/// Une replanification est-elle demandee sur ce CPU ?
pub fn besoin_de_replanifier() -> bool {
    NEED_RESCHED[local_cpu()].load(Ordering::Acquire)
}

/// Nom du processus courant, sans allocation : une tranche empruntee.
pub fn nom_pour_faute() -> &'static str {
    let index = CURRENT[local_cpu()].load(Ordering::Acquire);
    if index == NO_TASK {
        return "<aucune>";
    }
    match tasks().get(index) {
        // `&str` emprunte a la `String` du processus : aucune copie, aucune
        // allocation. La duree de vie est etendue parce que ce chemin ne
        // revient jamais -- la faute est fatale.
        // `resource_group_name` est un champ NU du processus : le lire ne prend
        // aucun verrou. `metadata.name` serait plus precis mais vit derriere un
        // SpinLock, que le CPU fautif peut deja tenir -- l'attendre changerait
        // un diagnostic en gel.
        Some(task) => unsafe {
            &*(task.process.resource_group_name.as_str() as *const str)
        },
        None => "<index invalide>",
    }
}

pub fn stall_probe_local_context() -> (usize, u64, u32, u32, u64) {
    stall_probe_context_pour(local_cpu())
}

/// Meme releve, pour un CPU deja connu : evite un `rdmsr` a l'appelant qui a
/// deja son index sous la main.
pub fn stall_probe_context_pour(cpu: usize) -> (usize, u64, u32, u32, u64) {
    let cpu = cpu.min(MAX_CPUS - 1);
    let kernel = CURRENT_IS_KERNEL[cpu].load(Ordering::Acquire);
    (
        CURRENT[cpu].load(Ordering::Acquire),
        if kernel { STALL_NO_SYSCALL } else { STALL_SYSCALL_NR[cpu].load(Ordering::Acquire) },
        if kernel { 0 } else { STALL_SYSCALL_PHASE[cpu].load(Ordering::Acquire) },
        STALL_KERNEL_SITE[cpu].load(Ordering::Acquire),
        STALL_KERNEL_AUX[cpu].load(Ordering::Acquire),
    )
}

pub fn stall_ipi_observe(rip: u64, interrupted_user: bool) {
    let cpu = local_cpu();
    STALL_IPI_RIP[cpu].store(rip, Ordering::Release);
    STALL_IPI_USER[cpu].store(interrupted_user as u32, Ordering::Release);
    STALL_IPI_TICK[cpu].store(crate::kernel::timer::ticks(), Ordering::Release);
    STALL_IPI_COUNT[cpu].fetch_add(1, Ordering::Relaxed);
}

/// Interruptions de quantum recues par ce coeur depuis l'amorcage.
///
/// C'est le compteur du handler de replanification, incremente avec le numero
/// de coeur REEL. Un coeur dont il ne bouge pas ne recoit rien : ni IPI, ni
/// timer local. C'est la seule facon de distinguer un coeur en ligne d'un
/// coeur qui participe.
pub fn quantums_recus(cpu: usize) -> u64 {
    if cpu >= STALL_IPI_COUNT.len() {
        return 0;
    }
    STALL_IPI_COUNT[cpu].load(Ordering::Acquire)
}


pub fn stall_pf_begin(addr: u64) {
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_fault(addr);
    let cpu = local_cpu();
    STALL_PF_BEGIN[cpu].fetch_add(1, Ordering::Relaxed);
    stall_site_set(20, addr);
}

pub fn stall_pf_phase(site: u32, aux: u64) {
    stall_site_set(site, aux);
}

pub fn stall_pf_file_begin(source_offset: u64) {
    STALL_PF_FILE_BEGIN[local_cpu()].fetch_add(1, Ordering::Relaxed);
    stall_site_set(242, source_offset);
}

pub fn stall_pf_file_done(got: usize, wanted: usize) {
    STALL_PF_FILE_DONE[local_cpu()].fetch_add(1, Ordering::Relaxed);
    let packed = ((got as u64) << 32) | (wanted as u64 & 0xffff_ffff);
    stall_site_set(243, packed);
}

pub fn stall_pf_done(addr: u64) {
    STALL_PF_DONE[local_cpu()].fetch_add(1, Ordering::Relaxed);
    stall_site_set(299, addr);
}

pub fn stall_pf_fail(addr: u64) {
    STALL_PF_FAIL[local_cpu()].fetch_add(1, Ordering::Relaxed);
    stall_site_set(298, addr);
}


// --- Sonde de stall SMP : aucun verrou Process, uniquement atomiques. ---
pub fn stall_syscall_enter(nr: u64) {
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_syscall_enter(nr);
    let cpu = local_cpu();
    STALL_SYSCALL_NR[cpu].store(nr, Ordering::Release);
    STALL_SYSCALL_TICK[cpu].store(crate::kernel::timer::ticks(), Ordering::Release);
    STALL_SYSCALL_PHASE[cpu].store(1, Ordering::Release);
}


/// Ou en est la boucle de disponibilite de `poll`/`select`, par CPU.
///
/// # Pourquoi c'est necessaire
///
/// La sonde de blocage ne disait que `syscall=7 phase=2` et `site=0`. Sur le
/// gel observe au 25 aout, cela suffisait a savoir QUE le CPU etait dans
/// `poll` avec le verrou, et pas du tout OU : le balayage des descripteurs,
/// l'emission d'un accuse, l'attente, ou la reprise. Deux corrections de suite
/// ont ete guidees a l'aveugle par ce manque.
///
/// Une case par CPU, un `store` relaxe par transition. Rien n'est journalise
/// en continu -- c'est la sonde de blocage qui LIT cette case quand une tenue
/// depasse son seuil, donc au plus une ligne par seconde et seulement quand
/// quelque chose ne va pas.
pub const POLL_HORS: u32 = 0;
pub const POLL_ENTREE: u32 = 1;
pub const POLL_BALAYAGE: u32 = 2;
pub const POLL_PRET: u32 = 3;
pub const POLL_ATTENTE: u32 = 4;
pub const POLL_REVEIL: u32 = 5;
pub const POLL_RETOUR: u32 = 6;

// BOUCHAUD_P2_VM_PHASE_V1
//
// Les phases d'un `madvise`/`munmap`, pour que « quelle phase tenait le
// verrou » ait une reponse au lieu d'un zero.
//
// Les quatre etapes n'ont pas du tout le meme profil : la validation est
// courte et sous le verrou du `Mm`, la preparation parcourt la plage, le
// shootdown TLB RELACHE le gros verrou et attend des CPU distants, et la
// finition rend les frames. Une tenue de plusieurs secondes vient forcement
// de l'une des trois qui restent sous le verrou, et il faut savoir laquelle.
pub const VM_HORS: u32 = 0;
/// Validation de la plage contre les VMA, sous le verrou du `Mm`.
pub const VM_VALIDATION: u32 = 20;
/// Retrait des PTE et collecte des frames a rendre.
pub const VM_PREPARATION: u32 = 21;
/// Invalidation TLB distante. Le gros verrou est SUSPENDU pendant cette phase.
pub const VM_SHOOTDOWN: u32 = 22;
/// Retour des frames a l'allocateur, gros verrou repris.
pub const VM_FINITION: u32 = 23;
/// Retour des references du cache de pages propres.
pub const VM_PAGES_PROPRES: u32 = 24;

/// Marque la phase VM courante. Meme canal que `poll_phase_set` : c'est ce que
/// la sonde de blocage et la provenance du maximum de tenue relisent.
#[inline]
pub fn vm_phase_set(phase: u32, detail: u64) {
    let cpu = local_cpu();
    STALL_KERNEL_AUX[cpu].store(detail, Ordering::Release);
    STALL_SYSCALL_PHASE[cpu].store(phase, Ordering::Release);
}

static POLL_PHASE: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// Detail de la phase : le descripteur en cours de sondage, ou le tour de
/// boucle. Sans lui, « balayage » ne dit pas QUEL descripteur bloque.
static POLL_DETAIL: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

#[inline]
pub fn poll_phase_set(phase: u32, detail: u64) {
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_poll_phase_set(phase, detail);
    let cpu = local_cpu();
    POLL_DETAIL[cpu].store(detail, Ordering::Release);
    POLL_PHASE[cpu].store(phase, Ordering::Release);
}

/// Etapes d'UN tour de balayage, encodees dans le detail.
///
/// « balayage detail=0 » ne distinguait pas deux instructions differentes : le
/// tout premier descripteur avant meme sa lecture, et le descripteur 0 une
/// fois lu. Le gel du 25 aout a rendu exactement cette valeur pendant cent
/// sept secondes, donc sans dire laquelle des six etapes tenait le CPU.
pub const ETAPE_LIT_FD: u32 = 1;
pub const ETAPE_LIT_EVENTS: u32 = 2;
pub const ETAPE_LISIBLE: u32 = 3;
pub const ETAPE_INSCRIPTIBLE: u32 = 4;
pub const ETAPE_ETAT_PAIR: u32 = 5;
pub const ETAPE_REND_REVENTS: u32 = 6;

/// Descripteur pas encore connu a cette etape.
pub const FD_INCONNU: u32 = u32::MAX;

/// `etape | index | descripteur` dans un seul mot, sans collision possible.
#[inline]
pub fn poll_detail(etape: u32, index: usize, fd: u32) -> u64 {
    ((etape as u64) << 48) | (((index as u64) & 0xffff) << 32) | fd as u64
}

/// Inverse de [`poll_detail`], pour la sonde.
#[inline]
pub fn poll_detail_decode(detail: u64) -> (u32, u64, u32) {
    (
        (detail >> 48) as u32,
        (detail >> 32) & 0xffff,
        (detail & 0xffff_ffff) as u32,
    )
}

#[inline]
pub fn poll_phase(cpu: usize) -> (u32, u64) {
    let cpu = cpu.min(MAX_CPUS - 1);
    (
        POLL_PHASE[cpu].load(Ordering::Acquire),
        POLL_DETAIL[cpu].load(Ordering::Acquire),
    )
}

/// Phase 3 : dans le corps de l'appel, SANS le gros verrou.
///
/// La phase 2 veut dire « le verrou est pris ». Un appel libere n'y passe plus
/// jamais ; lui faire dire 2 rendrait la sonde de blocage menteuse au moment
/// precis ou l'on s'en sert pour savoir qui detient quoi.
pub fn stall_syscall_sans_verrou() {
    STALL_SYSCALL_PHASE[local_cpu()].store(3, Ordering::Release);
}

pub fn stall_syscall_exit() {
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_syscall_exit();
    let cpu = local_cpu();
    STALL_SYSCALL_PHASE[cpu].store(0, Ordering::Release);
    STALL_SYSCALL_NR[cpu].store(STALL_NO_SYSCALL, Ordering::Release);
}

/// Etat syscall d'un CPU, rendu lisible sans rien allouer.
///
/// Ce releve sort du gestionnaire du PIT, avant toute tentative de verrou :
/// construire une `String` ici ferait entrer l'allocateur dans le seul chemin
/// cense survivre a un noyau bloque. D'ou l'adaptateur `Display`.
struct EtatSyscall {
    nr: u64,
    phase: u32,
    age_ticks: u64,
}

impl core::fmt::Display for EtatSyscall {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // `18446744073709551615` etait la sentinelle « aucun appel en cours ».
        // Elle se lisait comme une valeur, pas comme une absence.
        if self.nr == STALL_NO_SYSCALL {
            return f.write_str("none");
        }
        let phase = match self.phase {
            0 => "sortie",
            1 => "attente-verrou",
            2 => "verrou-tenu",
            3 => "sans-verrou",
            _ => "?",
        };
        write!(
            f,
            "{}({})/{}/{}t",
            crate::kernel::abi::nr::name(self.nr),
            self.nr,
            phase,
            self.age_ticks,
        )
    }
}

/// Rend `none` plutot qu'une sentinelle.
///
/// `18446744073709551615` et `4294967295` se lisent comme des valeurs alors
/// qu'ils veulent dire « pas encore observe ». Un journal qui les affiche
/// oblige a savoir de tete lesquels sont des absences.
struct Absent(u64);

impl core::fmt::Display for Absent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.0 == u64::MAX || self.0 == u32::MAX as u64 {
            return f.write_str("none");
        }
        write!(f, "{}", self.0)
    }
}

/// Numero d'acquisition BKL vu au releve precedent.
///
/// Seul le PIT du BSP ecrit ici, une fois par seconde : pas de course.
static STALL_DERNIER_ACQUIRE_SEQ: AtomicU64 = AtomicU64::new(u64::MAX);

/// BOUCHAUD_RELEVES_HORS_IRQ_V1 -- la pire duree de la CAPTURE faite dans
/// l'IRQ du minuteur (interruptions masquees), et celle du releve forme
/// ensuite par `diag-noyau`.
static RELEVE_IRQ_PIRE_NS: AtomicU64 = AtomicU64::new(0);
static RELEVE_FIL_PIRE_NS: AtomicU64 = AtomicU64::new(0);
static RELEVE_IRQ_DERNIERE_NS: AtomicU64 = AtomicU64::new(0);

// BOUCHAUD_RELEVES_HORS_IRQ_V1
//
// LE HARD IRQ CAPTURE, UNE TACHE IMPRIME.
//
// Ce releve s'imprimait depuis l'IRQ du minuteur du coeur zero, interruptions
// masquees : une vingtaine de lignes formatees et emises sur COM1. Mesure
// apres BOUCHAUD_JETON_SERIE_PROPRIETAIRE_V1 : 118-127 ms au pire, coeur zero
// sourd a tout IPI pendant ce temps -- et une ligne de tache coupee en deux
// par le releve insere au milieu.
//
// Desormais l'IRQ ne fait que DECIDER (demande explicite, periode du resume)
// et CAPTURER l'instantane par coeur (vingt-quatre mots, aucune impression,
// aucune allocation), puis pose une demande. Le fil `diag-noyau` la sert :
// formatage, lignes `[SMP-SNAPSHOT]`, `[SCHED-DUMP]`, `[SMP-SPIN]`... depuis
// une tache, interruptions ouvertes, preemptable.
//
// Un noyau bloque ne fait plus tourner ce fil. Pour ne pas perdre ce que la
// sonde existait pour voir, une demande non servie depuis
// `DIAG_SOUFFRANCE_NS` fait emettre par l'IRQ UNE ligne compacte
// (`[DIAG-EN-SOUFFRANCE]`), au plus une fois par periode.
const DIAG_SOUFFRANCE_NS: u64 = 5_000_000_000;
const CAPTURE_MOTS: usize = 25;
/// Sequence paire : capture stable ; impaire : ecriture en cours.
static DIAG_CAPTURE_SEQ: AtomicU64 = AtomicU64::new(0);
static DIAG_CAPTURE: [AtomicU64; CAPTURE_MOTS] = [const { AtomicU64::new(0) }; CAPTURE_MOTS];
/// bit 63 : demande pendante ; bit 8 : releve complet ; octet bas : raison.
static DIAG_DEMANDE: AtomicU64 = AtomicU64::new(0);
static DIAG_DEMANDE_DEPUIS_NS: AtomicU64 = AtomicU64::new(0);
static DIAG_SOUFFRANCE_DERNIERE_NS: AtomicU64 = AtomicU64::new(0);
static DIAG_FIL_LANCE: AtomicBool = AtomicBool::new(false);

pub fn stall_probe_from_timer() {
    let now = crate::kernel::timer::ticks();
    if now == 0 || now % crate::kernel::timer::TICKS_PER_SECOND != 0 {
        return;
    }

    // Syscall state is CPU-local. Kernel threads must not inherit the previous
    // user task's syscall label in SMP/BKL diagnostics.
    let k0 = CURRENT_IS_KERNEL[0].load(Ordering::Acquire);
    let k1 = CURRENT_IS_KERNEL[1].load(Ordering::Acquire);
    let k2 = CURRENT_IS_KERNEL[2].load(Ordering::Acquire);
    let k3 = CURRENT_IS_KERNEL[3].load(Ordering::Acquire);
    let nr0 = if k0 { STALL_NO_SYSCALL } else { STALL_SYSCALL_NR[0].load(Ordering::Acquire) };
    let nr1 = if k1 { STALL_NO_SYSCALL } else { STALL_SYSCALL_NR[1].load(Ordering::Acquire) };
    let nr2 = if k2 { STALL_NO_SYSCALL } else { STALL_SYSCALL_NR[2].load(Ordering::Acquire) };
    let nr3 = if k3 { STALL_NO_SYSCALL } else { STALL_SYSCALL_NR[3].load(Ordering::Acquire) };
    let ph0 = if k0 { 0 } else { STALL_SYSCALL_PHASE[0].load(Ordering::Acquire) };
    let ph1 = if k1 { 0 } else { STALL_SYSCALL_PHASE[1].load(Ordering::Acquire) };
    let ph2 = if k2 { 0 } else { STALL_SYSCALL_PHASE[2].load(Ordering::Acquire) };
    let ph3 = if k3 { 0 } else { STALL_SYSCALL_PHASE[3].load(Ordering::Acquire) };
    let st0 = STALL_SYSCALL_TICK[0].load(Ordering::Acquire);
    let st1 = STALL_SYSCALL_TICK[1].load(Ordering::Acquire);
    let st2 = STALL_SYSCALL_TICK[2].load(Ordering::Acquire);
    let st3 = STALL_SYSCALL_TICK[3].load(Ordering::Acquire);
    let age0 = if ph0 == 0 { 0 } else { now.wrapping_sub(st0) };
    let age1 = if ph1 == 0 { 0 } else { now.wrapping_sub(st1) };
    let age2 = if ph2 == 0 { 0 } else { now.wrapping_sub(st2) };
    let age3 = if ph3 == 0 { 0 } else { now.wrapping_sub(st3) };
    let site0 = STALL_KERNEL_SITE[0].load(Ordering::Acquire);
    let site1 = STALL_KERNEL_SITE[1].load(Ordering::Acquire);
    let site2 = STALL_KERNEL_SITE[2].load(Ordering::Acquire);
    let site3 = STALL_KERNEL_SITE[3].load(Ordering::Acquire);
    let aux0 = STALL_KERNEL_AUX[0].load(Ordering::Acquire);
    let aux1 = STALL_KERNEL_AUX[1].load(Ordering::Acquire);
    let aux2 = STALL_KERNEL_AUX[2].load(Ordering::Acquire);
    let aux3 = STALL_KERNEL_AUX[3].load(Ordering::Acquire);

    // BOUCHAUD_BKL_SUPPRIME_V1 : le verdict « bloque » se lisait sur le gros
    // verrou (un proprietaire, et aucune nouvelle acquisition depuis une
    // seconde). Il n'existe plus. Restent les demandes explicites de releve
    // complet (RAISON_DUMP) et, plus bas, les attentes de verrou tournant
    // (`[SMP-SPIN]`), qui distinguent seules un noyau bloque d'un noyau occupe.
    let bloque = false;

    // V14: the probe still executes every second so a continuous BKL hold is
    // detected with the same latency, but healthy snapshots are printed only
    // every five seconds. Serial I/O is extremely expensive under TCG.
    //
    // BOUCHAUD_CADENCE_SELON_LE_PORT_V1
    //
    // Cinq secondes, c'etait une seule chance de voir. Le releve physique du
    // 16 septembre 20:08 s'arrete a 7,87 s : la sonde n'a eu le temps de
    // parler qu'UNE fois, a t=5 s, et l'instantane suivant -- celui qui aurait
    // montre l'etat JUSTE AVANT l'arret -- serait tombe a t=10 s, trois
    // secondes trop tard. Une cadence de diagnostic plus lente que la panne
    // qu'elle observe ne la voit jamais.
    //
    // Le cout depend du PORT, et lui seul. Avec un COM1 reel, chaque octet
    // part par entree-sortie emulee : sous TCG c'est ruineux, et les cinq
    // secondes se justifient. Sur la machine de reference il n'y a PAS de port
    // serie -- le releve le dit lui-meme, `com1=bus-flottant` -- et les lignes
    // tombent dans le tambour RAM d'un mebioctet, dont le meme releve montre
    // qu'il etait rempli a 54 Ko avec `serial_perdus=0`. Y ecrire cinq fois
    // plus souvent ne coute rien et rend cinq fois plus de vues.
    // `ecrire()` est le predicat que le pilote utilise deja pour decider
    // s'il pousse un octet sur le port. Sa negation est exactement « les
    // lignes ne coutent qu'une ecriture en RAM ».
    // BOUCHAUD_DIAGNOSTIC_QUI_N_EFFACE_PAS_LE_BOOT_V1
    //
    // LE RAISONNEMENT CI-DESSUS ETAIT JUSTE POUR UNE MACHINE QUI VIT HUIT
    // SECONDES. IL EST FAUX POUR UNE QUI EN VIT SEPT CENTS.
    //
    // « Y ecrire cinq fois plus souvent ne coute rien » supposait que le
    // tambour RAM d'un mebioctet ne serait jamais rempli. Le releve physique
    // du 17 septembre, 769 s d'activite, dit le contraire :
    //
    //     capacite ~1 MiB, produit ~10,4 MiB
    //     tambour_reserves=12736 ecrases=4544 perdus=4209
    //     premier enregistrement survivant : seq=4546, t~287 s
    //
    // Toute la phase de demarrage -- celle qu'on cherchait -- avait ete
    // effacee par le diagnostic lui-meme. Sur ces sept cents secondes, ces
    // sondes ont produit 2150 lignes `[SCHED-TACHE]` et 1232 `[SCHED-FILE]`
    // pour le seul MEBIOCTET qui a survecu : quatre-vingt-sept pour cent de
    // la trace, pour decrire un systeme qui allait bien.
    //
    // Un diagnostic qui efface ce qu'il doit expliquer n'est pas un
    // diagnostic. Deux regimes, desormais :
    //
    //   * NORMAL -- un resume d'UNE ligne toutes les trente secondes ;
    //   * ANOMALIE -- l'etat complet, immediatement, et seulement alors.
    //
    // L'EVALUATION, elle, reste a la seconde : `bloque` se detecte avec la
    // meme latence qu'avant. C'est l'IMPRESSION qui change, pas la vigilance.
    let demande = RAISON_DUMP.swap(RaisonDump::Aucune as u8, Ordering::AcqRel);
    let periode_resume = 30 * crate::kernel::timer::TICKS_PER_SECOND;
    // M12: un dump de dizaines de lignes par pic HID aggrav(gr)ait les
    // latences sous QEMU TCG. On garde les compteurs et la premiere preuve,
    // puis au plus un dump par 30 secondes. Les fautes critiques sont intactes.
    let est_hid = demande == RaisonDump::LatenceHid as u8;
    let quota_hid = if est_hid {
        M12_HID_DEMANDES.fetch_add(1, Ordering::Relaxed);
        let avant = M12_HID_DERNIER_TICK.load(Ordering::Relaxed);
        if avant == 0 || now.saturating_sub(avant) >= periode_resume {
            M12_HID_DERNIER_TICK.store(now, Ordering::Relaxed);
            true
        } else {
            M12_HID_QUOTAS.fetch_add(1, Ordering::Relaxed);
            false
        }
    } else { true };
    let complet = bloque || (demande != RaisonDump::Aucune as u8 && quota_hid);
    if !complet && now % periode_resume != 0 {
        return;
    }
    // Capture : vingt-quatre lectures atomiques, rien d'autre.
    let debut_ns = crate::kernel::timer::monotonic_ns();
    let mots: [u64; CAPTURE_MOTS] = [
        now,
        CURRENT[0].load(Ordering::Acquire) as u64,
        CURRENT[1].load(Ordering::Acquire) as u64,
        CURRENT[2].load(Ordering::Acquire) as u64,
        CURRENT[3].load(Ordering::Acquire) as u64,
        site0 as u64, aux0, site1 as u64, aux1, site2 as u64, aux2, site3 as u64, aux3,
        nr0, ph0 as u64, age0,
        nr1, ph1 as u64, age1,
        nr2, ph2 as u64, age2,
        nr3, ph3 as u64, age3,
    ];
    let seq = DIAG_CAPTURE_SEQ.fetch_add(1, Ordering::AcqRel);
    for (i, m) in mots.iter().enumerate() {
        DIAG_CAPTURE[i].store(*m, Ordering::Relaxed);
    }
    DIAG_CAPTURE_SEQ.store(seq.wrapping_add(2) & !1, Ordering::Release);
    let raison = if complet { demande.max(RaisonDump::Manuelle as u8) } else { 0 };
    let precedente = DIAG_DEMANDE.fetch_or(
        (1u64 << 63) | ((complet as u64) << 8) | raison as u64,
        Ordering::AcqRel,
    );
    if precedente & (1u64 << 63) == 0 {
        DIAG_DEMANDE_DEPUIS_NS.store(debut_ns, Ordering::Release);
    }
    let duree = crate::kernel::timer::monotonic_ns().saturating_sub(debut_ns);
    RELEVE_IRQ_PIRE_NS.fetch_max(duree, Ordering::Relaxed);
    RELEVE_IRQ_DERNIERE_NS.store(duree, Ordering::Relaxed);

    // Le fil ne sert plus : UNE ligne, depuis l'IRQ, au plus toutes les cinq
    // secondes. C'est le seul texte que ce chemin forme encore.
    let depuis = DIAG_DEMANDE_DEPUIS_NS.load(Ordering::Acquire);
    if precedente & (1u64 << 63) != 0
        && depuis != 0
        && debut_ns.saturating_sub(depuis) >= DIAG_SOUFFRANCE_NS
        && debut_ns.saturating_sub(DIAG_SOUFFRANCE_DERNIERE_NS.load(Ordering::Relaxed)) >= DIAG_SOUFFRANCE_NS
    {
        DIAG_SOUFFRANCE_DERNIERE_NS.store(debut_ns, Ordering::Relaxed);
        // BOUCHAUD_SOUFFRANCE_PROPRIETAIRE_V1 (#283). Quand tous les coeurs
        // sont figes, cette ligne est la SEULE qui sort : `diag-noyau` ne
        // tourne plus, donc ni `[SMP-SPIN]` (proprietaire, site d'appel) ni
        // `[SMP-IPI]` (ou se trouvent les autres coeurs). Deux gels de #283
        // (b95fc0a sur #309, 2e61a6b sur #319) n'ont laisse que l'adresse du
        // verrou : impossible de dire QUI le tient ni OU on l'attend. La ligne
        // porte desormais, par coeur :
        //   spin=[verrou/age_tics/pPROPRIO@fichier:ligne<fichier:ligne ...] --
        //        le CPU proprietaire, la ligne de l'appel `lock()` en attente
        //        et, apres `<`, la ligne ou le DETENTEUR l'a pris
        //        (BOUCHAUD_SOUFFRANCE_SITE_DETENTEUR_V1) ;
        //   ipi=[age_tics/rip/uU ...] -- dernier IPI recu : RIP interrompu et
        //        mode (u1 : utilisateur). Le coeur zero envoie un IPI de
        //        reordonnancement a chaque quantum aux coeurs en mode
        //        utilisateur : un coeur fige en mode noyau a un age qui croit.
        // Lectures atomiques seulement ; `fichier` est un `&'static str` de
        // `Location`, reduit a son dernier composant.
        let spin = |cpu: usize| crate::kernel::sync::attente_verrou(cpu)
            .map(|a| {
                let court = a.fichier.rsplit('/').next().unwrap_or(a.fichier);
                let detenteur = a.fichier_detenteur.rsplit('/').next().unwrap_or(a.fichier_detenteur);
                (a.verrou as u64, now.wrapping_sub(a.depuis), a.proprietaire as i64, court, a.ligne,
                 detenteur, a.ligne_detenteur)
            })
            .unwrap_or((0, 0, -1, "-", 0, "-", 0));
        let (s0, s1, s2, s3) = (spin(0), spin(1), spin(2), spin(3));
        let ipi = |cpu: usize| {
            let tick = STALL_IPI_TICK[cpu].load(Ordering::Acquire);
            let age = if STALL_IPI_COUNT[cpu].load(Ordering::Acquire) == 0 { 0 } else { now.saturating_sub(tick) };
            (age, STALL_IPI_RIP[cpu].load(Ordering::Acquire), STALL_IPI_USER[cpu].load(Ordering::Acquire))
        };
        let (i0, i1, i2, i3) = (ipi(0), ipi(1), ipi(2), ipi(3));
        // BOUCHAUD_RELEVE_NMI_V1 : ou s'executent VRAIMENT les autres coeurs.
        // `nmi=[cN:rip/k|u/if0|if1:mot,mot,...]` ; `cN:-` si pas de reponse.
        let repondu = releve_nmi_des_autres();
        let nmi = |cpu: usize| -> (bool, u64, char, u8, [u64; NMI_MOTS_PILE]) {
            let mut pile = [0u64; NMI_MOTS_PILE];
            for (i, mot) in pile.iter_mut().enumerate() {
                *mot = NMI_PILE[cpu][i].load(Ordering::Relaxed);
            }
            (
                repondu & (1 << cpu) != 0,
                NMI_RIP[cpu].load(Ordering::Relaxed),
                if NMI_CS[cpu].load(Ordering::Relaxed) & 3 == 0 { 'k' } else { 'u' },
                ((NMI_FLAGS[cpu].load(Ordering::Relaxed) >> 9) & 1) as u8,
                pile,
            )
        };
        let (n0, n1, n2, n3) = (nmi(0), nmi(1), nmi(2), nmi(3));
        struct Nmi((bool, u64, char, u8, [u64; NMI_MOTS_PILE]), usize);
        impl core::fmt::Display for Nmi {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                let (ok, rip, mode, si, pile) = &self.0;
                if !ok {
                    return write!(f, "c{}:-", self.1);
                }
                write!(f, "c{}:{:#x}/{}/if{}:", self.1, rip, mode, si)?;
                let mut premier = true;
                for mot in pile.iter().filter(|m| **m != 0) {
                    if !premier { write!(f, ",")?; }
                    write!(f, "{:#x}", mot)?;
                    premier = false;
                }
                Ok(())
            }
        }
        crate::serial_println!(
            "[DIAG-EN-SOUFFRANCE] t={} demande_ms={} fil={} cur=[{},{},{},{}] site=[{} {} {} {}] \
spin=[{:#x}/{}/p{}@{}:{}<{}:{} {:#x}/{}/p{}@{}:{}<{}:{} {:#x}/{}/p{}@{}:{}<{}:{} {:#x}/{}/p{}@{}:{}<{}:{}] \
ipi=[{}/{:#x}/u{} {}/{:#x}/u{} {}/{:#x}/u{} {}/{:#x}/u{}] \
nmi=[{} {} {} {}]",
            now,
            debut_ns.saturating_sub(depuis) / 1_000_000,
            DIAG_FIL_LANCE.load(Ordering::Relaxed) as u8,
            mots[1] as i64, mots[2] as i64, mots[3] as i64, mots[4] as i64,
            site0, site1, site2, site3,
            s0.0, s0.1, s0.2, s0.3, s0.4, s0.5, s0.6,
            s1.0, s1.1, s1.2, s1.3, s1.4, s1.5, s1.6,
            s2.0, s2.1, s2.2, s2.3, s2.4, s2.5, s2.6,
            s3.0, s3.1, s3.2, s3.3, s3.4, s3.5, s3.6,
            i0.0, i0.1, i0.2, i1.0, i1.1, i1.2, i2.0, i2.1, i2.2, i3.0, i3.1, i3.2,
            Nmi(n0, 0), Nmi(n1, 1), Nmi(n2, 2), Nmi(n3, 3),
        );
    }
}

/// Lance `diag-noyau`. Idempotent.
pub fn demarre_fil_diagnostic() -> bool {
    if DIAG_FIL_LANCE.swap(true, Ordering::AcqRel) {
        return true;
    }
    if spawn_noyau_priorite(fil_diagnostic, "diag-noyau", Priorite::Normale) {
        return true;
    }
    DIAG_FIL_LANCE.store(false, Ordering::Release);
    false
}

fn fil_diagnostic() -> ! {
    loop {
        sleep_ticks_noyau(20);
        sert_retraits_forces();
        sert_diagnostic();
    }
}

/// Sert ce que les interruptions ont capture : rapports de la veille
/// d'attente vive, releve demande par la sonde. Depuis une tache.
pub fn sert_diagnostic() {
    // BOUCHAUD_POINT_COOPERATIF_V1 : un releve complet emet des dizaines de
    // lignes ; le fil cede le coeur entre ses sections (jamais sous une
    // lecture du registre : `point_cooperatif` le refuse).
    let mut depuis = crate::kernel::timer::monotonic_ns();
    // BOUCHAUD_DIAG_LIGNE_PAR_LIGNE_V1 : un point entre deux rapports (29,7 ms
    // d'un seul segment sous KVM SMP1, run 39479633757).
    publie_rapports_veille_avec(&mut || { point_cooperatif(&mut depuis); });
    point_cooperatif(&mut depuis);
    // Avant le test de la demande de la sonde : le releve des fils ne depend
    // pas d'elle.
    if RELEVE_FILS_DEMANDE.swap(false, Ordering::AcqRel) {
        publie_releve_fils(&mut depuis);
    }
    let demande = DIAG_DEMANDE.swap(0, Ordering::AcqRel);
    if demande & (1u64 << 63) == 0 {
        return;
    }
    DIAG_DEMANDE_DEPUIS_NS.store(0, Ordering::Release);
    let complet = demande & (1u64 << 8) != 0;
    let raison = (demande & 0xff) as u8;
    let mots: [u64; CAPTURE_MOTS] = loop {
        let avant = DIAG_CAPTURE_SEQ.load(Ordering::Acquire);
        if avant & 1 != 0 {
            core::hint::spin_loop();
            continue;
        }
        let m = core::array::from_fn(|i| DIAG_CAPTURE[i].load(Ordering::Relaxed));
        if DIAG_CAPTURE_SEQ.load(Ordering::Acquire) == avant {
            break m;
        }
    };
    let debut_ns = crate::kernel::timer::monotonic_ns();
    let now = mots[0];
    let syscall = |b: usize| EtatSyscall { nr: mots[b], phase: mots[b + 1] as u32, age_ticks: mots[b + 2] };
    crate::serial_println!(
        "[SMP-SNAPSHOT] t={} cur=[{},{},{},{}] site=[{}:{:#x} {}:{:#x} {}:{:#x} {}:{:#x}] syscall=[{} {} {} {}]",
        now,
        mots[1] as usize, mots[2] as usize, mots[3] as usize, mots[4] as usize,
        mots[5], mots[6], mots[7], mots[8], mots[9], mots[10], mots[11], mots[12],
        syscall(13), syscall(16), syscall(19), syscall(22),
    );
    point_cooperatif(&mut depuis);

    // Le bilan HID est imprime depuis le fil diagnostique, jamais depuis IRQ.
    if !complet {
        crate::serial_println!(
            "[M12-HID-DIAG] demandes={} dumps={} quotas={} periode_s=30",
            M12_HID_DEMANDES.load(Ordering::Relaxed),
            M12_HID_DUMPS.load(Ordering::Relaxed),
            M12_HID_QUOTAS.load(Ordering::Relaxed),
        );
    }
    point_cooperatif(&mut depuis);
    signale_taches_orphelines();
    point_cooperatif(&mut depuis);
    if complet {
        if raison == RaisonDump::LatenceHid as u8 {
            M12_HID_DUMPS.fetch_add(1, Ordering::Relaxed);
        }
        crate::serial_println!(
            "[SCHED-DUMP] raison={} -- etat complet ci-dessous",
            nom_raison(raison, false),
        );
        signale_etat_ordonnancement(&mut depuis);
    } else {
        resume_ordonnancement();
    }
    point_cooperatif(&mut depuis);
    // Un CPU qui tourne sur un verrou tournant ne laisse aucune autre trace :
    // pas de faute, pas de changement de tache. Cette
    // ligne est la seule qui distingue un noyau bloque d'un noyau occupe, et
    // elle ne sort que si un CPU attend depuis assez longtemps pour que ce soit
    // anormal.
    //
    // BOUCHAUD_RELEVE_TOUS_COEURS_V1 : TOUS les coeurs, pas les quatre
    // premiers. L'endurance SMP8 native du 29/12 s'est figee sur un coeur
    // entre 4 et 7, a 100 % dans le noyau : aucune ligne ne disait ou.
    let en_ligne = crate::arch::x86_64::smp::schedulable_cpus();
    for cpu in 0..en_ligne {
        let Some(attente) = crate::kernel::sync::attente_verrou(cpu) else {
            continue;
        };
        let genre = if attente.etat == crate::kernel::sync::ATTENTE_REENTRANTE {
            "reentrant"
        } else {
            "contendu"
        };
        crate::serial_println!(
            "[SMP-SPIN] cpu={} genre={} verrou={:#x} proprio={} depuis={}ms site={}:{} detenteur={}:{}",
            cpu,
            genre,
            attente.verrou,
            attente.proprietaire as i64,
            now.wrapping_sub(attente.depuis),
            attente.fichier,
            attente.ligne,
            attente.fichier_detenteur,
            attente.ligne_detenteur,
        );
    }

    let ipi_age = |cpu: usize| {
        let count = STALL_IPI_COUNT[cpu].load(Ordering::Acquire);
        let tick = STALL_IPI_TICK[cpu].load(Ordering::Acquire);
        if count == 0 { 0 } else { now.saturating_sub(tick) }
    };
    crate::serial_println!(
        "[SMP-IPI] t={} c0={}/{}ms/{:#x}/u{} c1={}/{}ms/{:#x}/u{} c2={}/{}ms/{:#x}/u{} c3={}/{}ms/{:#x}/u{}",
        now,
        STALL_IPI_COUNT[0].load(Ordering::Acquire), ipi_age(0), STALL_IPI_RIP[0].load(Ordering::Acquire), STALL_IPI_USER[0].load(Ordering::Acquire),
        STALL_IPI_COUNT[1].load(Ordering::Acquire), ipi_age(1), STALL_IPI_RIP[1].load(Ordering::Acquire), STALL_IPI_USER[1].load(Ordering::Acquire),
        STALL_IPI_COUNT[2].load(Ordering::Acquire), ipi_age(2), STALL_IPI_RIP[2].load(Ordering::Acquire), STALL_IPI_USER[2].load(Ordering::Acquire),
        STALL_IPI_COUNT[3].load(Ordering::Acquire), ipi_age(3), STALL_IPI_RIP[3].load(Ordering::Acquire), STALL_IPI_USER[3].load(Ordering::Acquire),
    );

    crate::serial_println!(
        "[SMP-PF] t={} c0={}/{}/{}/{}/{} c1={}/{}/{}/{}/{} c2={}/{}/{}/{}/{} c3={}/{}/{}/{}/{}",
        now,
        STALL_PF_BEGIN[0].load(Ordering::Acquire), STALL_PF_DONE[0].load(Ordering::Acquire), STALL_PF_FAIL[0].load(Ordering::Acquire), STALL_PF_FILE_BEGIN[0].load(Ordering::Acquire), STALL_PF_FILE_DONE[0].load(Ordering::Acquire),
        STALL_PF_BEGIN[1].load(Ordering::Acquire), STALL_PF_DONE[1].load(Ordering::Acquire), STALL_PF_FAIL[1].load(Ordering::Acquire), STALL_PF_FILE_BEGIN[1].load(Ordering::Acquire), STALL_PF_FILE_DONE[1].load(Ordering::Acquire),
        STALL_PF_BEGIN[2].load(Ordering::Acquire), STALL_PF_DONE[2].load(Ordering::Acquire), STALL_PF_FAIL[2].load(Ordering::Acquire), STALL_PF_FILE_BEGIN[2].load(Ordering::Acquire), STALL_PF_FILE_DONE[2].load(Ordering::Acquire),
        STALL_PF_BEGIN[3].load(Ordering::Acquire), STALL_PF_DONE[3].load(Ordering::Acquire), STALL_PF_FAIL[3].load(Ordering::Acquire), STALL_PF_FILE_BEGIN[3].load(Ordering::Acquire), STALL_PF_FILE_DONE[3].load(Ordering::Acquire),
    );

    // Les lignes ci-dessus gardent leur forme (quatre coeurs : `analyse_session.py`,
    // `symbolise_noyau.py`). Au-dela, une ligne par coeur OCCUPE seulement.
    for cpu in 4..en_ligne {
        if coeur_electeur_au_repos(cpu) {
            continue;
        }
        crate::serial_println!(
            "[SMP-COEUR] t={} cpu={} cur={} noyau={} site={}:{:#x} syscall={} phase={} ipi={}/{}ms/{:#x}/u{} pf={}/{}/{}",
            now,
            cpu,
            CURRENT[cpu].load(Ordering::Acquire),
            CURRENT_IS_KERNEL[cpu].load(Ordering::Acquire) as u8,
            STALL_KERNEL_SITE[cpu].load(Ordering::Acquire),
            STALL_KERNEL_AUX[cpu].load(Ordering::Acquire),
            STALL_SYSCALL_NR[cpu].load(Ordering::Acquire) as i64,
            STALL_SYSCALL_PHASE[cpu].load(Ordering::Acquire),
            STALL_IPI_COUNT[cpu].load(Ordering::Acquire), ipi_age(cpu),
            STALL_IPI_RIP[cpu].load(Ordering::Acquire), STALL_IPI_USER[cpu].load(Ordering::Acquire),
            STALL_PF_BEGIN[cpu].load(Ordering::Acquire), STALL_PF_DONE[cpu].load(Ordering::Acquire),
            STALL_PF_FAIL[cpu].load(Ordering::Acquire),
        );
    }

    let releve = crate::kernel::timer::monotonic_ns().saturating_sub(debut_ns);
    let pire_fil = RELEVE_FIL_PIRE_NS.fetch_max(releve, Ordering::Relaxed).max(releve);
    // `duree_ms`/`pire_ms` : ce qui reste interruptions masquees (la capture).
    // `releve_ms` : le formatage et l'emission, dans ce fil.
    crate::serial_println!(
        "[SONDE-IRQ-DUREE] complet={} duree_ms={} pire_ms={} capture_us={} releve_ms={} releve_pire_ms={} serie_reentrees={} serie_bornes={}",
        complet as u8,
        RELEVE_IRQ_DERNIERE_NS.load(Ordering::Relaxed) / 1_000_000,
        RELEVE_IRQ_PIRE_NS.load(Ordering::Relaxed) / 1_000_000,
        RELEVE_IRQ_DERNIERE_NS.load(Ordering::Relaxed) / 1_000,
        releve / 1_000_000,
        pire_fil / 1_000_000,
        crate::drivers::serial::emissions_reentrees(),
        crate::drivers::serial::emissions_a_la_borne(),
    );
}

// BOUCHAUD_C1_TACHE_ORPHELINE_V1
//
// UNE TACHE PRETE QUI N'EST DANS AUCUNE FILE EST PERDUE
// -----------------------------------------------------
// Le noyau s'est fige pendant cinq minutes en n'imprimant rien : pas de
// panique, pas d'assertion, pas de violation `lockdep`, pas d'attente longue
// de verrou tournant. Le journal montrait un fil cree, publie sur `rq=1`, et
// un CPU 1 qui restait `cur=NO_TASK` jusqu'a la fin. Rien ne disait pourquoi.
//
// C'est l'angle mort exact de toute la sonde existante : elle mesure ce que
// les CPU FONT. Quand le defaut est qu'une tache n'est nulle part, il n'y a
// rien a mesurer -- il faut aller le CHERCHER dans le registre.
//
// L'invariant est simple et local : une tache `Ready`, sur aucun coeur, et qui
// ne commute pas, DOIT figurer dans la file du coeur que designe son
// `runq_cpu`. Sinon aucun `pick_next` ne la trouvera jamais, et personne ne la
// republiera : elle est perdue definitivement.
// BOUCHAUD_C13_ORPHELINE_CONFIRMEE_V1
//
// LA FENETRE DE PUBLICATION, ET POURQUOI CETTE SONDE CRIAIT AU LOUP
// -----------------------------------------------------------------
// L'invariant ci-dessus est juste. Sa VERIFICATION, elle, etait fausse : elle
// concluait sur un instantane, alors que la mise en file d'une tache reveillee
// n'est pas atomique.
//
// `wake_wait_queue` publie `Ready` par `compare_exchange`, PUIS appelle
// `publish_ready`, qui relit la tache, evalue son affinite, choisit un coeur,
// resout son identite et prend enfin le verrou de la file cible. Entre les
// deux, la tache est exactement ce que la sonde cherche : `Ready`, sur aucun
// coeur, hors de toute file -- et parfaitement saine. Un echantillon pris sur
// un autre CPU pendant ces quelques microsecondes produisait une ligne
// alarmante decrivant un fonctionnement normal.
//
// Le journal du navigateur le montre : deux `total=1`, sur deux `tid`
// differents, a quarante secondes d'intervalle, sans aucune consequence
// observable. Une tache REELLEMENT perdue ne serait pas apparue deux fois :
// elle serait apparue a CHAQUE passe, pour toujours, puisque personne ne la
// republiera jamais.
//
// C'est precisement ce qui les separe, et la sonde s'en sert desormais : elle
// ne signale une orpheline qu'apres l'avoir vue deux passes de suite, soit
// cinq secondes. Une fenetre de publication a disparu bien avant ; une tache
// perdue est toujours la. Le retard de cinq secondes ne coute rien -- la
// condition signalee est definitive.
//
// Une sonde qui produit des faux positifs finit par faire ignorer le vrai.

/// Combien d'orphelines peuvent etre suivies d'une passe a l'autre.
const ORPHELINES_SUIVIES: usize = 16;

/// Identites vues orphelines a la passe precedente. Zero = emplacement libre ;
/// une identite valide porte toujours une generation non nulle.
static ORPHELINES_SUSPECTES: [AtomicU64; ORPHELINES_SUIVIES] =
    [const { AtomicU64::new(0) }; ORPHELINES_SUIVIES];

/// BOUCHAUD_ORPHELINE_EPISODE_V1 -- l'EPISODE « prete » de chaque suspecte :
/// son `ready_since_ns` a la passe precedente. Il est pose a la premiere
/// publication (`publie_pret`) et remis a zero a chaque election
/// (`commutation`). Une tache reellement perdue garde le MEME episode d'une
/// passe a l'autre ; une tache elue puis reveillee entre deux passes en change.
/// Une perte se confirme sur deux passes, meme identite ET meme episode.
static ORPHELINES_EPISODES: [AtomicU64; ORPHELINES_SUIVIES] =
    [const { AtomicU64::new(0) }; ORPHELINES_SUIVIES];
/// Suspicions de deux passes sur deux episodes distincts : la tache a ete
/// elue entre elles. Publie par `[SCHED-RESUME]` (`orph_episodes_distincts`).
static ORPHELINES_EPISODES_DISTINCTS: AtomicU64 = AtomicU64::new(0);

/// Une seule passe a la fois : deux passes concurrentes se voleraient leurs
/// suspects et recreeraient le faux positif qu'on vient de supprimer.
static ORPHELINES_EN_COURS: AtomicBool = AtomicBool::new(false);

fn etait_suspecte(mot: u64) -> bool {
    ORPHELINES_SUSPECTES
        .iter()
        .any(|suspecte| suspecte.load(Ordering::Relaxed) == mot)
}

/// L'episode retenu pour `mot` a la passe precedente.
fn episode_precedent(mot: u64) -> u64 {
    ORPHELINES_SUSPECTES
        .iter()
        .position(|suspecte| suspecte.load(Ordering::Relaxed) == mot)
        .map_or(0, |i| ORPHELINES_EPISODES[i].load(Ordering::Relaxed))
}

fn signale_taches_orphelines() {
    if ORPHELINES_EN_COURS.swap(true, Ordering::Acquire) {
        return;
    }
    let mut vues = [0u64; ORPHELINES_SUIVIES];
    let mut episodes = [0u64; ORPHELINES_SUIVIES];
    let mut nombre_vues = 0usize;
    let maintenant_ns = crate::kernel::timer::monotonic_ns();
    let mut confirmees = 0usize;
    for emplacement in 0..registre_longueur() {
        let Some(identite) = registre_id(emplacement) else { continue };
        let Some(tache) = registre_tache_id(identite) else { continue };
        // BOUCHAUD_ORPHELINE_EPISODE_V1 : un INSTANTANE VALIDE. L'episode
        // (`ready_since_ns`) et la file (`runq_cpu`) sont lus AVANT la file,
        // puis tout est relu APRES : une republication vers un autre coeur
        // (`publie_pret` pose `runq_cpu` puis met en file) ou une election en
        // cours (retrait de l'entree, puis `on_cpu`) change l'un d'eux -- la
        // passe ne conclut pas. Une tache reellement perdue ne bouge plus :
        // son instantane se relit a l'identique.
        let episode = tache.ready_since_ns.charge();
        let rq = tache.runq_cpu.charge() as usize;
        if tache.state != TaskState::Ready
            || tache.on_cpu >= 0
            || tache.switching_out.charge()
        {
            continue;
        }
        let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(rq) else { continue };
        // `None` = file verrouillee a cet instant : on ne conclut pas.
        if crate::arch::x86_64::cpu_local::local(id).file_contient(identite.en_mot())
            != Some(false)
        {
            continue;
        }
        core::sync::atomic::fence(Ordering::SeqCst);
        if tache.state != TaskState::Ready
            || tache.on_cpu >= 0
            || tache.switching_out.charge()
            || tache.runq_cpu.charge() as usize != rq
            || tache.ready_since_ns.charge() != episode
            || registre_id(emplacement) != Some(identite)
        {
            continue;
        }
        let mot = identite.en_mot();
        if nombre_vues < ORPHELINES_SUIVIES {
            vues[nombre_vues] = mot;
            episodes[nombre_vues] = episode;
            nombre_vues += 1;
        }
        // Premiere observation : on la retient, on ne l'annonce pas.
        if !etait_suspecte(mot) {
            continue;
        }
        // LE MEME EPISODE PRET, PAS SEULEMENT LA MEME TACHE. `ready_since_ns`
        // n'est pose que s'il vaut zero et n'est remis a zero qu'a l'election :
        // une tache perdue garde le sien d'une passe a l'autre (zero compris,
        // si elle n'a jamais ete publiee). Un autre episode prouve une election
        // entre les deux passes : deux etats transitoires distincts, pas une
        // perte -- ils sont comptes a part, sans le marqueur fatal.
        let precedent = episode_precedent(mot);
        if precedent != episode {
            ORPHELINES_EPISODES_DISTINCTS.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        confirmees += 1;
        let (jetees_gen, jetees_non_eligibles) = pick_jetees(rq);
        crate::serial_println!(
            "[SCHED-ORPHELINE] tid={} slot={} gen={} rq={} aff={:#x} idle={} file_len={} \
jetees_generation={} jetees_non_eligibles={} pret_depuis_us={}",
            tache.tid,
            identite.emplacement(),
            identite.generation(),
            rq,
            tache.affinity_mask,
            cpu::is_idle(rq),
            crate::arch::x86_64::cpu_local::local(id).run_queue_len(),
            jetees_gen,
            jetees_non_eligibles,
            if episode == 0 { 0 } else { maintenant_ns.saturating_sub(episode) / 1_000 },
        );
    }
    for (indice, suspecte) in ORPHELINES_SUSPECTES.iter().enumerate() {
        suspecte.store(
            if indice < nombre_vues { vues[indice] } else { 0 },
            Ordering::Relaxed,
        );
        ORPHELINES_EPISODES[indice].store(
            if indice < nombre_vues { episodes[indice] } else { 0 },
            Ordering::Relaxed,
        );
    }
    if confirmees != 0 {
        crate::serial_println!(
            "[SCHED-ORPHELINE] total={} -- prete hors de toute file DEUX passes de \
suite : elle ne sera jamais elue",
            confirmees,
        );
    }
    ORPHELINES_EN_COURS.store(false, Ordering::Release);
}

// L'ETAT COMPLET DE L'ORDONNANCEMENT, AU MOMENT DU BLOCAGE
//
// `signale_taches_orphelines` ne voit qu'une tache `Ready`. Elle a rendu
// ZERO ligne sur le blocage mm-ng6 : l'invariant « prete donc en file » n'est
// donc PAS viole. Mais cela laisse deux lectures possibles, et une seule est
// vraie :
//
//   * la tache est en file et son coeur dort -- reveil perdu ;
//   * la tache n'est pas `Ready`, et attend quelque chose qui ne vient pas.
//
// Aucune sonde existante ne les distingue : `[SMP-TASK]` ne sort qu'a la
// CREATION, et l'instantane ne montre que les CPU. On imprime donc l'etat
// reel de chaque tache vivante, et la longueur de chaque file.
/// Pourquoi l'etat complet de l'ordonnancement a ete demande.
///
/// L'ordre EST la priorite : `fetch_max` retient la raison la plus grave
/// quand plusieurs tombent dans la meme seconde.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RaisonDump {
    Aucune = 0,
    /// Une commande l'a demande.
    Manuelle = 1,
    /// La reception reseau ne progresse plus.
    ReceptionReseau = 2,
    /// Un reveil sensible a la latence a depasse sa borne.
    LatenceHid = 3,
    /// Une faute.
    Fatal = 4,
}

// BOUCHAUD_M12_MEGA_V1: quota exclusivement pour les dumps HID.
// Les demandes manuelles, de reseau et fatales NE SONT JAMAIS filtrees.
static M12_HID_DEMANDES: AtomicU64 = AtomicU64::new(0);
static M12_HID_DUMPS: AtomicU64 = AtomicU64::new(0);
static M12_HID_QUOTAS: AtomicU64 = AtomicU64::new(0);
static M12_HID_DERNIER_TICK: AtomicU64 = AtomicU64::new(0);
static RAISON_DUMP: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Demande l'etat complet de l'ordonnancement au prochain passage de la sonde.
///
/// # Pourquoi une DEMANDE et non une impression directe
///
/// L'appelant est souvent dans un contexte ou il ne peut pas se permettre
/// trente lignes de trace : une interruption, un chemin de reception, un
/// gestionnaire de faute. La sonde, elle, s'execute deja a un endroit sur et
/// une fois par seconde. Poser un drapeau coute une ecriture atomique.
pub fn demande_dump_ordonnancement(raison: RaisonDump) {
    RAISON_DUMP.fetch_max(raison as u8, Ordering::AcqRel);
}

// BOUCHAUD_SYSRQ_RELEVE_FILS_V1 (#283) -- QUI ATTEND QUOI, SUR DEMANDE
//
// Un demarrage de Ladybird se fige parfois apres le fork des rendus : le
// noyau vit, le resume dit `bloquees=N`, et rien ne dit sur quoi. La fiche
// forensique de chaque fil (attente, futex, syscall en cours, phase de poll)
// existe deja ; seul le diagnostic distant la publiait, et il exige une image
// tokenisee. Alt+SysRq (IRQ1, `drivers::sysrq`) pose ce drapeau ; le fil
// diagnostique imprime l'etat complet a son prochain passage. Les demandes
// repetees se fusionnent : un seul releve en attente a la fois.
static RELEVE_FILS_DEMANDE: AtomicBool = AtomicBool::new(false);
static RELEVES_FILS_PUBLIES: AtomicU64 = AtomicU64::new(0);

/// Demande le releve complet des fils. Sur d'appel depuis une interruption :
/// une ecriture atomique, rien d'autre.
pub fn demande_releve_fils() {
    RELEVE_FILS_DEMANDE.store(true, Ordering::Release);
}

fn publie_releve_fils(depuis: &mut u64) {
    let now = crate::kernel::timer::monotonic_ns();
    let numero = RELEVES_FILS_PUBLIES.fetch_add(1, Ordering::AcqRel) + 1;
    let total = registre_longueur();
    crate::serial_println!("[FIL-RELEVE] debut n={} t_ns={} emplacements={}", numero, now, total);
    resume_ordonnancement();
    signale_etat_ordonnancement(depuis);
    let mut fils = 0usize;
    for emplacement in 0..total {
        point_cooperatif(depuis);
        let Some(f) = forensic_thread(emplacement, now) else { continue };
        if f.state == TaskState::Zombie {
            continue;
        }
        fils += 1;
        let nom = |nr: u64| if nr == FORENSIC_NO_SYSCALL { "none" } else { crate::kernel::abi::nr::name(nr) };
        let (etape, indice, fd) = poll_detail_decode(f.poll_detail);
        crate::serial_println!(
            "[FIL-FORENSIQUE] pid={} tid={} etat={} on_cpu={} noyau={} attente={} cle={:#x} aux={:#x} \
attente_ms={} file={:#x} futex={:#x} echeance_ns={} syscall={} syscall_ms={} a0={:#x} a1={:#x} a2={:#x} \
poll={}/{}/{}/{} dernier={} res={} activite_ms={} pret_ms={} rip={:#x} commutations={}",
            f.pid, f.tid,
            forensic_state_name(f.state), f.on_cpu, f.in_kernel as u8,
            forensic_wait_name(f.wait_kind), f.wait_key, f.wait_aux, f.wait_age_ns / 1_000_000,
            f.wait_queue_key, f.futex_key, f.wake_deadline_ns,
            nom(f.syscall_nr), f.syscall_age_ns / 1_000_000, f.arg0, f.arg1, f.arg2,
            forensic_poll_name(f.poll_phase), etape, indice, fd,
            nom(f.last_syscall_nr), f.last_syscall_result,
            f.last_activity_age_ns / 1_000_000, f.ready_age_ns / 1_000_000,
            f.user_rip, f.context_switches,
        );
    }
    crate::serial_println!("[FIL-RELEVE] fin n={} fils={}", numero, fils);
}

fn nom_raison(code: u8, bloque: bool) -> &'static str {
    if code == RaisonDump::Fatal as u8 {
        "fatal"
    } else if code == RaisonDump::LatenceHid as u8 {
        "latence-hid"
    } else if code == RaisonDump::ReceptionReseau as u8 {
        "reception-reseau"
    } else if code == RaisonDump::Manuelle as u8 {
        "manuelle"
    } else if bloque {
        "blocage-verrou"
    } else {
        "inconnue"
    }
}

/// Le regime NORMAL : une ligne, toutes les trente secondes.
///
/// Elle porte ce qui permet de dire « rien d'anormal » sans decrire chaque
/// coeur et chaque tache : combien de coeurs dorment, ce qui attend dans les
/// files, et combien de taches vivent dans quel etat. Si l'un de ces nombres
/// surprend, l'etat complet se demande -- par `sched-dump`, ou par une
/// anomalie qui l'aura demande toute seule.
fn resume_ordonnancement() {
    let coeurs = smp::schedulable_cpus().min(MAX_CPUS);
    let mut au_repos = 0usize;
    let mut en_file = 0usize;
    for cpu in 0..coeurs {
        if cpu::is_idle(cpu) {
            au_repos += 1;
        }
        if let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu) {
            en_file += crate::arch::x86_64::cpu_local::local(id).run_queue_len();
        }
    }
    let mut vivantes = 0usize;
    let mut pretes = 0usize;
    let mut bloquees = 0usize;
    let mut sur_coeur = 0usize;
    for emplacement in 0..registre_longueur() {
        let Some(identite) = registre_id(emplacement) else { continue };
        let Some(tache) = registre_tache_id(identite) else { continue };
        if tache.state == TaskState::Zombie {
            continue;
        }
        vivantes += 1;
        match tache.state.charge() {
            TaskState::Ready => pretes += 1,
            TaskState::Blocked => bloquees += 1,
            _ => {}
        }
        if tache.on_cpu.charge() >= 0 {
            sur_coeur += 1;
        }
    }
    crate::serial_println!(
        "[SCHED-RESUME] coeurs={} au_repos={} en_file={} taches={} pretes={} bloquees={} \
orph_episodes_distincts={} sur_coeur={} remises={}",
        coeurs, au_repos, en_file, vivantes, pretes, bloquees,
        ORPHELINES_EPISODES_DISTINCTS.load(Ordering::Relaxed), sur_coeur, pick_remises(),
    );
}

fn signale_etat_ordonnancement(depuis: &mut u64) {
    let coeurs = smp::schedulable_cpus().min(MAX_CPUS);
    for cpu in 0..coeurs {
        // BOUCHAUD_DIAG_LIGNE_PAR_LIGNE_V1 : un point entre deux lignes, comme
        // la boucle des taches ci-dessous. Sans lui, l'en-tete et les lignes
        // de tous les coeurs partaient d'un seul segment : 54 a 127 ms de
        // coeur tenu par ce fil sous KVM SMP8 (`[POINTS-COOP]
        // site=diagnostic_stall.rs`, run 39479633757), une ligne serie y
        // coutant jusqu'a 21 ms. Rien n'est tenu d'une iteration a l'autre.
        point_cooperatif(depuis);
        let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu) else { continue };
        let (jetees_gen, jetees_non_eligibles) = pick_jetees(cpu);
        crate::serial_println!(
            "[SCHED-FILE] cpu={} len={} idle={} jetees_generation={} jetees_non_eligibles={} \
sommeils_abandonnes={} rip={:#x} rip_noyau={:#x} tlb_seq={} tlb_cibles={:#x} tlb_acks={:#x} tlb_relances={} tlb_ipi_reemis={}",
            cpu,
            crate::arch::x86_64::cpu_local::local(id).run_queue_len(),
            cpu::is_idle(cpu),
            jetees_gen,
            jetees_non_eligibles,
            cpu::sched_abandons(cpu),
            rips_timer(cpu).0,
            rips_timer(cpu).1,
            smp::tlb_slot_etat(cpu).0,
            smp::tlb_slot_etat(cpu).1,
            smp::tlb_slot_etat(cpu).2,
            smp::tlb_relances().0,
            smp::tlb_relances().1,
        );
    }
    for emplacement in 0..registre_longueur() {
        // Apres la ligne de la tache precedente, garde de lecture rendue.
        point_cooperatif(depuis);
        let Some(identite) = registre_id(emplacement) else { continue };
        let Some(tache) = registre_tache_id(identite) else { continue };
        if tache.state == TaskState::Zombie {
            continue;
        }
        let rq = tache.runq_cpu.charge() as usize;
        let en_file = crate::arch::x86_64::cpu_local::CpuId::from_index(rq)
            .and_then(|id| crate::arch::x86_64::cpu_local::local(id).file_contient(identite.en_mot()));
        crate::serial_println!(
            "[SCHED-TACHE] tid={} slot={} gen={} etat={:?} on_cpu={} rq={} en_file={:?} \
cle_attente={} echeance={} commute={} courant_du_coeur={}",
            tache.tid,
            identite.emplacement(),
            identite.generation(),
            tache.state.charge(),
            tache.on_cpu.charge(),
            rq,
            en_file,
            tache.wait_queue_key.charge(),
            tache.wake_deadline_ns.charge(),
            // LES DEUX CHAMPS QUI SEPARENT DEUX CORRECTIFS OPPOSES.
            //
            // `Ready`, `on_cpu=N`, hors de toute file : deux lectures
            // possibles, et une seule est vraie.
            //
            //   * `commute=1` -- une passation est EN COURS ; c'est la pile
            //     entrante qui rendra `on_cpu`, et l'etat est legitime ;
            //   * `commute=0` et `courant_du_coeur` different de cette tache
            //     -- personne ne rendra `on_cpu`, la trace est morte, et
            //     `publish_ready` refusera la tache pour toujours.
            //
            // Sans eux, la premiere tentative de correctif a vise le second
            // cas et n'a jamais rien repare : la branche ne s'est pas
            // declenchee une seule fois sur soixante-douze secondes.
            tache.switching_out.charge() as u8,
            {
                let occupe = tache.on_cpu.charge();
                if occupe >= 0 { courant_du_coeur(occupe as usize) as i64 } else { -1 }
            },
        );
    }
}

// BOUCHAUD_RELEVE_NMI_V1 (#283) -- OU S'EXECUTE UN COEUR FIGE, IF=0 COMPRIS.
//
// `STALL_IPI_RIP` est perime des qu'un coeur cesse de recevoir des IPI, et
// `RIP_TIMER` n'existe que pour le BSP. Au gel de main@eb6f115, le coeur 1
// tenait le verrou `Mm` attendu par le coeur 0 depuis 820 s, et son dernier RIP
// connu (`vma::protege`) datait de 820 s. La ligne de souffrance demande donc
// une NMI aux autres coeurs : chacun note ici son cadre interrompu et, s'il
// etait en mode noyau, les premiers mots de sa pile qui ressemblent a des
// adresses de l'image du noyau (pas de pointeurs de trame : la pile est
// balayee, la symbolisation hors ligne trie).
const NMI_MOTS_PILE: usize = 6;
const NMI_BALAYAGE: usize = 96;
/// Bornes plausibles de l'image du noyau (texte et donnees), en dessous de
/// 64 Mio : le chargeur legacy la projette a son adresse de lien, autour de
/// 0x200000. Le tas (0x1819...) et l'espace utilisateur (0x4000...) sont hors.
const NMI_IMAGE_MIN: u64 = 0x20_0000;
const NMI_IMAGE_MAX: u64 = 0x400_0000;
static NMI_SEQ: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static NMI_RIP: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static NMI_CS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static NMI_FLAGS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static NMI_PILE: [[AtomicU64; NMI_MOTS_PILE]; MAX_CPUS] =
    [const { [const { AtomicU64::new(0) }; NMI_MOTS_PILE] }; MAX_CPUS];

/// Appelee par le gestionnaire NMI. Aucune impression, aucun verrou.
pub fn note_nmi(rip: u64, cs: u64, rsp: u64, rflags: u64) {
    let cpu = local_cpu().min(MAX_CPUS - 1);
    NMI_RIP[cpu].store(rip, Ordering::Relaxed);
    NMI_CS[cpu].store(cs, Ordering::Relaxed);
    NMI_FLAGS[cpu].store(rflags, Ordering::Relaxed);
    let mut n = 0usize;
    // CS ring 0 ne suffit pas : dans la fenetre d'entree de `syscall`, RSP
    // est encore la pile UTILISATEUR. On ne lit que si la page de RSP est de
    // la RAM connue, dans la projection directe ou vivent les piles noyau
    // (allouees sur le tas) : jamais une adresse utilisateur, jamais un trou.
    let decalage = crate::kernel::memory::phys_offset();
    let pile_noyau = cs & 3 == 0
        && rsp & 7 == 0
        && rsp >= decalage
        && crate::kernel::memory::est_ram_connue((rsp - decalage) & !0xFFF, 0x1000);
    if pile_noyau {
        // On s'arrete au bord de sa page pour ne jamais lire au-dela.
        let fin_page = (rsp | 0xFFF) + 1;
        let mut adresse = rsp;
        let mut lus = 0usize;
        while n < NMI_MOTS_PILE && lus < NMI_BALAYAGE && adresse + 8 <= fin_page {
            let mot = unsafe { core::ptr::read_volatile(adresse as *const u64) };
            if (NMI_IMAGE_MIN..NMI_IMAGE_MAX).contains(&mot) && mot != rip {
                NMI_PILE[cpu][n].store(mot, Ordering::Relaxed);
                n += 1;
            }
            adresse += 8;
            lus += 1;
        }
    }
    for i in n..NMI_MOTS_PILE {
        NMI_PILE[cpu][i].store(0, Ordering::Relaxed);
    }
    NMI_SEQ[cpu].fetch_add(1, Ordering::Release);
}

/// Demande une NMI aux autres coeurs et attend leurs releves (2 ms au plus).
/// Rend le masque des coeurs qui ont repondu.
fn releve_nmi_des_autres() -> u64 {
    let moi = local_cpu();
    let en_ligne = crate::arch::x86_64::smp::schedulable_cpus().min(4);
    let mut avant = [0u64; 4];
    for c in 0..en_ligne {
        avant[c] = NMI_SEQ[c].load(Ordering::Acquire);
    }
    crate::arch::x86_64::smp::nmi_aux_autres_cpu();
    let debut = crate::kernel::timer::monotonic_ns();
    let mut repondu = 0u64;
    loop {
        for c in 0..en_ligne {
            if c != moi && NMI_SEQ[c].load(Ordering::Acquire) != avant[c] {
                repondu |= 1 << c;
            }
        }
        let attendus = ((1u64 << en_ligne) - 1) & !(1u64 << moi);
        if repondu & attendus == attendus
            || crate::kernel::timer::monotonic_ns().saturating_sub(debut) > 2_000_000
        {
            return repondu;
        }
        core::hint::spin_loop();
    }
}

// OU TOURNE UN COEUR QUI NE PROGRESSE PLUS
//
// Le blocage mm-ng6 laisse UNE tache vivante, `Ready`, `on_cpu=0`, dans
// aucune file, sans une seule faute de page pendant 285 secondes. Les files
// sont vides et les trois autres coeurs dorment : rien n'est perdu, rien
// n'attend un reveil. Le coeur 0 tourne donc dans une boucle du noyau qui ne
// se termine pas.
//
// Aucune sonde ne dit laquelle. `STALL_IPI_RIP` n'est rafraichi qu'a la
// reception d'un IPI, et il n'en circule plus aucun -- c'est justement le
// symptome. Le PIT, lui, continue de battre sur le BSP : son cadre
// d'interruption porte l'adresse exacte du code interrompu.
static RIP_TIMER: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static RIP_TIMER_NOYAU: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

/// Enregistre l'adresse interrompue par le timer.
///
/// Deux cases : la derniere vue, et la derniere vue EN MODE NOYAU. La seconde
/// est celle qui compte quand on cherche une boucle qui ne rend jamais la
/// main a l'espace utilisateur.
pub fn note_rip_timer(rip: u64, depuis_utilisateur: bool) {
    let cpu = local_cpu().min(MAX_CPUS - 1);
    RIP_TIMER[cpu].store(rip, Ordering::Relaxed);
    if !depuis_utilisateur {
        RIP_TIMER_NOYAU[cpu].store(rip, Ordering::Relaxed);
    }
}

pub fn rips_timer(cpu: usize) -> (u64, u64) {
    if cpu >= MAX_CPUS {
        return (0, 0);
    }
    (
        RIP_TIMER[cpu].load(Ordering::Relaxed),
        RIP_TIMER_NOYAU[cpu].load(Ordering::Relaxed),
    )
}
