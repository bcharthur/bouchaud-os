pub struct MmState {
    pub space: AddressSpace,
    /// BOUCHAUD_SHM_PROJECTION_V1 : les `SharedRegion` natives projetees dans
    /// cet espace. Chaque entree tient la region vivante. APRES `space` :
    /// les champs sont detruits dans l'ordre, l'espace (donc ses PTE) d'abord.
    pub regions_natives: Vec<RegionProjetee>,
    pub brk_start: u64,
    pub brk: u64,
    pub mmap_next: u64,
    pub partages: Vec<Partage>,
    pub limite_as: u64,
    pub promesses: crate::kernel::vma::Carte,
    pub clean_pages: PagesPropres,
}

/// Une `SharedRegion` projetee : la plage, et la reference qui la garde.
#[derive(Clone)]
pub struct RegionProjetee {
    pub base: u64,
    pub length: u64,
    pub region: Arc<crate::kernel::native::object::Object>,
}

struct NotificationRendu(Arc<Process>);

impl Drop for NotificationRendu {
    fn drop(&mut self) {
        self.0.espace_rendu.store(true, Ordering::Release);
        #[cfg(feature = "banc-oom-quarantaine")]
        if OOM_VICTIME.lock().as_ref().is_some_and(|v| v.pid == self.0.pid) {
            crate::serial_println!("BANC_OOM_ESPACE_RENDU pid={}", self.0.pid);
        }
    }
}

pub struct Mm {
    inner: SpinLock<MmState>,
    activation: SpinLock<Arc<crate::kernel::vmm::AddressSpaceIdentity>>,
    /// Fils `vfork` qui s'executent encore sur ce `Mm` (BOUCHAUD_VFORK_REEL_V1).
    /// Non nul : un `execve` d'un de ses processus doit installer un `Mm`
    /// neuf, jamais remplacer cet espace en place.
    pub emprunts: AtomicUsize,
    // Detruit apres inner, donc apres les tables et les frames du Mm.
    notification_rendu: SpinLock<Option<NotificationRendu>>,
}
impl Mm {
    pub fn new(state: MmState) -> Self {
        let activation = state.space.identity();
        Self {
            inner: SpinLock::new(state),
            activation: SpinLock::new(activation),
            emprunts: AtomicUsize::new(0),
            notification_rendu: SpinLock::new(None),
        }
    }

    // Le processus doit deja avoir quitte ce Mm, pour eviter un cycle Arc.
    fn publie_rendu_a_la_destruction(&self, processus: Arc<Process>) {
        *self.notification_rendu.lock() = Some(NotificationRendu(processus));
    }

    /// Ce `Mm` est-il partage avec un fils `vfork` encore en cours ?
    #[inline]
    pub fn est_emprunte(&self) -> bool {
        self.emprunts.load(Ordering::SeqCst) != 0
    }
    /// `track_caller` : une attente longue nomme l'APPELANT, pas cette ligne
    /// (BOUCHAUD_SOUFFRANCE_SITE_DETENTEUR_V1 ; gel de main@eb6f115 : `processus.rs:24`).
    #[track_caller]
    pub fn lock(&self) -> SpinLockGuard<'_, MmState> { self.inner.lock() }
    pub fn activate(&self) {
        loop {
            let identity = Arc::clone(&self.activation.lock());
            if unsafe { identity.try_activate() } {
                return;
            }
            core::hint::spin_loop();
        }
    }
    pub fn mark_inactive(&self, cpu: usize) {
        let identity = Arc::clone(&self.activation.lock());
        identity.mark_inactive(cpu);
    }

    /// BOUCHAUD_CR3_MEME_ESPACE_V1 : l'espace COURANT de ce processus est-il
    /// celui que ce coeur execute ? (Faux apres un `exec` qui l'a remplace.)
    pub fn reste_charge_ici(&self, cpu: usize) -> bool {
        self.activation.lock().charge_ici(cpu)
    }

    pub fn replace_activation(&self, identity: Arc<crate::kernel::vmm::AddressSpaceIdentity>) {
        *self.activation.lock() = identity;
    }
}

