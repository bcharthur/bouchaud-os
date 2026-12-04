// BOUCHAUD_MM_REMPLACABLE_V1 -- LE `Mm` D'UN PROCESSUS EST UNE REFERENCE, PAS UN CHAMP.
//
// Pourquoi
// ========
// `Process.mm` etait un `Arc<Mm>` FIGE a la creation du processus, et
// `execve` remplacait l'espace d'adressage EN PLACE dans ce `Mm`
// (`core::mem::replace(&mut mm.space, space)`). Tant qu'un `Mm` n'appartient
// qu'a un processus, c'est equivalent. Des qu'il est partage -- ce que
// `CLONE_VM|CLONE_VFORK` exige : le fils s'execute dans la memoire du pere
// jusqu'a son `execve` -- l'`execve` du fils detruirait l'espace du pere.
//
// C'est ce verrou qui obligeait `posix_spawn` (glibc et musl emettent
// `clone(CLONE_VM|CLONE_VFORK)`) a passer par un `fork` a COPIE COMPLETE :
// 11 a 18 ms de recopie par processus du navigateur, plus 7 a 10 ms pour
// rendre ces memes frames a l'`execve` qui suit (docs/current/PERF_LADYBIRD.md).
//
// Le contrat
// ==========
// * `Process.mm` est un `MmCourant` : une case qui designe le `Mm` COURANT.
//   `lock()` rend un garde qui TIENT le `Mm` qu'il a verrouille ; un `execve`
//   concurrent peut changer la case, il ne peut pas detruire ce qu'un garde
//   tient encore.
// * Un `Mm` rend lui-meme ses references (cache de pages propre, plages
//   `MAP_SHARED`) quand il meurt (`impl Drop for Mm`). Elles etaient rendues
//   par `Drop for Process` : avec un `Mm` partage, la mort du fils `vfork`
//   aurait rendu les references du PERE.
// * Le `execve` d'un processus dont le `Mm` est partage (fils vfork, ou pere
//   dont un fils vfork s'execute encore) INSTALLE un `Mm` neuf au lieu de
//   remplacer l'espace en place, et ne retire pas l'ancienne identite : elle
//   reste celle de l'autre processus.
//
// La case est un `SpinLockIrq` : elle est lue sur le chemin de commutation
// (`install`), interruptions masquees, et ne doit jamais pouvoir etre tenue
// par le contexte qu'une IRQ interrompt. Elle ne protege qu'un echange de
// pointeur : aucune autre prise sous elle.

/// La case qui designe le `Mm` courant d'un processus.
pub struct MmCourant {
    case: SpinLockIrq<Arc<Mm>>,
}

/// Un verrou sur l'etat d'un `Mm`, qui garde ce `Mm` vivant.
///
/// L'ordre des champs EST le contrat : un champ est detruit dans l'ordre de
/// declaration, donc le garde (qui emprunte l'interieur du `Mm`) tombe AVANT
/// la reference qui le fait vivre.
pub struct MmGarde {
    garde: SpinLockGuard<'static, MmState>,
    _mm: Arc<Mm>,
}

impl core::ops::Deref for MmGarde {
    type Target = MmState;
    #[inline]
    fn deref(&self) -> &MmState { &self.garde }
}

impl core::ops::DerefMut for MmGarde {
    #[inline]
    fn deref_mut(&mut self) -> &mut MmState { &mut self.garde }
}

impl MmCourant {
    pub fn new(mm: Arc<Mm>) -> Self {
        Self { case: SpinLockIrq::new(mm) }
    }

    /// Le `Mm` courant. Une reference : il survit a un `execve` concurrent.
    #[inline]
    pub fn get(&self) -> Arc<Mm> {
        Arc::clone(&self.case.lock())
    }

    /// Verrouille l'etat du `Mm` courant.
    ///
    /// `track_caller` : une attente longue nomme l'APPELANT
    /// (BOUCHAUD_SOUFFRANCE_SITE_DETENTEUR_V1), comme `Mm::lock`.
    #[track_caller]
    pub fn lock(&self) -> MmGarde {
        let mm = self.get();
        let garde = mm.lock();
        // SAFETY : `garde` emprunte l'interieur de l'allocation de `mm`, qui
        // ne bouge pas et vit tant que `_mm` existe ; `MmGarde` detruit
        // `garde` avant `_mm` (ordre des champs).
        let garde: SpinLockGuard<'static, MmState> = unsafe { core::mem::transmute(garde) };
        MmGarde { garde, _mm: mm }
    }