/// La table des descripteurs d'un processus.
///
/// Elle porte le rang `FdTable`, en amont de `Vfs` : un appel systeme resout
/// son descripteur PUIS touche le systeme de fichiers. L'ordre inverse existait
/// -- `write`, `openat` et `getdents` tenaient le RAMFS pendant qu'ils
/// reportaient un offset -- et seul le gros verrou empechait les deux sens de
/// se croiser. Le rang rend l'inversion detectable sans attendre l'entrelacement.
pub struct FileTable { inner: RankedSpinLock<FdTable> }
impl FileTable {
    pub fn new(table: FdTable) -> Self {
        Self { inner: RankedSpinLock::new(LockClass::FdTable, table) }
    }
    #[track_caller]
    pub fn lock(&self) -> RankedSpinLockGuard<'_, FdTable> { self.inner.lock() }

    /// Installe un descripteur ; rend son numero, ou `-EMFILE`.
    pub fn installe(&self, desc: crate::kernel::fd::FileDesc) -> i32 {
        let refuse = match self.lock().insert(desc) {
            Ok(fd) => return fd,
            Err(desc) => desc,
        };
        crate::kernel::fd::ferme_hors_verrou([refuse]);
        -(crate::kernel::abi::errno::EMFILE as i32)
    }

    /// Les deux, ou aucun.
    pub fn installe_paire(&self, a: crate::kernel::fd::FileDesc, b: crate::kernel::fd::FileDesc) -> Result<(i32, i32), i64> {
        let premier = self.installe(a);
        if premier < 0 {
            crate::kernel::fd::ferme_hors_verrou([b]);
            return Err(premier as i64);
        }
        let second = self.installe(b);
        if second < 0 {
            let retire = self.lock().retire(premier);
            crate::kernel::fd::ferme_hors_verrou(retire);
            return Err(second as i64);
        }
        Ok((premier, second))
    }
}

pub struct ProcessMetadata {
    pub name: String,
    /// `argv`, chaque argument suivi d'un NUL : `/proc/<pid>/cmdline`.
    pub arguments: Vec<u8>,
    pub cwd: usize,
    /// Partage entre threads, copie au fork et conserve par execve.
    pub umask: u16,
    pub uid: u32,
    pub gid: u32,
    pub ecran: Option<EcranVirtuel>,
    /// BOUCHAUD_JIT_RWX_V1 : l'image est un lanceur Java installe par root
    /// (`security::policy::lanceur_jit_de_confiance`), verifie a l'exec,
    /// hors de tout verrou de processus. La politique lit ce drapeau ; elle
    /// ne reprend pas le verrou du systeme de fichiers.
    pub image_jit_sure: bool,
    /// Groupe de processus et session (BOUCHAUD_GROUPES_PROCESSUS_V1) : herites
    /// au fork, conserves par execve, changes par `setpgid` / `setsid`.
    pub pgid: u32,
    pub sid: u32,
}

/// `groupe_en_sortie` (BOUCHAUD_GROUPE_RECLAME_V1) : un fil du processus a
/// RECLAME le groupe -- `exit_group` ou `execve` -- et va tuer les autres.
/// Pose sous ce verrou, relu sous ce verrou : c'est ce qui remplace la
/// serialisation que le gros verrou donnait a ces appels.
///
/// `par_signal` (BOUCHAUD_STATUT_SORTIE_V1) : le processus est MORT d'un
/// signal ; `exit_code` vaut alors `128 + signal` (la convention des shells,
/// gardee pour les journaux). Pose sous ce verrou AVEC `exit_code` : `wait4`
/// ne devine plus une mort par signal d'un code >= 128, qu'un `exit(130)`
/// produit aussi.
/// `argv` au format de `/proc/<pid>/cmdline`, borne a une page comme l'etait
/// Linux : un argument geant ne doit pas doubler dans le noyau.
pub fn ligne_de_commande(argv: &[String]) -> Vec<u8> {
    let mut v = Vec::new();
    for a in argv {
        v.extend_from_slice(a.as_bytes());
        v.push(0);
        if v.len() >= 4096 {
            v.truncate(4095);
            v.push(0);
            break;
        }
    }
    v
}

pub struct ProcessLifecycle { pub exit_code: i32, pub par_signal: bool, pub zombie: bool, pub threads: usize, pub groupe_en_sortie: bool }