    /// Installe `neuf` et rend l'ancien `Mm`. Reserve a `execve`.
    pub fn remplace(&self, neuf: Arc<Mm>) -> Arc<Mm> {
        core::mem::replace(&mut *self.case.lock(), neuf)
    }

    // Les operations d'activation suivent le `Mm` COURANT : apres un
    // `execve`, c'est le nouvel espace que la commutation charge.
    #[inline]
    pub fn activate(&self) { self.get().activate() }
    #[inline]
    pub fn mark_inactive(&self, cpu: usize) { self.get().mark_inactive(cpu) }
    #[inline]
    pub fn reste_charge_ici(&self, cpu: usize) -> bool { self.get().reste_charge_ici(cpu) }
    #[inline]
    pub fn replace_activation(&self, identity: Arc<crate::kernel::vmm::AddressSpaceIdentity>) {
        self.get().replace_activation(identity)
    }
}

// BOUCHAUD_VFORK_REEL_V1 -- LE PERE ATTEND, LE FILS EMPRUNTE.
//
// `vfork` (et `clone(CLONE_VM|CLONE_VFORK)`, donc `posix_spawn`) : le fils
// s'execute sur le `Mm` du pere, sur une autre pile, et le FIL appelant du
// pere est suspendu jusqu'a ce que le fils ait fait `execve` ou soit mort.
// La suspension n'est pas une politesse : la glibc libere la pile du fils au
// retour de `clone` dans le pere ; un pere qui repartirait trop tot la
// rendrait sous les pieds du fils.
//
// Un lien, une liberation : `libere` est idempotent, et TOUT chemin qui met
// fin a l'emprunt (execve reussi, mort du dernier fil, destruction du
// processus en filet) l'appelle. Aucun chemin ne peut laisser le pere dormir.
pub struct LienVfork {
    libere: AtomicBool,
    file: crate::kernel::sync::WaitQueue,
    /// Le `Mm` emprunte : son compteur d'emprunts redescend a la liberation.
    mm: Arc<Mm>,
}

static VFORK_CREES: AtomicU64 = AtomicU64::new(0);
static VFORK_PAR_EXECVE: AtomicU64 = AtomicU64::new(0);
static VFORK_PAR_SORTIE: AtomicU64 = AtomicU64::new(0);
static VFORK_ATTENTE_NS: AtomicU64 = AtomicU64::new(0);
static VFORK_ATTENTE_PIRE_NS: AtomicU64 = AtomicU64::new(0);

/// Pourquoi l'emprunt finit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FinEmprunt {
    Execve,
    Sortie,
}

impl LienVfork {
    pub fn nouveau(mm: Arc<Mm>) -> Arc<Self> {
        mm.emprunts.fetch_add(1, Ordering::SeqCst);
        VFORK_CREES.fetch_add(1, Ordering::Relaxed);
        Arc::new(Self {
            libere: AtomicBool::new(false),
            file: crate::kernel::sync::WaitQueue::new(),
            mm,
        })
    }

    #[inline]
    pub fn est_libere(&self) -> bool {
        self.libere.load(Ordering::SeqCst)
    }

    /// Met fin a l'emprunt et reveille le pere. Idempotent.
    pub fn libere(&self, fin: FinEmprunt) {
        if self.libere.swap(true, Ordering::SeqCst) {
            return;
        }
        self.mm.emprunts.fetch_sub(1, Ordering::SeqCst);
        match fin {
            FinEmprunt::Execve => VFORK_PAR_EXECVE.fetch_add(1, Ordering::Relaxed),
            FinEmprunt::Sortie => VFORK_PAR_SORTIE.fetch_add(1, Ordering::Relaxed),
        };
        self.file.wake_all();
    }