pub struct Process {
    pub pid: u32,
    /// PID du parent (0 pour le processus lance depuis le shell).
    pub parent: u32,
    /// Groupe applicatif léger. Un nouveau processus racine crée son groupe;
    /// fork hérite l'identité, sans influencer le placement scheduler.
    pub resource_group_id: u32,
    pub resource_group_name: String,
    /// Le `Mm` COURANT (BOUCHAUD_MM_REMPLACABLE_V1) : `execve` peut le
    /// remplacer, un fils vfork le partage.
    pub mm: MmCourant,
    /// L'emprunt du `Mm` du pere, tant que ce fils vfork n'a ni fait `execve`
    /// ni fini (BOUCHAUD_VFORK_REEL_V1).
    pub vfork: SpinLock<Option<Arc<LienVfork>>>,
    pub files: Arc<FileTable>,
    pub metadata: SpinLock<ProcessMetadata>,
    pub lifecycle: SpinLock<ProcessLifecycle>,
    /// Publie apres le rendu du Mm, y compris apres une quarantaine.
    pub espace_rendu: AtomicBool,
    pub signals: SpinLock<crate::kernel::signal::SignalState>,
    /// Temps CPU des fils de ce processus dont l'emplacement a ete recycle.
    pub temps_recycle: TempsRecycle,
    /// Appels systeme de ce processus, par numero (BOUCHAUD_APPELS_PAR_PROCESSUS_V1).
    pub appels: AppelsSyscall,
    /// BOUCHAUD_API_NATIVE_V1 : une application native, sans POSIX. Le meme fait
    /// que `security::policy`, lisible sans verrou a chaque appel systeme.
    pub natif: AtomicBool,
    /// BOUCHAUD_VEILLE_V1 : ses fils s'endorment au retour vers le ring 3.
    pub gele: AtomicBool,
}

/// Nombre de numeros d'appel systeme comptes par processus.
pub const APPELS_NR_MAX: usize = 512;

/// BOUCHAUD_APPELS_PAR_PROCESSUS_V1 -- combien d'appels systeme, et
/// lesquels, chaque processus fait.
///
/// Endurance 37654172489 (TCG, 10 min) : des services AU REPOS brulent un
/// coeur en continu -- ImageDecoder 20 %, RequestServer 21 % (ils decodent un
/// pixel toutes les ~16 s), le Compositor 72 % -- pendant qu'un cadre
/// `srcdoc` de 200x80 met 16 s en moyenne a charger. Une boucle
/// d'evenements qui tourne a vide se voit dans ses appels, pas dans son
/// temps : la table `SYSCALL_TEMPS` est GLOBALE et ne dit pas qui. Un
/// compteur par numero, ecrit par le seul fil appelant en `Relaxed` : un
/// increment atomique par appel systeme, aucun verrou.
pub struct AppelsSyscall {
    pub total: core::sync::atomic::AtomicU64,
    par_nr: [core::sync::atomic::AtomicU32; APPELS_NR_MAX],
}

impl AppelsSyscall {
    pub const fn neuf() -> Self {
        Self {
            total: core::sync::atomic::AtomicU64::new(0),
            par_nr: [const { core::sync::atomic::AtomicU32::new(0) }; APPELS_NR_MAX],
        }
    }