    /// Le fil appelant du pere attend la fin de l'emprunt.
    ///
    /// Attente NON interruptible par un signal ordinaire, comme sous Linux
    /// (`TASK_KILLABLE`) : un signal n'y met pas fin, puisque reprendre le
    /// pere rendrait la pile du fils. Une tache CONDAMNEE (SIGKILL,
    /// exit_group d'un frere) n'attend plus : le `Mm` survit a sa mort, le
    /// fils le tient.
    ///
    /// L'echeance periodique n'est pas une scrutation du lien : un reveil le
    /// livre. Elle ne sert qu'a relire la condamnation, qui ne passe pas par
    /// cette file.
    pub fn attend(&self) {
        let debut = crate::kernel::timer::monotonic_ns();
        loop {
            let ticket = self.file.ticket();
            if self.est_libere() || condamnee_courante() {
                break;
            }
            let echeance = crate::kernel::timer::monotonic_ns().saturating_add(100_000_000);
            self.file.wait_until_noyau(ticket, echeance);
        }
        let attente = crate::kernel::timer::monotonic_ns().saturating_sub(debut);
        VFORK_ATTENTE_NS.fetch_add(attente, Ordering::Relaxed);
        VFORK_ATTENTE_PIRE_NS.fetch_max(attente, Ordering::Relaxed);
    }
}

impl Process {
    /// Termine l'emprunt `vfork` de ce processus, s'il en a un.
    pub fn libere_vfork(&self, fin: FinEmprunt) {
        let lien = self.vfork.lock().take();
        if let Some(lien) = lien {
            lien.libere(fin);
        }
    }

    /// Ce processus s'execute-t-il encore sur le `Mm` de son pere ?
    pub fn emprunte_mm(&self) -> bool {
        self.vfork.lock().is_some()
    }
}

/// (crees, finis par execve, finis par sortie, attente cumulee ns, pire ns)
pub fn vfork_stats() -> (u64, u64, u64, u64, u64) {
    (
        VFORK_CREES.load(Ordering::Relaxed),
        VFORK_PAR_EXECVE.load(Ordering::Relaxed),
        VFORK_PAR_SORTIE.load(Ordering::Relaxed),
        VFORK_ATTENTE_NS.load(Ordering::Relaxed),
        VFORK_ATTENTE_PIRE_NS.load(Ordering::Relaxed),
    )
}

/// BOUCHAUD_GETPPID_V1 -- le pere que `getppid` doit rendre.
///
/// Un pere vivant (enregistre, pas encore zombie) ; sinon 1 : l'orphelin est
/// rattache a init, comme sous Linux. Le pid 0 (processus lance par le noyau)
/// rend aussi 1.
pub fn ppid_visible(parent: u32) -> u32 {
    if parent == 0 {
        return 1;
    }
    match process_by_pid(parent) {
        Some(pere) if !pere.lifecycle.lock().zombie => parent,
        _ => 1,
    }
}

// BOUCHAUD_ESPACE_RENDU_A_LA_MORT_V1 -- LA MEMOIRE D'UN MORT REVIENT A SA MORT.
//
// Le defaut
// =========
// A la mort du dernier fil, les descripteurs et les handles natifs etaient
// rendus (BOUCHAUD_DESCRIPTEURS_A_LA_MORT_V1, ..._HANDLES_...), mais PAS
// l'espace d'adressage : il vivait dans le `Process`, donc jusqu'a ce que le
// pere recolte le zombie par `wait4` -- et pour toujours si le pere ne le
// faisait pas. Un renderer de 300 Mio tue gardait ses 300 Mio. Sous Linux,
// `exit_mm` rend la memoire a la mort ; le zombie ne garde que son statut.
//
// Ce qui le rend possible : le `Mm` remplacable (BOUCHAUD_MM_REMPLACABLE_V1).
// Le dernier fil, dans son propre contexte, quitte l'ancien CR3, attend
// qu'aucun autre coeur ne le tienne encore (le meme protocole que `execve`),
// pose dans la case le `Mm` des morts -- un espace vide, partage par tous les
// zombies et jamais execute -- et rend l'ancien.
//
// Ce qui n'est PAS rendu ici :
//   * le `Mm` d'un fils vfork mort sans `execve` : c'est celui du pere ;
//   * un `Mm` qu'un fils vfork emprunte encore : le fils s'execute dessus ;
// Les morts imposees suivent la file de retraite ci-dessous. Elles n'ont
// pas de dernier fil charge de quitter lui-meme le CR3.
static MM_MORT: SpinLock<Option<Arc<Mm>>> = SpinLock::new(None);
static ESPACES_RENDUS_A_LA_MORT: AtomicU64 = AtomicU64::new(0);
static PAGES_RENDUES_A_LA_MORT: AtomicU64 = AtomicU64::new(0);
static ESPACES_GARDES_A_LA_MORT: AtomicU64 = AtomicU64::new(0);
/// Borne de l'attente des autres coeurs avant de rendre l'espace d'un mort.
const QUIESCENCE_MORT_NS: u64 = 20_000_000;

/// Le `Mm` des morts : un espace vide, cree une fois, jamais active par un
/// fil utilisateur. `None` si meme sa table PML4 n'a pas pu etre allouee.
fn mm_des_morts() -> Option<Arc<Mm>> {
    let mut case = MM_MORT.lock();
    if case.is_none() {
        let space = AddressSpace::new()?;
        *case = Some(Arc::new(Mm::new(MmState {
            space,
            regions_natives: Vec::new(),
            brk_start: 0,
            brk: 0,
            mmap_next: crate::kernel::vmm::user_mmap_base(),
            partages: Vec::new(),
            limite_as: 0,
            promesses: crate::kernel::vma::Carte::new(),
            clean_pages: crate::kernel::task::PagesPropres::new(),
        })));
    }
    case.clone()
}

/// Rend l'espace d'adressage du processus courant, dont le fil courant est
/// le DERNIER et meurt. A appeler apres tout ce qui lit encore la memoire du
/// mort (`clear_child_tid`), jamais pour un fils vfork qui n'a pas fait
/// `execve` (`emprunteur`, lu AVANT `libere_vfork`).
///
/// Revient toujours, et ne laisse aucune reference vivante dans son cadre :
/// `sortie_du_fil` ne revient pas, et ce qu'elle garderait serait perdu.
pub(crate) fn rend_espace_a_la_mort(emprunteur: bool) {
    #[cfg(feature = "banc-sans-espace-rendu")]
    {
        let _ = emprunteur;
        return;
    }
    #[cfg(not(feature = "banc-sans-espace-rendu"))]
    rend_espace_a_la_mort_effectif(emprunteur);
}