    #[inline]
    pub fn note(&self, nr: u64) {
        use core::sync::atomic::Ordering;
        self.total.fetch_add(1, Ordering::Relaxed);
        if let Some(case) = self.par_nr.get(nr as usize) {
            case.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Les trois numeros les plus appeles : (numero, appels), 0 si absent.
    pub fn trois_premiers(&self) -> [(u16, u32); 3] {
        use core::sync::atomic::Ordering;
        let mut top = [(0u16, 0u32); 3];
        for (nr, case) in self.par_nr.iter().enumerate() {
            let n = case.load(Ordering::Relaxed);
            if n > top[2].1 {
                top[2] = (nr as u16, n);
                if top[2].1 > top[1].1 {
                    top.swap(1, 2);
                }
                if top[1].1 > top[0].1 {
                    top.swap(0, 1);
                }
            }
        }
        top
    }
}

/// BOUCHAUD_COMPTA_SEQLOCK_V1 -- le temps des fils disparus d'un processus.
///
/// Un fil mort reste lisible tant que son emplacement de tache n'est pas
/// reutilise ; une fois ecrase, ses compteurs quittaient le total du
/// processus, et `utime` de /proc/<pid>/stat RECULAIT (sonde compta-stress,
/// QEMU : « fils pid=48 utime=1<-2 »). Le registre les verse ici AVANT
/// l'ecrasement, sous sa section d'ecriture -- qui attend tous les lecteurs :
/// un parcours de la table voit donc le fil OU ce versement, jamais les deux,
/// jamais aucun.
pub struct TempsRecycle {
    pub user_ns: core::sync::atomic::AtomicU64,
    pub noyau_ns: core::sync::atomic::AtomicU64,
}

impl TempsRecycle {
    pub const fn neuf() -> Self {
        Self {
            user_ns: core::sync::atomic::AtomicU64::new(0),
            noyau_ns: core::sync::atomic::AtomicU64::new(0),
        }
    }
}

// Compile-time contract: Task and the registry may transfer/share Process
// references across CPUs without relying on the BKL.
#[allow(dead_code)]
fn assert_process_is_send_sync() {
    fn assert_traits<T: Send + Sync>() {}
    assert_traits::<Process>();
    assert_traits::<Mm>();
    assert_traits::<FileTable>();
}

/// Redirection de `/dev/fb0` vers une surface partagee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EcranVirtuel {
    /// Nœud RAMFS anonyme qui porte les pixels.
    pub node: usize,
    pub largeur: u32,
    pub hauteur: u32,
    /// Octets par ligne.
    pub pas: u32,
}

/// Une plage `MAP_SHARED` projetee dans un processus.
///
/// Elle existe pour une seule raison : savoir quelle reference rendre au cache
/// de pages quand la plage disparait — par `munmap`, par `execve` ou avec le
/// processus. Sans cette trace, `munmap` ne saurait pas quel nœud il vient de
/// lacher, et les frames resteraient allouees pour toujours.
#[derive(Clone, Copy)]
pub struct Partage {
    pub base: u64,
    pub length: u64,
    pub node: usize,
}

#[derive(Clone, Copy)]
pub struct CleanPageMapping {
    pub virt: u64,
    pub key: crate::kernel::clean_page_cache::Key,
}

/// BOUCHAUD_PAGES_PROPRES_ORDONNEES_V1 -- les pages de fichier propres
/// projetees dans un espace, ordonnees par adresse.
///
/// Avant : un `Vec` dans l'ordre des fautes, une entree par page de fichier
/// projetee (des milliers pour les bibliotheques de Ladybird), PARCOURU ET
/// REECRIT EN ENTIER a chaque `munmap`, `madvise(DONTNEED)`, `mprotect` en
/// ecriture et remplacement `MAP_FIXED`, sous le verrou mm. Ici : insertion et
/// retrait d'une plage en O(log n + k). La cle (adresse, numero d'insertion)
/// garde exactement l'ancien multiensemble -- deux entrees pour une meme page
/// restent deux entrees, chacune rendue une fois.
#[derive(Clone, Default)]
pub struct PagesPropres {
    pages: alloc::collections::BTreeMap<(u64, u64), crate::kernel::clean_page_cache::Key>,
    suivant: u64,
}

impl PagesPropres {
    pub const fn new() -> Self {
        Self { pages: alloc::collections::BTreeMap::new(), suivant: 0 }
    }

    pub fn push(&mut self, mapping: CleanPageMapping) {
        self.suivant = self.suivant.wrapping_add(1);
        self.pages.insert((mapping.virt, self.suivant), mapping.key);
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// Dans l'ordre des adresses.
    pub fn iter(&self) -> impl Iterator<Item = CleanPageMapping> + '_ {
        self.pages.iter().map(|(&(virt, _), &key)| CleanPageMapping { virt, key })
    }

    fn plage(&self, addr: u64, fin: u64) -> impl Iterator<Item = (&(u64, u64), &crate::kernel::clean_page_cache::Key)> + '_ {
        self.pages.range((addr, 0)..(fin.max(addr), 0))
    }
}

impl IntoIterator for PagesPropres {
    type Item = CleanPageMapping;
    type IntoIter = alloc::vec::IntoIter<CleanPageMapping>;
    fn into_iter(self) -> Self::IntoIter {
        self.pages.into_iter().map(|((virt, _), key)| CleanPageMapping { virt, key })
            .collect::<Vec<_>>().into_iter()
    }
}

impl MmState {
    /// BOUCHAUD_SHM_PROJECTION_V1 : retire les projections natives que
    /// `[addr, addr+len)` couvre ENTIEREMENT. Une projection seulement
    /// entamee reste tenue jusqu'a la fin de l'espace : garder une region un
    /// peu plus longtemps est sans danger, la rendre trop tot ne l'est pas.
    /// L'appelant les detruit APRES l'invalidation TLB du retrait.
    pub fn retire_regions_natives(&mut self, addr: u64, len: u64) -> Vec<RegionProjetee> {
        let fin = addr.saturating_add(len);
        let mut rendues = Vec::new();
        self.regions_natives.retain(|r| {
            if r.base >= addr && r.base.saturating_add(r.length) <= fin {
                rendues.push(r.clone());
                false
            } else {
                true
            }
        });
        rendues
    }

    pub fn retire_clean_pages(&mut self, addr: u64, len: u64) -> Vec<crate::kernel::clean_page_cache::Key> {
        let fin = addr.saturating_add(len);
        let cles: Vec<(u64, u64)> = self.clean_pages.plage(addr, fin).map(|(&cle, _)| cle).collect();
        cles.into_iter().filter_map(|cle| self.clean_pages.pages.remove(&cle)).collect()
    }

    /// Les pages propres de `[addr, addr+len)`, en plages contigues.
    pub fn plages_propres(&self, addr: u64, len: u64) -> Vec<(u64, u64)> {
        let fin = addr.saturating_add(len);
        let mut plages: Vec<(u64, u64)> = Vec::new();
        for (&(virt, _), _) in self.clean_pages.plage(addr, fin) {
            let apres = virt + crate::kernel::vmm::PAGE_SIZE;
            match plages.last_mut() {
                Some(derniere) if virt <= derniere.1 => derniere.1 = derniere.1.max(apres),
                _ => plages.push((virt, apres)),
            }
        }
        plages
    }

    pub fn release_clean_pages(&mut self) {
        for mapping in core::mem::take(&mut self.clean_pages) {
            crate::kernel::clean_page_cache::release(mapping.key);
        }
    }
    /// Le nœud partage qui couvre cette adresse, s'il y en a un.
    pub fn partage_a(&self, addr: u64) -> Option<usize> {
        self.partages
            .iter()
            .find(|p| addr >= p.base && addr < p.base + p.length)
            .map(|p| p.node)
    }

    /// Retire `[addr, addr+len)` des plages partagees. A middle punch splits
    /// one mapping reference into two; prefix/suffix punches retain exactly
    /// one reference, and complete removal returns the reference to release.
    pub fn retire_partages(&mut self, addr: u64, len: u64) -> Vec<usize> {
        let fin = addr.saturating_add(len);
        let mut rendus = Vec::new();
        let mut restantes = Vec::with_capacity(self.partages.len() + 1);
        for p in self.partages.drain(..) {
            let p_fin = p.base.saturating_add(p.length);
            if fin <= p.base || addr >= p_fin {
                restantes.push(p);
                continue;
            }

            let gauche = addr.saturating_sub(p.base);
            let droite = p_fin.saturating_sub(fin);
            if gauche != 0 {
                restantes.push(Partage {
                    base: p.base,
                    length: gauche,
                    node: p.node,
                });
            }
            if droite != 0 {
                restantes.push(Partage {
                    base: fin,
                    length: droite,
                    node: p.node,
                });
            }
            match (gauche != 0, droite != 0) {
                (false, false) => rendus.push(p.node),
                (true, true) => crate::kernel::partage::mappe(p.node),
                _ => {}
            }
        }
        self.partages = restantes;
        rendus
    }