#[cfg(not(feature = "banc-sans-espace-rendu"))]
fn rend_espace_a_la_mort_effectif(emprunteur: bool) {
    let tache = current();
    if tache.noyau || emprunteur {
        return;
    }
    let process = tache.process.clone();
    let ancien = process.mm.get();
    if ancien.est_emprunte() {
        ESPACES_GARDES_A_LA_MORT.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let mort = match mm_des_morts() {
        Some(mm) => mm,
        None => return,
    };
    if Arc::ptr_eq(&ancien, &mort) {
        return;
    }
    vide_quarantaine();
    let debut_ns = crate::kernel::timer::monotonic_ns();
    let identity = ancien.lock().space.identity();
    let cpu = smp::cpu_index();
    // Le protocole de `execve` : plus personne ne pourra activer cet espace,
    // et les coeurs qui le tiennent encore le lachent avant qu'on le rende.
    //
    // L'attente est BORNEE, contrairement a celle d'`execve` : rendre la
    // memoire a la mort est une optimisation, pas une obligation. Un coeur
    // qui ne lache pas l'ancien CR3 en `QUIESCENCE_MORT_NS` laisse l'espace
    // au zombie -- il partira a la recolte, comme avant ce lot -- plutot que
    // d'immobiliser le coeur du mourant (et ce qui attend derriere lui).
    identity.begin_retire();
    let echeance = crate::kernel::timer::monotonic_ns().saturating_add(QUIESCENCE_MORT_NS);
    #[cfg(feature = "banc-oom-quarantaine")]
    let banc = OOM_VICTIME.lock().as_ref().is_some_and(|v| v.pid == process.pid);
    #[cfg(not(feature = "banc-oom-quarantaine"))]
    let banc = false;
    let mut relances = 0u32;
    loop {
        let restants = identity.active_cpus() & !(1u64 << cpu);
        if restants == 0 && !banc {
            break;
        }
        if banc || crate::kernel::timer::monotonic_ns() >= echeance {
            // Un autre coeur tient encore l'ancien CR3. Rien n'est rendu : le
            // `Mm` part en QUARANTAINE, ou il ne sera detruit qu'une fois
            // plus aucun coeur actif dessus (`vide_quarantaine`). Avant, il
            // restait au zombie et `Drop for Process` le detruisait plus tard
            // sans relire les coeurs actifs.
            ESPACES_GARDES_A_LA_MORT.fetch_add(1, Ordering::Relaxed);
            crate::kernel::dmesg::log_fmt(format_args!(
                "ESPACE_QUARANTAINE t={} pid={} raison=quiescence coeurs={:#x}",
                crate::kernel::timer::monotonic_ms(), process.pid, restants,
            ));
            x86_64::instructions::interrupts::without_interrupts(|| {
                crate::kernel::vmm::activate_kernel();
                identity.mark_inactive(cpu);
                drop(process.mm.remplace(mort));
            });
            drop(identity);
            #[cfg(feature = "banc-oom-quarantaine")]
            if banc {
                // Le banc differe le drainage sans toucher au CR3 des autres coeurs.
                BANC_QUARANTAINE_JUSQU_A.store(
                    crate::kernel::timer::monotonic_ns() + 250_000_000, Ordering::Release,
                );
                crate::serial_println!("BANC_OOM_QUARANTAINE pid={}", process.pid);
            }
            ancien.publie_rendu_a_la_destruction(process);
            QUARANTAINE.lock().push(ancien);
            return;
        }
        // Une relance par coeur toutes les ~4096 iterations : assez pour
        // qu'un coeur au repos passe par l'ordonnanceur, sans inonder d'IPI.
        if relances % 4096 == 0 {
            for autre in 0..smp::MAX_CPUS.min(64) {
                if restants & (1u64 << autre) != 0 {
                    smp::reschedule_cpu(autre);
                }
            }
        }
        relances = relances.wrapping_add(1);
        core::hint::spin_loop();
    }
    // Ce coeur quitte l'ancien CR3 AVANT que la case ne change : une
    // commutation intercalee marquerait inactif le mauvais espace.
    x86_64::instructions::interrupts::without_interrupts(|| {
        crate::kernel::vmm::activate_kernel();
        identity.mark_inactive(cpu);
        drop(process.mm.remplace(mort));
    });
    // BOUCHAUD_BARRIERE_CR3_V1 : un coeur peut encore etre dans la fenetre
    // « bit efface, CR3 pas encore change » de `switch_to`.
    identity.barriere_cr3();
    let pages = ancien.lock().space.mapped_pages() as u64;
    drop(identity);
    // Dernier detenteur (sauf lecteur passager) : `Drop for Mm` rend les
    // references du cache, `Drop for AddressSpace` les frames.
    ancien.publie_rendu_a_la_destruction(Arc::clone(&process));
    drop(ancien);
    ESPACES_RENDUS_A_LA_MORT.fetch_add(1, Ordering::Relaxed);
    PAGES_RENDUES_A_LA_MORT.fetch_add(pages, Ordering::Relaxed);
    crate::kernel::dmesg::log_fmt(format_args!(
        "ESPACE_RENDU_A_LA_MORT t={} pid={} pages={} duree_us={}",
        crate::kernel::timer::monotonic_ms(),
        process.pid,
        pages,
        crate::kernel::timer::monotonic_ns().saturating_sub(debut_ns) / 1_000,
    ));
    drop(process);
}

// La file tient les morts imposees independamment du registre des taches
// et de waitpid. Le diagnostic la sert en contexte de fil, en dehors des IRQ.
static RETRAITS_FORCES: SpinLock<alloc::collections::VecDeque<Arc<Process>>> =
    SpinLock::new(alloc::collections::VecDeque::new());

fn differe_retrait_force(process: Arc<Process>) {
    RETRAITS_FORCES.lock().push_back(process);
}

fn sert_retraits_forces() {
    let budget = RETRAITS_FORCES.lock().len().min(8);
    for _ in 0..budget {
        let Some(process) = RETRAITS_FORCES.lock().pop_front() else { break; };
        if !retire_mm_force(&process) {
            differe_retrait_force(process);
        }
    }
}

fn retire_mm_force(process: &Arc<Process>) -> bool {
    // Un fil peut etre condamne et encore revenir d'une E/S noyau, ou
    // etre zombie et commuter sur sa pile. Aucun de ces deux cas ne
    // permet de detacher son espace. Relacher la lecture du registre
    // avant tout verrou du Mm ou toute attente d'IPI.
    if tasks().iter().any(|task| {
        task.process.pid == process.pid
            && (task.state != TaskState::Zombie
                || task.on_cpu >= 0
                || task.switching_out.charge())
    }) {
        return false;
    }
    let Some(mort) = mm_des_morts() else { return false; };
    let ancien = process.mm.get();
    if Arc::ptr_eq(&ancien, &mort) {
        return true;
    }
    if process.emprunte_mm() {
        // Le pere peut toujours executer cette identite. Detacher la
        // reference du fils et rendre l'emprunt, sans retrait du CR3 commun.
        drop(process.mm.remplace(mort));
        process.libere_vfork(FinEmprunt::Sortie);
        return true;
    }
    if ancien.est_emprunte() {
        return false;
    }
    let (identity, pml4, pages) = {
        let mm = ancien.lock();
        (mm.space.identity(), mm.space.pml4(), mm.space.mapped_pages())
    };
    if identity.active_cpus() != 0 || crate::kernel::vmm::current_pml4() == pml4 {
        return false;
    }
    identity.begin_retire();
    drop(process.mm.remplace(mort));
    identity.barriere_cr3();
    ancien.publie_rendu_a_la_destruction(Arc::clone(process));
    drop(ancien);
    ESPACES_RENDUS_A_LA_MORT.fetch_add(1, Ordering::Relaxed);
    PAGES_RENDUES_A_LA_MORT.fetch_add(pages as u64, Ordering::Relaxed);
    true
}

/// Espaces de morts dont un coeur tenait encore le CR3 a l'echeance.
/// Retires (`begin_retire`) : plus personne ne peut les activer.
#[cfg(feature = "banc-oom-quarantaine")]
static BANC_QUARANTAINE_JUSQU_A: AtomicU64 = AtomicU64::new(0);

static QUARANTAINE: SpinLock<Vec<Arc<Mm>>> = SpinLock::new(Vec::new());

/// Detruit les espaces en quarantaine qu'aucun coeur ne tient plus. Hors du
/// verrou : la destruction rend des milliers de frames.
/// Rend les espaces de la quarantaine que plus aucun coeur n'execute ; rend
/// le nombre de pages ainsi liberees.
pub fn vide_quarantaine() -> usize {
    #[cfg(feature = "banc-oom-quarantaine")]
    if crate::kernel::timer::monotonic_ns() < BANC_QUARANTAINE_JUSQU_A.load(Ordering::Acquire) {
        return 0;
    }
    let liberables: Vec<Arc<Mm>> = {
        let mut q = QUARANTAINE.lock();
        if q.is_empty() {
            return 0;
        }
        let mut sortis = Vec::new();
        let mut i = 0;
        while i < q.len() {
            if q[i].lock().space.active_cpus() == 0 {
                sortis.push(q.swap_remove(i));
            } else {
                i += 1;
            }
        }
        sortis
    };
    // Barriere HORS du verrou de l'Mm : on n'attend jamais d'acquittement
    // d'IPI en tenant un verrou qui coupe les interruptions.
    let mut pages = 0;
    for mm in liberables {
        let (identity, n) = {
            let garde = mm.lock();
            (garde.space.identity(), garde.space.mapped_pages())
        };
        identity.barriere_cr3();
        drop(mm);
        pages += n;
    }
    pages
}

/// Espaces encore en quarantaine.
pub fn quarantaine_len() -> usize {
    QUARANTAINE.lock().len()
}

/// (espaces rendus a la mort, pages rendues, espaces gardes car empruntes)
pub fn espaces_rendus_stats() -> (u64, u64, u64) {
    (
        ESPACES_RENDUS_A_LA_MORT.load(Ordering::Relaxed),
        PAGES_RENDUES_A_LA_MORT.load(Ordering::Relaxed),
        ESPACES_GARDES_A_LA_MORT.load(Ordering::Relaxed),
    )
}