    /// Relache toutes les plages partagees (`execve`, fin du processus).
    pub fn relache_partages(&mut self) {
        let nœuds: Vec<usize> = self.partages.iter().map(|p| p.node).collect();
        self.partages.clear();
        for node in nœuds {
            crate::kernel::partage::demappe(node);
        }
    }

    /// Taille actuelle de l'espace d'adressage, en octets.
    ///
    /// Ce noyau n'a pas d'allocation paresseuse : `mmap` et `brk` mappent
    /// immediatement ce qu'ils promettent. Taille virtuelle et taille residente
    /// coincident donc, et compter les pages possedees est une mesure exacte de
    /// ce que `RLIMIT_AS` borne.
pub fn taille_as(&self) -> u64 {
        let virtuel =
            crate::kernel::vma::octets_virtuels(&self.promesses);
        let resident = self.space.mapped_pages() as u64
            * crate::kernel::vmm::PAGE_SIZE;
        core::cmp::max(virtuel, resident)
    }

    /// Cette croissance tiendrait-elle sous `RLIMIT_AS` ?
    pub fn tient_sous_limite(&self, croissance: u64) -> bool {
        self.limite_as == 0 || self.taille_as() + croissance <= self.limite_as
    }
}

// BOUCHAUD_PROCESSUS_DETRUITS_V1 : chaque `Process` enregistre doit finir par
// etre DETRUIT. `crees - detruits` est le nombre de processus encore en
// memoire ; s'il croit avec le nombre de sorties, c'est une fuite (la memoire
// d'un processus n'est rendue que par sa destruction).
static PROCESSUS_CREES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static PROCESSUS_DETRUITS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub(crate) fn note_processus_cree() {
    PROCESSUS_CREES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

/// (crees, detruits) depuis le demarrage.
pub fn processus_crees_detruits() -> (u64, u64) {
    (
        PROCESSUS_CREES.load(core::sync::atomic::Ordering::Relaxed),
        PROCESSUS_DETRUITS.load(core::sync::atomic::Ordering::Relaxed),
    )
}

impl Drop for Process {
    /// Un processus qui disparait rend ses references sur le cache partage.
    ///
    /// C'est le filet : `munmap` couvre le cas ordinaire, celui-ci couvre la
    /// mort brutale — un `SIGKILL`, une faute de page fatale, un `exit` sans
    /// menage. Sans lui, tuer un renderer suffirait a faire fuir ses surfaces.
    fn drop(&mut self) {
        PROCESSUS_DETRUITS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        crate::kernel::security::policy::forget(self.pid);
        // Filet BOUCHAUD_VFORK_REEL_V1 : un fils vfork detruit sans etre passe
        // par la sortie de son dernier fil ne doit pas laisser son pere dormir.
        self.libere_vfork(FinEmprunt::Sortie);
        // Les references du cache partage appartiennent au `Mm`, qui les rend
        // lui-meme a SA mort (BOUCHAUD_MM_REMPLACABLE_V1) : un `Mm` partage
        // avec un fils vfork survit a celui des deux qui meurt le premier.
    }
}

impl Drop for Mm {
    /// Un espace qui disparait rend ses references sur le cache partage.
    ///
    /// C'est le filet : `munmap` couvre le cas ordinaire, celui-ci couvre la
    /// mort brutale — un `SIGKILL`, une faute de page fatale, un `exit` sans
    /// menage. Sans lui, tuer un renderer suffirait a faire fuir ses surfaces.
    /// Il vivait dans `Drop for Process` ; il suit desormais l'espace, qui
    /// peut survivre au processus (fils vfork) ou le preceder (`execve`).
    fn drop(&mut self) {
        let (pml4, clean, shared) = {
            let mut mm = self.inner.lock();
            let pml4 = mm.space.pml4();
            let clean = core::mem::take(&mut mm.clean_pages);
            let shared = core::mem::take(&mut mm.partages);
            (pml4, clean, shared)
        };
        forget_fault_space(pml4);
        for mapping in clean {
            crate::kernel::clean_page_cache::release(mapping.key);
        }
        for mapping in shared {
            crate::kernel::partage::demappe(mapping.node);
        }
        crate::kernel::abi::shm::purge();
    }
}

