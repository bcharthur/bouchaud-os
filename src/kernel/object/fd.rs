//! Descripteurs de fichiers d'un processus.
//!
//! Un descripteur pointe soit sur un nœud RAMFS, soit sur un peripherique
//! synthetique. Les peripheriques sont ceux dont une pile graphique attend
//! l'existence :
//!
//! - `/dev/fb0` : framebuffer, `mmap`-able et interrogeable par les ioctls
//!   `FBIOGET_*SCREENINFO` (plugin `linuxfb` de Qt, `fbdev` de SDL) ;
//! - `/dev/input/event0` et `event1` : evenements clavier et souris au format
//!   `struct input_event` d'evdev ;
//! - `/dev/null`, `/dev/zero`, `/dev/urandom`, `/dev/tty`.
//!
//! Les tubes (`pipe2`) sont necessaires des qu'une bibliotheque veut se
//! reveiller elle-meme depuis un autre thread : c'est exactement ce que fait la
//! boucle d'evenements de Qt (le « wakeup pipe »).

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use crate::kernel::sync::SpinLock;
use crate::kernel::sync::{WaitQueue, WaitTicket};
use core::ops::{Deref, DerefMut};

#[path = "epoll_core.rs"]
pub mod epoll_core;

/// Mode d'acces d'un descripteur ouvert en lecture et en ecriture.
///
/// Ce nombre appartient au contrat de l'ABI utilisateur de Bouchaud. Le
/// conserver ici evite que les producteurs de memoire partagee fabriquent un
/// fichier inscriptible tout en publiant, par oubli, un descripteur en lecture
/// seule.
const ACCES_LECTURE_ECRITURE: u32 = 2;

/// Nature d'un descripteur ouvert.
#[derive(Clone)]
pub enum FdKind {
    /// Console : lecture clavier, ecriture ecran/serie.
    Console,
    /// Terminal intégré. 0 pour le maître, 1 pour l’esclave.
    Pty(Arc<SpinLock<crate::kernel::abi::pty::Pty>>, usize),
    /// Fichier RAMFS (index de nœud).
    File(usize),
    /// Repertoire RAMFS parcouru par `getdents64`.
    Dir(usize),
    /// `/dev/null`.
    Null,
    /// `/dev/zero`.
    Zero,
    /// `/dev/urandom`, `/dev/random`.
    Random,
    /// `/dev/fb0`.
    Framebuffer,
    /// Nœud de rendu VirtIO-GPU et identité de son ouverture.
    GpuRender(Arc<()>),
    /// Le meme nœud, servi par le GPU AMD.
    GpuAmd(Arc<crate::drivers::amd::clients::Client>),
    /// `sync_file` : la fin d'un travail confie au GPU AMD. Lisible des qu'il
    /// est fini ; se passe d'un appel, ou d'un processus, a l'autre.
    GpuTravail(crate::drivers::amd::clients::Travail),
    /// sync_file d'une clôture déjà confirmée par VirtIO.
    #[cfg(feature = "banc-gpu-venus")]
    GpuFence(u64),
    /// `/dev/input/event0` (clavier).
    InputKeyboard,
    /// `/dev/input/event1` (souris).
    InputMouse,
    /// `/dev/dsp` : sortie audio PCM, facon OSS.
    Audio,
    /// Extremite d'un tube : (etat partage, cote lecture ?).
    Pipe(Arc<SpinLock<PipeState>>, bool),
    /// Instance `epoll` : sa liste d'interet (BOUCHAUD_EPOLL_FRONT_V1).
    Epoll(Arc<SpinLock<epoll_core::Liste<Identite>>>),
    /// `eventfd` : compteur 64 bits partage entre threads.
    EventFd(Arc<SpinLock<EventFdState>>),
    /// `inotify` : surveillance de fichiers (BOUCHAUD_INOTIFY_V1).
    Inotify(Arc<SpinLock<crate::fs::inotify::Etat>>),
    /// `timerfd` : echeance et periode, en ticks du timer noyau.
    TimerFd(Arc<SpinLock<TimerFdState>>),
    /// Socket reseau (TCP ou UDP).
    Socket(Arc<SpinLock<crate::kernel::abi::net::SocketState>>),
    /// Extremite de `socketpair` : (tampon de lecture, tampon d'ecriture).
    ///
    /// Deux tampons et non un : un socket est bidirectionnel, chaque extremite
    /// lit dans celui que l'autre alimente.
    SocketPair(Arc<SpinLock<Canal>>, Arc<SpinLock<Canal>>),
    /// Console virtuelle `/dev/tty0` : ne sert qu'a ses ioctls de mode
    /// graphique, les entrees/sorties passent par la console.
    VirtualTerminal,
    /// Instantane en memoire, produit a l'ouverture et lu comme un fichier.
    ///
    /// C'est ce qui permet a `/proc/self/…` de decrire le processus **courant**
    /// sans que le RAMFS n'ait a porter une copie par processus. Un fichier
    /// ecrit dans `/proc/self/` serait partage par tout le systeme : le
    /// gestionnaire de fenetres et le navigateur y liraient la meme chose,
    /// c'est-a-dire la mauvaise pour l'un des deux.
    ///
    /// Le contenu est fige a l'ouverture. C'est la meme convention que les
    /// autres fichiers de `/proc` sur Bouchaud (voir `sysroot.rs` : « ce sont
    /// des instantanes, pas des vues vivantes »), et elle suffit aux
    /// consommateurs reels, qui ouvrent, lisent d'un trait et referment.
    Instantane(Arc<Vec<u8>>),
    /// BOUCHAUD_VFS_DOSSIERS_MONTES_V1 : un repertoire servi par un systeme
    /// monte et absent du RAMFS (`/proc/<pid>`, `/dev/input`) : ses entrees
    /// (inode stable, nom, repertoire ?) relevees a l'ouverture.
    DossierMonte(Arc<Vec<(u64, String, bool)>>),
}

/// Etat partage d'un tube.
///
/// Le tampon ne suffit pas : il faut savoir **combien d'extremites existent
/// encore**. Un tube vide dont il reste un ecrivain doit faire attendre le
/// lecteur ; le meme tube vide sans plus aucun ecrivain doit rendre 0, la fin
/// de fichier. Sans ce comptage, les deux situations sont indiscernables et il
/// faut choisir la mauvaise reponse dans un cas sur deux.
pub struct PipeState {
    pub buffer: Vec<u8>,
    /// Descripteurs ouverts sur le cote lecture.
    pub readers: usize,
    /// Descripteurs ouverts sur le cote ecriture.
    pub writers: usize,
    /// Un recueil n'est lu qu'a la fin du programme : plein, il se ferme.
    recueil: Option<usize>,
}

impl PipeState {
    fn new() -> Self {
        // Un `pipe()` cree exactement une extremite de chaque cote.
        PipeState { buffer: Vec::new(), readers: 1, writers: 1, recueil: None }
    }

    /// Place restante avant saturation.
    pub fn place(&self) -> usize {
        self.recueil.unwrap_or(CAPACITE_CANAL).saturating_sub(self.buffer.len())
    }

    pub fn recueil_plein(&self) -> bool { self.recueil.is_some() && self.place() < PIPE_BUF }
}

/// Cree l'etat partage d'un nouveau tube.
pub fn new_pipe() -> Arc<SpinLock<PipeState>> {
    Arc::new(SpinLock::new(PipeState::new()))
}

/// L'entree standard de `p` devient `octets`, puis la fin.
pub fn pose_entree(p: &crate::kernel::task::Process, octets: &[u8]) {
    let tube = new_pipe();
    tube.lock().buffer.extend_from_slice(octets);
    // Son bout d'ecriture se ferme aussitot : le programme lit, puis la fin.
    drop(FileDesc::new(FdKind::Pipe(tube.clone(), false)));
    pose(p, 0, FileDesc::new(FdKind::Pipe(tube, true)));
}

fn pose(p: &crate::kernel::task::Process, numero: usize, d: FileDesc) {
    let ancien = p.files.lock().set(numero, d);
    ferme_hors_verrou(ancien);
}

/// Ce qu'un programme ecrit, garde jusqu'a sa fin par qui l'attend.
pub struct Recueil { tube: Arc<SpinLock<PipeState>>, _lecteur: FileDesc }

impl Recueil {
    pub fn neuf(max: usize) -> Self {
        let tube = new_pipe();
        tube.lock().recueil = Some(max);
        // Le bout d'ecriture compte des la creation : le premier `recoit` le prend.
        Recueil { _lecteur: FileDesc::new(FdKind::Pipe(tube.clone(), true)), tube }
    }
    /// Les sorties `numeros` de `p` y vont, dans l'ordre ou il les ecrit.
    pub fn recoit(&self, p: &crate::kernel::task::Process, numeros: &[usize]) {
        let mut d = FileDesc::new(FdKind::Pipe(self.tube.clone(), false));
        d.flags = 1; // O_WRONLY
        for n in numeros { pose(p, *n, d.clone()); }
    }
    /// `None` : le programme ecrivait encore quand la place a manque.
    pub fn prend(&self) -> Option<Vec<u8>> {
        let mut etat = self.tube.lock();
        let plein = etat.recueil_plein();
        let octets = core::mem::take(&mut etat.buffer);
        (!plein).then_some(octets)
    }
}

/// Etat d'un `eventfd`.
///
/// Ce n'est pas un tube : `read` renvoie la valeur du compteur **et le remet a
/// zero** (ou le decremente de 1 en mode semaphore), `write` ajoute au
/// compteur. Une boucle d'evenements s'en sert pour se reveiller elle-meme
/// depuis un autre thread ; la traiter comme un flux d'octets ferait accumuler
/// des reveils au lieu de les fusionner.
pub struct EventFdState {
    pub counter: u64,
    pub semaphore: bool,
}

/// Etat d'un `timerfd`.
pub struct TimerFdState {
    /// Tick de la prochaine echeance (0 = desarme).
    pub deadline: u64,
    /// Periode en ticks (0 = one-shot).
    pub interval: u64,
    /// Expirations non encore lues.
    pub expirations: u64,
}

impl FdKind {
    /// Quelqu'un peut-il attendre que cet objet devienne pret ? Fermer un
    /// fichier ne change l'etat d'aucune attente : un WebWorker en ferme neuf
    /// cents en demarrant, et reveillait tout le systeme a chaque fois.
    pub fn a_une_disponibilite(&self) -> bool {
        !matches!(self, FdKind::File(_) | FdKind::Dir(_) | FdKind::DossierMonte(_) | FdKind::Instantane(_)
            | FdKind::Null | FdKind::Zero | FdKind::Random)
    }

    /// Une extremite de plus existe sur cet objet.
    fn retain(&self) {
        match self {
            FdKind::Pipe(state, readable) => {
                let mut state = state.lock();
                if *readable { state.readers += 1 } else { state.writers += 1 }
            }
            // Le nœud d'un fichier compte ses descripteurs : c'est la moitie du
            // critere qui autorise a evincer ses pages partagees.
            FdKind::File(node) => crate::kernel::partage::ouvre(*node),
            FdKind::Pty(p, c) => p.lock().ouvre(*c),
            // Une extremite de socketpair lit son inbox et ecrit son outbox.
            // `dup`, `fork` et `SCM_RIGHTS` dupliquent donc ces deux capacites :
            // les compter ici garantit que l'EOF n'arrive qu'apres la fermeture
            // du dernier descripteur capable d'ecrire dans le canal.
            FdKind::SocketPair(inbox, outbox) => {
                inbox.lock().lecteurs += 1;
                let mut canal = outbox.lock();
                canal.ecrivains += 1;
                canal.octets.rouvre();
            }
            _ => {}
        }
    }

    /// Une extremite de moins.
    fn release(&self) {
        match self {
            FdKind::Pipe(state, readable) => {
                let mut state = state.lock();
                let compteur = if *readable { &mut state.readers } else { &mut state.writers };
                *compteur = compteur.saturating_sub(1);
            }
            FdKind::File(node) => crate::kernel::partage::ferme(*node),
            FdKind::Pty(p, c) => p.lock().ferme(*c),
            FdKind::SocketPair(inbox, outbox) => {
                {
                    let mut canal = inbox.lock();
                    canal.lecteurs = canal.lecteurs.saturating_sub(1);
                }
                let mut canal = outbox.lock();
                canal.ecrivains = canal.ecrivains.saturating_sub(1);
                if canal.ecrivains == 0 {
                    canal.octets.marque_eof();
                }
            }
            _ => {}
        }
    }
}

/// Un descripteur ouvert.
///
/// ## Descripteur contre objet
///
/// `FileDesc` est **un descripteur** : le dupliquer (`dup`, `fork`) cree une
/// extremite de plus, le detruire en retire une. C'est pourquoi `Clone` et
/// `Drop` sont ecrits a la main plutot que derives — ce sont les deux seuls
/// endroits ou le comptage doit se faire, et les ecrire ici les rend
/// impossibles a oublier, quel que soit le chemin qui duplique la table.
///
/// [`FdKind`] est **l'objet** designe. Le cloner ne cree pas d'extremite : les
/// appels systeme en prennent une copie a chaque passage, pour ne pas garder un
/// emprunt de la table pendant leur travail. Ces copies-la ne comptent pas.
/// Un sens d'une paire de sockets : les octets en transit, et les descripteurs.
///
/// Un socket local ne transporte pas que des donnees : `SCM_RIGHTS` lui fait
/// aussi passer des **descripteurs de fichier** d'un processus a l'autre. C'est
/// ce dont vit l'architecture multi-processus d'un moteur web — celui qui met
/// en page ouvre un tampon partage et en confie le descripteur a celui qui
/// compose, sans jamais recopier les pixels.
///
/// Chaque descripteur reste attache aux octets de son `sendmsg` : voir
/// [`Canal::retire`].
///
/// `Vec::is_empty()` n'est pas suffisant pour un flux : un canal sans octet
/// mais dont le dernier ecrivain vient de fermer est **lisible**, parce qu'un
/// `read` doit rendre 0 immediatement. `OctetsCanal` conserve l'API de `Vec`
/// pour les producteurs/consommateurs existants, tout en faisant de
/// `is_empty()` la question utile a leurs boucles d'attente : « cette lecture
/// devrait-elle encore bloquer ? ».
#[derive(Default)]
pub struct OctetsCanal {
    buffer: Vec<u8>,
    eof: bool,
}

impl OctetsCanal {
    /// `true` uniquement lorsqu'il n'y a ni donnees ni EOF a consommer.
    ///
    /// A EOF, `len()` reste 0 ; les chemins de lecture existants sortent donc
    /// de leur attente puis rendent naturellement 0 sans octet sentinelle.
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty() && !self.eof
    }

    fn marque_eof(&mut self) {
        self.eof = true;
    }

    fn rouvre(&mut self) {
        self.eof = false;
    }
}

impl Deref for OctetsCanal {
    type Target = Vec<u8>;

    fn deref(&self) -> &Self::Target {
        &self.buffer
    }
}

impl DerefMut for OctetsCanal {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.buffer
    }
}

/// Les descripteurs d'un `sendmsg`, et ou commencent et finissent ses octets
/// dans le tampon du canal.
struct LotDroits {
    debut: usize,
    fin: usize,
    descripteurs: Vec<FileDesc>,
}

#[derive(Default)]
pub struct Canal {
    /// Dans un flux IPv4 local, ports source et destination du canal.
    pub ports_boucle: Option<(u16, u16)>,
    /// Qui ecrit ici : pid, uid, gid releves a la connexion (`SO_PEERCRED`).
    pub auteur: Option<(u32, u32, u32)>,
    pub octets: OctetsCanal,
    /// Un lot par `sendmsg`, attache aux octets de SON envoi (BOUCHAUD_DROITS_PAR_MESSAGE_V1).
    droits: alloc::collections::VecDeque<LotDroits>,
    /// Descripteurs qui lisent dans ce canal.
    ///
    /// Un canal est unidirectionnel : une extremite y ecrit, l'autre y lit. Ce
    /// compteur repond a la question de l'ecrivain — « ce que j'ecris sera-t-il
    /// lu par quelqu'un ? ». A zero, l'ecriture rend `EPIPE`.
    pub lecteurs: usize,
    /// Descripteurs qui peuvent encore ecrire dans ce canal.
    ///
    /// Le lecteur en a besoin pour distinguer un canal momentanement vide d'un
    /// flux termine. Ce compteur suit exactement les `FileDesc`, y compris les
    /// duplications par `dup`/`fork` et les transferts `SCM_RIGHTS`.
    pub ecrivains: usize,
    // BOUCHAUD_GUI_EVENT_DRIVEN_V1
    /// Une ecriture dans ce canal doit reveiller le compositeur.
    ///
    /// Pose uniquement sur le canal client -> gestionnaire de fenetres. Sans ce
    /// drapeau il faudrait signaler a CHAQUE ecriture de descripteur -- tubes,
    /// sockets reseau, journaux -- et le compositeur se reveillerait pour du
    /// trafic qui ne le concerne pas. Un reveil inutile coute une composition
    /// complete ; le drapeau coute un booleen.
    pub reveille_compositeur: bool,
    /// BOUCHAUD_BUREAU_RING3_2A : une ecriture dans ce canal publie aussi
    /// l'activite NATIVE -- le compositeur ring 3 attend sur un waitset, pas
    /// sur l'interface du bureau noyau. Pose sur le seul canal client ->
    /// compositeur d'un client confie a `composited`.
    pub reveille_natif: bool,
}

impl Canal {
    /// Publie un envoi : ses octets et ses descripteurs, d'un seul geste.
    pub fn depose(&mut self, octets: &[u8], descripteurs: Vec<FileDesc>) {
        let debut = self.octets.len();
        self.octets.extend_from_slice(octets);
        if !descripteurs.is_empty() {
            self.droits.push_back(LotDroits { debut, fin: self.octets.len(), descripteurs });
        }
    }

    /// Retire au plus `max` octets, comme un flux `AF_UNIX` de Linux : la
    /// lecture ne depasse jamais la fin d'un envoi qui porte des descripteurs,
    /// et les rend avec le premier de ses octets. Deux envois d'un descripteur
    /// chacun se lisent donc en deux fois ; Wine en depend.
    ///
    /// L'appelant ferme hors verrou ce qu'il n'installe pas.
    #[must_use = "les descripteurs retires se ferment hors du verrou du canal (ferme_hors_verrou)"]
    pub fn retire(&mut self, max: usize) -> (Vec<u8>, Vec<FileDesc>) {
        let mut taille = max.min(self.octets.len());
        let mut recus = Vec::new();
        if let Some(lot) = self.droits.front() {
            taille = taille.min(lot.fin);
            if taille > lot.debut {
                recus = self.droits.pop_front().map(|l| l.descripteurs).unwrap_or_default();
            }
        }
        for lot in self.droits.iter_mut() {
            lot.debut -= taille;
            lot.fin -= taille;
        }
        (self.octets.drain(..taille).collect(), recus)
    }
}

/// Capacite d'un canal ou d'un tube, en octets.
///
/// Sans plafond, un ecrivain plus rapide que son lecteur fait grossir le tampon
/// jusqu'a epuiser la memoire — et `poll` ne peut jamais dire « attends ». La
/// valeur est celle de Linux, et elle n'est pas arbitraire : trop basse, elle
/// multiplie les reveils ; trop haute, elle laisse la contre-pression arriver
/// bien apres que le producteur ait pris trop d'avance.
pub const CAPACITE_CANAL: usize = 64 * 1024;

/// Taille jusqu'a laquelle une ecriture dans un tube ou un canal est ATOMIQUE
/// (POSIX `PIPE_BUF`, valeur de Linux) : ses octets ne sont jamais coupes ni
/// melanges a ceux d'un autre ecrivain. BOUCHAUD_TUBE_ATOMIQUE_V1.
pub const PIPE_BUF: usize = 4096;

/// Ecrit `data` dans un tampon de canal de `place` octets libres, avec la
/// regle d'atomicite : jusqu'a [`PIPE_BUF`] octets, tout ou rien (`0` = rien
/// d'ecrit, attendre) ; au-dela, autant que la place le permet. Pure : rend
/// le nombre d'octets a ecrire.
pub fn octets_admis(place: usize, longueur: usize) -> usize {
    if longueur <= PIPE_BUF {
        if place >= longueur { longueur } else { 0 }
    } else {
        place.min(longueur)
    }
}

/// Queue de changement de readiness des objets FD.
///
/// La generation ferme le lost-wakeup entre le scan final de `poll` et le
/// parking. Une queue globale peut produire des reveils parasites entre objets,
/// mais elle supprime le polling periodique et constitue un contrat extensible:
/// tout producteur appelle `notify_readiness` apres avoir publie son etat.
static READINESS: WaitQueue = WaitQueue::new();

/// Cle de la file de disponibilite : un fil dont `wait_queue_key` vaut
/// cette cle dort dans `poll`/`select`/`epoll_wait` (meme calcul que
/// `WaitQueue::key`). BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V1.
pub fn readiness_cle() -> usize {
    &READINESS as *const WaitQueue as usize
}

pub fn readiness_ticket() -> WaitTicket {
    READINESS.ticket()
}

pub fn wait_readiness(ticket: WaitTicket, deadline_ns: Option<u64>) {
    match deadline_ns {
        Some(deadline) => { READINESS.wait_until(ticket, deadline); }
        None => READINESS.wait(ticket),
    }
}

pub fn notify_readiness() {
    NOTIFS_GLOBALES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    // Tous les abonnes : un evenement sans objet nomme (fermeture, signal,
    // entree) peut concerner n'importe qui -- comme avant ce mecanisme.
    reveille_abonnes(|_| true);
    READINESS.wake_all();
}

// --- BOUCHAUD_REVEIL_CIBLE_V1 ------------------------------------------------
//
// LE REVEIL COLLECTIF.
//
// Toute ecriture dans un tube, un canal de `socketpair` ou un `eventfd`
// appelait `notify_readiness()`, qui reveille TOUTES les attentes `poll`,
// `select` et `epoll_wait` du systeme. Ladybird en tient des dizaines (une
// boucle d'evenements par fil) et echange des milliers de messages IPC par
// seconde : chaque message reveillait chaque boucle, qui relisait tous ses
// descripteurs pour se rendormir. Session WHPX du 19/11 : `bo-navigateur`
// 15 s de temps noyau pour 0,3 s utilisateur ; en SMP2, 7 151 IPI/s et un
// temps noyau multiplie par quatre.
//
// Une attente s'ABONNE aux objets qu'elle surveille (adresse de l'etat
// partage : tube, canal, eventfd) et dort sur SA file. Un producteur
// `notifie_cle(objet)` ne reveille que les abonnes de cet objet. Ce qui
// n'a pas d'objet nommable s'abonne a `CLE_TOUT` et reste reveille par
// tout, comme avant. `notify_readiness()` reveille toujours tout le monde.
//
// Course producteur/attente : l'abonnement est inscrit AVANT le ticket et
// AVANT le balayage. Un producteur qui modifie l'etat puis collecte les
// abonnes sous le verrou du registre voit l'abonne (reveil) ; s'il collecte
// avant l'inscription, le balayage qui suit l'inscription voit l'etat.

/// Abonnement universel : reveille par toute notification.
pub const CLE_TOUT: usize = 0;

struct Abonne {
    cle: usize,
    file: Arc<WaitQueue>,
    /// La tache abonnee : une tache tuee pendant son attente meurt au
    /// parking SANS derouler sa pile (`meurt_au_parking`), donc sans
    /// `Drop` ; `desinscrit_tache` retire alors ses abonnements.
    tid: u32,
    /// Son emplacement au registre : elle seule dort sur `file`.
    emplacement: usize,
}

static ABONNES: SpinLock<Vec<Abonne>> = SpinLock::new(Vec::new());

static NOTIFS_GLOBALES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static NOTIFS_CIBLEES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static FILES_REVEILLEES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static ATTENTES_ABONNEES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static REVEILS_A_VIDE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Reveille les abonnes retenus par `concerne`, une fois chacun.
///
/// BOUCHAUD_REVEIL_LINEAIRE_V1 : chaque file etait comparee a toutes les
/// precedentes, puis cherchee dans toute la table des taches. Releve du
/// Trigkey, 25/12 : 75 % du temps de neuf WebWorkers passait ici. Les entrees
/// d'un abonnement se suivent (poussees ensemble, `retain` garde l'ordre) : le
/// voisin suffit ; et l'emplacement du seul dormeur est connu.
fn reveille_abonnes(concerne: impl Fn(&Abonne) -> bool) {
    let mut files: Vec<(Arc<WaitQueue>, usize)> = Vec::new();
    for a in ABONNES.lock().iter().filter(|a| concerne(a)) {
        if !files.last().is_some_and(|(f, _)| Arc::ptr_eq(f, &a.file)) {
            files.push((Arc::clone(&a.file), a.emplacement));
        }
    }
    FILES_REVEILLEES.fetch_add(files.len() as u64, core::sync::atomic::Ordering::Relaxed);
    for (file, emplacement) in &files {
        file.reveille_dormeur(*emplacement);
    }
}

/// L'etat de `cle` (adresse d'un etat partage) a change : reveiller ses
/// abonnes, les abonnes universels, et les attentes historiques de la file
/// globale (lectures et ecritures bloquantes, qui n'y sont pas encore).
pub fn notifie_cle(cle: usize) {
    NOTIFS_CIBLEES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    note_activite(cle);
    reveille_abonnes(|a| a.cle == cle || a.cle == CLE_TOUT);
    READINESS.wake_all();
}

/// Activite de chaque objet, par cle hachee (BOUCHAUD_EPOLL_FRONT_V1) : une
/// ecriture entre deux `epoll_wait` doit donner un front, meme si l'objet
/// etait deja pret. Deux objets dans la meme case : un front de trop, que
/// EPOLLET autorise ; jamais un front perdu.
static GENERATIONS: [core::sync::atomic::AtomicU64; 1024] = [const { core::sync::atomic::AtomicU64::new(0) }; 1024];

fn case_generation(cle: usize) -> usize {
    ((cle >> 4) ^ (cle >> 14)) % GENERATIONS.len()
}

/// Une activite de `cle` qui ne reveille personne.
pub fn note_activite(cle: usize) {
    GENERATIONS[case_generation(cle)].fetch_add(1, core::sync::atomic::Ordering::Release);
}

/// Compteur d'activite de `cle` ; `CLE_TOUT` : toute notification globale.
pub fn generation(cle: usize) -> u64 {
    use core::sync::atomic::Ordering;
    if cle == CLE_TOUT {
        NOTIFS_GLOBALES.load(Ordering::Acquire)
    } else {
        GENERATIONS[case_generation(cle)].load(Ordering::Acquire)
    }
}

/// La DESCRIPTION OUVERTE derriere un descripteur, sans la garder en vie :
/// commune a `dup` et `fork`, conservee quand `connect` change l'objet. Le
/// `Weak` retient l'adresse, qui ne peut donc pas resservir a une autre.
#[derive(Clone)]
pub struct Identite(alloc::sync::Weak<core::sync::atomic::AtomicUsize>);

impl PartialEq for Identite {
    fn eq(&self, autre: &Self) -> bool {
        self.0.ptr_eq(&autre.0)
    }
}

/// La cle d'un etat partage : son adresse, stable tant que l'`Arc` vit.
pub fn cle_de<T>(etat: &Arc<T>) -> usize {
    Arc::as_ptr(etat) as *const u8 as usize
}

/// Une attente abonnee. Desinscrite a sa destruction, quel que soit le
/// chemin de sortie (retour, EINTR, EFAULT).
pub struct Abonnement {
    file: Arc<WaitQueue>,
}

impl Abonnement {
    /// `cles` vide : abonnement universel (`CLE_TOUT`).
    pub fn new(mut cles: Vec<usize>) -> Self {
        cles.sort_unstable();
        cles.dedup();
        if cles.is_empty() {
            cles.push(CLE_TOUT);
        }
        let file = Arc::new(WaitQueue::new());
        let (tid, emplacement) = crate::kernel::task::try_current()
            .map_or((0, usize::MAX), |t| (t.tid, t.emplacement.load(core::sync::atomic::Ordering::Acquire)));
        {
            let mut abonnes = ABONNES.lock();
            for cle in cles {
                abonnes.push(Abonne { cle, file: Arc::clone(&file), tid, emplacement });
            }
        }
        Self { file }
    }

    pub fn ticket(&self) -> WaitTicket {
        self.file.ticket()
    }

    pub fn attends(&self, ticket: WaitTicket, deadline_ns: Option<u64>) {
        ATTENTES_ABONNEES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        match deadline_ns {
            Some(deadline) => { self.file.wait_until(ticket, deadline); }
            None => self.file.wait(ticket),
        }
    }

    /// Un reveil n'a rien rendu pret : compte pour la mesure.
    pub fn reveil_a_vide() {
        REVEILS_A_VIDE.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }
}

/// Une tache meurt pendant son attente (`meurt_au_parking`, qui ne revient
/// pas) : ses abonnements partent avec elle. Sans cela, chaque tache tuee en
/// `poll` laissait des entrees que chaque notification parcourait ensuite.
pub fn desinscrit_tache(tid: u32) {
    if tid != 0 {
        ABONNES.lock().retain(|a| a.tid != tid);
    }
}

impl Drop for Abonnement {
    fn drop(&mut self) {
        ABONNES.lock().retain(|a| !Arc::ptr_eq(&a.file, &self.file));
    }
}

/// `[DISPO]` : notifications (globales, ciblees), files reveillees, attentes
/// et reveils A VIDE (une attente reveillee sans rien de pret, avant son
/// echeance). Le rapport reveils_a_vide / attentes est le cout du reveil
/// collectif.
pub fn log_dispo() {
    use core::sync::atomic::Ordering::Relaxed;
    crate::serial_println!(
        "[DISPO] notifs_globales={} notifs_ciblees={} files_reveillees={} attentes={} reveils_a_vide={} abonnes={}",
        NOTIFS_GLOBALES.load(Relaxed), NOTIFS_CIBLEES.load(Relaxed), FILES_REVEILLEES.load(Relaxed),
        ATTENTES_ABONNEES.load(Relaxed), REVEILS_A_VIDE.load(Relaxed), ABONNES.lock().len(),
    );
}

/// Ferme des descripteurs retires d'une table, puis reveille les attentes de
/// disponibilite (BOUCHAUD_EOF_HORS_CLOSE_V1).
///
/// `FdKind::release` decremente les extremites d'un tube ou d'un canal sans
/// reveiller personne : un lecteur bloque sur un tube vide n'apprend la fin de
/// fichier (ni un ecrivain bloque EPIPE) que par `notify_readiness`. `close()`
/// l'appelait ; `execve` (FD_CLOEXEC, le motif de `posix_spawn`), `dup2` /
/// `dup3` sur un numero ouvert et la mort d'un orphelin (aucun SIGCHLD) ne le
/// faisaient pas. Le lecteur attendait la mort de l'ecrivain ou un evenement
/// sans rapport -- eof-fermeture-probe, TCG SMP4 : 12 cas sur 18, fin de
/// fichier a 3,2 s (mort du fils) ou 5 s (alarme) au lieu de 0,15 s.
///
/// Jamais sous le verrou de la table (rang `FdTable`) : le reveil prend la
/// table des taches, de rang inferieur.
pub fn ferme_hors_verrou(fermes: impl IntoIterator<Item = FileDesc>) {
    let mut change = false;
    for desc in fermes {
        change |= desc.kind.a_une_disponibilite();
        drop(desc);
    }
    if change {
        notify_readiness();
    }
}

impl Canal {
    /// Un canal neuf a exactement un lecteur et un ecrivain : les deux
    /// extremites creees ensemble par `socketpair()`.
    pub fn neuf() -> Arc<SpinLock<Canal>> {
        Arc::new(SpinLock::new(Canal {
            lecteurs: 1,
            ecrivains: 1,
            ..Canal::default()
        }))
    }

    /// Place restante avant saturation.
    pub fn place(&self) -> usize {
        CAPACITE_CANAL.saturating_sub(self.octets.len())
    }
}

pub struct FileDesc {
    pub kind: FdKind,
    /// Position de lecture/ecriture, PARTAGEE par `dup` et `fork` (POSIX) :
    /// sans cela `(a; b) > f` et `cmd > f 2>&1` s'ecrasent l'un l'autre.
    position: Arc<core::sync::atomic::AtomicUsize>,
    /// Drapeaux d'ouverture (`O_*`).
    pub flags: u32,
    /// Descripteur ferme automatiquement par `execve` (FD_CLOEXEC).
    pub cloexec: bool,
}

impl FileDesc {
    pub fn identite(&self) -> Identite {
        Identite(Arc::downgrade(&self.position))
    }

    /// `connect` local remplace l'objet, pas la description ouverte : une
    /// inscription epoll faite AVANT le `connect` vaut toujours.
    pub fn prolonge(&mut self, ancienne: &FileDesc) {
        self.position = ancienne.position.clone();
    }

    pub fn new(kind: FdKind) -> Self {
        // Les objets qui comptent leurs extremites le font des leur creation :
        // `PipeState::new` part a 1/1, `Canal::neuf` a un lecteur et un
        // ecrivain. Un nœud de fichier n'a pas de constructeur a lui — c'est
        // donc ici qu'il prend sa premiere reference, et `clone`/`drop`
        // s'occupent des suivantes.
        if let FdKind::File(node) = kind {
            crate::kernel::partage::ouvre(node);
        }
        if let FdKind::Pty(p, c) = &kind {
            p.lock().ouvre(*c);
        }
        FileDesc { kind, position: Arc::default(), flags: 0, cloexec: false }
    }

    pub fn position(&self) -> usize {
        self.position.load(core::sync::atomic::Ordering::Acquire)
    }

    pub fn place_position(&self, position: usize) {
        self.position.store(position, core::sync::atomic::Ordering::Release);
    }

    /// La position elle-meme, pour la lire et l'avancer sous le verrou du
    /// systeme de fichiers sans reprendre celui de la table.
    pub fn position_partagee(&self) -> Arc<core::sync::atomic::AtomicUsize> {
        self.position.clone()
    }

    /// Descripteur d'un fichier destine a une projection partagee inscriptible.
    ///
    /// Le droit du nœud et le mode porte par le descripteur sont deux choses
    /// distinctes. Une projection partagee en ecriture exige les deux ; ce
    /// constructeur rend impossible l'oubli du second sur les surfaces et les
    /// tampons anonymes crees par Bouchaud. La prise de reference peut
    /// attendre une eviction. Construire le descripteur hors du verrou FdTable.
    pub fn fichier_partage_inscriptible(node: usize) -> Self {
        let mut desc = Self::new(FdKind::File(node));
        desc.flags = ACCES_LECTURE_ECRITURE;
        desc
    }
}

impl Clone for FileDesc {
    fn clone(&self) -> Self {
        self.kind.retain();
        FileDesc {
            kind: self.kind.clone(),
            position: self.position.clone(),
            flags: self.flags,
            cloexec: self.cloexec,
        }
    }
}

impl Drop for FileDesc {
    fn drop(&mut self) {
        self.kind.release();
    }
}

/// Descripteurs par processus. Un numero choisi par un programme (`dup2`) fait
/// grandir la table d'autant : sans borne, un seul appel epuisait le tas du
/// noyau et arretait la machine.
pub const LIMITE_FD: usize = 65_536;

/// Table de descripteurs d'un processus.
///
/// `Clone` est ce dont `fork` a besoin : les descripteurs sont dupliques mais
/// les objets sous-jacents (tubes, sockets, `eventfd`) restent partages via
/// leur `Arc`. C'est le comportement POSIX, et ce sur quoi repose le chainage
/// `cmd1 | cmd2`.
#[derive(Clone)]
pub struct FdTable {
    entries: Vec<Option<FileDesc>>,
    /// `RLIMIT_NOFILE` : aucun numero n'atteint `limite`, que le programme peut
    /// relever jusqu'a `plafond`. Herite par `fork`, garde par `execve`.
    limite: usize,
    plafond: usize,
}

const DESCRIPTEURS: usize = 1024;

impl FdTable {
    /// Table neuve avec 0/1/2 relies a la console, comme apres un `fork` d'init.
    pub fn new() -> Self {
        let mut entries = Vec::new();
        for _ in 0..3 {
            entries.push(Some(FileDesc::new(FdKind::Console)));
        }
        FdTable { entries, limite: DESCRIPTEURS, plafond: LIMITE_FD }
    }

    /// `RLIMIT_NOFILE` : (limite, plafond).
    pub fn limites(&self) -> (usize, usize) {
        (self.limite, self.plafond)
    }

    /// Faux : ce serait relever le plafond. Ce qui est deja ouvert le reste.
    pub fn change_limites(&mut self, limite: usize, plafond: usize) -> bool {
        if plafond > self.plafond {
            return false;
        }
        (self.limite, self.plafond) = (limite, plafond);
        true
    }

    /// Aucun numero libre.
    pub fn plein(&self) -> bool {
        self.entries.len() >= self.limite && self.entries[..self.limite].iter().all(Option::is_some)
    }

    /// Installe un descripteur au premier emplacement libre >= `min`. Table
    /// pleine : il est rendu, a fermer par [`ferme_hors_verrou`].
    pub fn insert_at_least(&mut self, desc: FileDesc, min: usize) -> Result<i32, FileDesc> {
        if min >= self.limite {
            return Err(desc);
        }
        while self.entries.len() < min {
            self.entries.push(None);
        }
        for (index, slot) in self.entries.iter_mut().enumerate().take(self.limite).skip(min) {
            if slot.is_none() {
                *slot = Some(desc);
                return Ok(index as i32);
            }
        }
        if self.entries.len() >= self.limite {
            return Err(desc);
        }
        self.entries.push(Some(desc));
        Ok((self.entries.len() - 1) as i32)
    }

    /// Installe un descripteur au premier emplacement libre.
    pub fn insert(&mut self, desc: FileDesc) -> Result<i32, FileDesc> {
        self.insert_at_least(desc, 0)
    }

    /// Force un descripteur a un numero precis (`dup2`) et rend celui qu'il
    /// remplace, a fermer par [`ferme_hors_verrou`].
    #[must_use = "l'ancien descripteur se ferme hors du verrou de la table (ferme_hors_verrou)"]
    pub fn set(&mut self, fd: usize, desc: FileDesc) -> Option<FileDesc> {
        while self.entries.len() <= fd {
            self.entries.push(None);
        }
        self.entries[fd].replace(desc)
    }

    /// Descripteur en lecture seule.
    pub fn get(&self, fd: i32) -> Option<&FileDesc> {
        if fd < 0 {
            return None;
        }
        self.entries.get(fd as usize).and_then(|slot| slot.as_ref())
    }

    /// Descripteurs ouverts, dans l'ordre des numeros.
    ///
    /// Necessaire aux sous-systemes qui doivent repartir une ressource
    /// **partagee** entre plusieurs descripteurs : une seule carte reseau
    /// alimente tous les sockets UDP du processus, et le datagramme sorti de
    /// l'anneau pour l'un peut appartenir a l'autre.
    pub fn iter(&self) -> impl Iterator<Item = &FileDesc> {
        self.entries.iter().filter_map(|slot| slot.as_ref())
    }

    /// Descripteur modifiable (avancee de l'offset, drapeaux).
    pub fn get_mut(&mut self, fd: i32) -> Option<&mut FileDesc> {
        if fd < 0 {
            return None;
        }
        self.entries.get_mut(fd as usize).and_then(|slot| slot.as_mut())
    }

    /// Ferme un descripteur. `false` s'il n'etait pas ouvert.
    pub fn close(&mut self, fd: i32) -> bool {
        if fd < 0 {
            return false;
        }
        match self.entries.get_mut(fd as usize) {
            Some(slot) if slot.is_some() => {
                *slot = None;
                true
            }
            _ => false,
        }
    }

    /// Numeros ouverts dans `[premier, dernier]`.
    pub fn numeros(&self, premier: u32, dernier: u32) -> Vec<i32> {
        self.entries.iter().enumerate().skip(premier as usize)
            .take_while(|(fd, _)| *fd <= dernier as usize)
            .filter(|(_, slot)| slot.is_some())
            .map(|(fd, _)| fd as i32)
            .collect()
    }

    /// Nombre de descripteurs ouverts.
    pub fn open_count(&self) -> usize {
        self.entries.iter().filter(|slot| slot.is_some()).count()
    }

    /// Retire un descripteur, a fermer par [`ferme_hors_verrou`].
    #[must_use = "le descripteur retire se ferme hors du verrou de la table (ferme_hors_verrou)"]
    pub fn retire(&mut self, fd: i32) -> Option<FileDesc> {
        self.entries.get_mut(usize::try_from(fd).ok()?)?.take()
    }

    /// Retire TOUS les descripteurs, pour qu'ils soient fermes par
    /// l'appelant -- hors du verrou de la table ([`ferme_hors_verrou`]) : la
    /// fermeture d'un tube reveille ses lecteurs, et ne doit rien faire sous
    /// ce verrou.
    ///
    /// BOUCHAUD_DESCRIPTEURS_A_LA_MORT_V1 : appele a la mort du processus.
    pub fn prend_tout(&mut self) -> Vec<Option<FileDesc>> {
        core::mem::take(&mut self.entries)
    }

    /// Retire les descripteurs marques `FD_CLOEXEC` (appele par `execve`),
    /// a fermer par [`ferme_hors_verrou`].
    #[must_use = "les descripteurs retires se ferment hors du verrou de la table (ferme_hors_verrou)"]
    pub fn close_on_exec(&mut self) -> Vec<FileDesc> {
        let mut retires = Vec::new();
        for slot in self.entries.iter_mut() {
            if slot.as_ref().map_or(false, |desc| desc.cloexec) {
                retires.extend(slot.take());
            }
        }
        retires
    }
}

/// Resout un chemin de peripherique en descripteur, ou `None` si ce n'en est
/// pas un (le chemin sera alors cherche dans le RAMFS).
pub fn device_for_path(path: &str) -> Option<FdKind> {
    // BOUCHAUD_VFS_MONTAGES_V1 : `/dev` et `/proc` sont des systemes montes,
    // resolus par la table de montages ; `None` : le RAMFS sert le chemin.
    //
    // BOUCHAUD_VFS_CHEMIN_CANONIQUE_V1 : la table compare des chemins
    // canoniques (`"/proc/./12"`, `"/dev//null"`). La barre finale, que la
    // normalisation retire, est rendue : `Table::ouvre` exige alors un
    // repertoire, sans ouvrir le fichier.
    let canonique;
    let path = if path.starts_with('/') && !crate::fs::vfs::deja_canonique(path) {
        let mut c = crate::kernel::security::path::normalize_absolute(path);
        if path.ends_with('/') && c.len() > 1 { c.push('/'); }
        canonique = c;
        canonique.as_str()
    } else {
        path
    };
    let (ouverture, _vnode) = montages().ouvre(path)?;
    Some(match ouverture {
        crate::fs::vfs::Ouverture::Objet(kind) => kind,
        crate::fs::vfs::Ouverture::Contenu(octets) => FdKind::Instantane(Arc::new(octets)),
        crate::fs::vfs::Ouverture::Dossier(_) => {
            // BOUCHAUD_VFS_DOSSIERS_MONTES_V1 : un repertoire que le RAMFS
            // possede aussi (`/proc`, `/dev`) reste SON noeud : `getdents`
            // y ajoute les entrees du systeme monte (union).
            if crate::fs::ramfs::fs().resolve(path, 0).is_some() {
                return None;
            }
            let entrees = montages().liste(path)?;
            FdKind::DossierMonte(Arc::new(
                entrees.into_iter().map(|(inode, e)| (inode, e.nom, e.dossier)).collect(),
            ))
        }
    })
}

/// La table des montages, initialisee au premier usage : `devfs` sur `/dev`,
/// `procfs` sur `/proc`.
pub fn montages() -> &'static crate::fs::vfs::Table<FdKind> {
    use core::sync::atomic::{AtomicBool, Ordering};
    use crate::kernel::sync::SpinLockIrq;

    static TABLE: crate::fs::vfs::Table<FdKind> = crate::fs::vfs::Table::vide();
    static MONTEE: AtomicBool = AtomicBool::new(false);
    static INITIALISATION: SpinLockIrq<()> = SpinLockIrq::new(());
    if !MONTEE.load(Ordering::Acquire) {
        let _initialisation = INITIALISATION.lock();
        if !MONTEE.load(Ordering::Relaxed) {
            TABLE.monte("/dev", &DEVFS);
            TABLE.monte("/proc", &PROCFS);
            // Les lecteurs concurrents ne doivent pas tomber sur le /proc
            // statique du RAMFS avant la publication des deux montages.
            MONTEE.store(true, Ordering::Release);
        }
    }
    &TABLE
}

struct DevFs;
static DEVFS: DevFs = DevFs;

impl crate::fs::vfs::SystemeFichiers<FdKind> for DevFs {
    fn nom(&self) -> &'static str { "devfs" }
    fn ouvre(&self, relatif: &str) -> Option<crate::fs::vfs::Ouverture<FdKind>> {
        let kind = match relatif {
            "null" => FdKind::Null,
            "zero" => FdKind::Zero,
            "dri/renderD128" if crate::drivers::amd::clients::ouvert() => {
                FdKind::GpuAmd(Arc::new(crate::drivers::amd::clients::Client::neuf()))
            }
            "dri/renderD128" => {
                crate::drivers::virtio_gpu::capset_render_id()?;
                FdKind::GpuRender(Arc::new(()))
            }
            "random" | "urandom" => FdKind::Random,
            "tty" | "console" | "stdin" | "stdout" | "stderr" => FdKind::Console,
            // Les consoles virtuelles sont ouvertes par le plugin linuxfb de Qt
            // pour basculer le terminal en mode graphique.
            "tty0" | "tty1" | "tty2" | "vc/0" => FdKind::VirtualTerminal,
            "fb0" | "fb" | "graphics/fb0" => FdKind::Framebuffer,
            "input/event0" => FdKind::InputKeyboard,
            "input/event1" => FdKind::InputMouse,
            // Sortie audio. `/dev/dsp` est le nom OSS, `/dev/audio` son alias
            // historique : les deux menent au meme pilote AC'97.
            "dsp" | "dsp0" | "audio" | "sound/dsp" => FdKind::Audio,
            _ => return None,
        };
        Some(crate::fs::vfs::Ouverture::Objet(kind))
    }

    /// BOUCHAUD_VFS_DOSSIERS_MONTES_V1 : exactement ce que `ouvre` sert --
    /// le noeud de rendu n'est liste que si la carte le fournit.
    fn liste(&self, relatif: &str) -> Option<Vec<crate::fs::vfs::Entree>> {
        use crate::fs::vfs::Entree;
        let gpu = crate::drivers::virtio_gpu::capset_render_id().is_some();
        Some(match relatif {
            "" => {
                let mut e: Vec<Entree> = [
                    "null", "zero", "random", "urandom", "tty", "console", "stdin", "stdout",
                    "stderr", "tty0", "tty1", "tty2", "fb0", "fb", "dsp", "dsp0", "audio",
                ].iter().map(|n| Entree::fichier(n)).collect();
                for d in ["input", "vc", "graphics", "sound", "fd"] {
                    e.push(Entree::dossier(d));
                }
                if gpu { e.push(Entree::dossier("dri")); }
                e
            }
            // BOUCHAUD_DESCRIPTEUR_PAR_CHEMIN_V1 : les descripteurs ouverts du
            // processus courant ; les ouvrir est servi par `openat`.
            "fd" => descripteurs_ouverts(),
            "input" => alloc::vec![Entree::fichier("event0"), Entree::fichier("event1")],
            "vc" => alloc::vec![Entree::fichier("0")],
            "graphics" => alloc::vec![Entree::fichier("fb0")],
            "sound" => alloc::vec![Entree::fichier("dsp")],
            "dri" if gpu => alloc::vec![Entree::fichier("renderD128")],
            _ => return None,
        })
    }
}

/// Les descripteurs ouverts du processus courant, un fichier par numero.
fn descripteurs_ouverts() -> Vec<crate::fs::vfs::Entree> {
    let numeros = crate::kernel::task::current_process().files.lock().numeros(0, u32::MAX);
    numeros.into_iter()
        .map(|n| crate::fs::vfs::Entree { nom: alloc::format!("{}", n), dossier: false })
        .collect()
}

struct ProcFs;
static PROCFS: ProcFs = ProcFs;

impl crate::fs::vfs::SystemeFichiers<FdKind> for ProcFs {
    fn nom(&self) -> &'static str { "proc" }
    fn ouvre(&self, relatif: &str) -> Option<crate::fs::vfs::Ouverture<FdKind>> {
        use crate::fs::vfs::Ouverture::Contenu;
        // BOUCHAUD_V13_PROC_STATS_DYNAMIQUES_OPEN
        // Ladybird epingle lit ces deux interfaces pour son ProcessManager.
        // Un fichier RAMFS ecrit au boot mentirait des la milliseconde suivante :
        // on fige donc un instantane AU MOMENT DE open(2), comme /proc/self/maps.
        // Le chemin complet : les contrats (Ladybird, sonde d'ordonnanceur)
        // designent ces fichiers par leur nom public.
        let chemin = alloc::format!("/proc/{}", relatif);
        let path = chemin.as_str();
        if path == crate::kernel::system_metrics::PROC_PATH {
            return Some(Contenu(crate::kernel::system_metrics::proc_snapshot()));
        }
        if path == crate::kernel::system_metrics::PROC_JSON {
            return Some(Contenu(crate::kernel::system_metrics::json()));
        }
        if path == "/proc/stat" {
            return Some(Contenu(proc_stat_global()));
        }
        if path == "/proc/self/stat" {
            let pid = crate::kernel::task::current_process().pid;
            return proc_stat_processus(pid).map(Contenu);
        }
        // BOUCHAUD_ATTRIBUTION_REVEIL_V1 : le pire reveil de sommeil du FIL
        // appelant depuis la lecture precedente, decompose, et le pire ecart
        // entre deux tics du PIT. L'ouverture RELEVE et REMET A ZERO.
        if path == "/proc/self/reveil" {
            return Some(Contenu(proc_reveil()));
        }
        // BOUCHAUD_PREUVE_HOTE_V1 : les comptes CUMULES du fil, relus apres
        // chaque reveil par la sonde (jamais remis a zero).
        if path == "/proc/self/fil" {
            return Some(Contenu(proc_fil()));
        }
        let octets = match relatif {
            // BOUCHAUD_OTA_ANNEAU3_V1 : l'etat d'autorite des mises a jour, pour
            // l'agent OTA en anneau 3 (lecture seule, regenere a chaque ouverture).
            "bouchaud/ota" => crate::kernel::update::ota::instantane(),
            "bouchaud/maj-applications" => crate::gui::maj_applications::liste(),
            "bouchaud/systeme" => crate::kernel::etat_systeme::texte(),
            "bouchaud/rapide" => crate::kernel::etat_systeme::rapide(),
            // BOUCHAUD_USB_INVENTAIRE_V1 : ports, appareils et cles USB.
            "bouchaud/usb" => crate::fs::cle_usb::releve(),
            "bouchaud/permissions" => crate::kernel::security::autorisations::releve(),
            "bouchaud/diagnostic" => crate::kernel::diagnostic::releve().into_bytes(),
            "bouchaud/services" => crate::gui::apps::releve::services(),
            "bouchaud/osi" => crate::net::releve_osi::texte(),
            "bouchaud/connexions" => crate::net::connexions::texte(),
            "bouchaud/pourquoi" => crate::kernel::pourquoi::releve(),
            // BOUCHAUD_TACHES_FENETRES_V1 : les fenetres ouvertes, publiees
            // par le gestionnaire de fenetres, pour le Gestionnaire de taches.
            // L'apparence du bureau, pour les applications (`composants.h`).
            "bouchaud/apparence" => crate::gui::atelier::reglages::publie(),
            "bouchaud/personnalisation" => crate::gui::atelier::reglages::personnalisation_publiee(),
            "bouchaud/fenetres" => crate::gui::fenetres_publiees::instantane(),
            "self/maps" | "self/smaps" => carte_memoire(),
            // BOUCHAUD_VFS_MONTAGES_V1 : servis VIVANTS. L'instantane RAMFS
            // ecrit au demarrage annoncait la memoire libre du boot.
            "meminfo" => proc_meminfo(),
            "uptime" => proc_uptime(),
            "mounts" | "self/mounts" => proc_mounts(),
            "bouchaud/memoire" => proc_memoire_bouchaud(),
            // BOUCHAUD_COUT_APPELS_V1 : le CPU noyau par appel systeme.
            "bouchaud/appels" => proc_appels(),
            // BOUCHAUD_JOURNAL_RING3_V1 : l'anneau de trace, tel qu'au moment
            // de l'ouverture, pour l'application Journal (anneau 3) ; reserve
            // a `DEBUG` (`security::filesystem::kernel_trace`). Et le total
            // ecrit depuis le demarrage : au-dela de la capacite de l'anneau,
            // sa premiere ligne est tronquee.
            "bouchaud/journal" => crate::drivers::serial::trace_snapshot(),
            "bouchaud/journal_octets" => alloc::format!(
                "{} {}\n", crate::drivers::serial::trace_total_bytes(),
                crate::drivers::serial::trace_capacite(),
            ).into_bytes(),
            "self/status" => proc_status(crate::kernel::task::current_process().pid)?,
            // La JVM n'annonce son executable (`ProcessHandle.info`) que si ce
            // fichier s'ouvre ; `ps` en tire ses lignes.
            _ if relatif.ends_with("/cmdline") =>
                processus_de(relatif.strip_suffix("/cmdline")?)?.metadata.lock().arguments.clone(),
            _ => {
                if let Some(pid) = proc_pid_stat_depuis_chemin(path) {
                    proc_stat_processus(pid)?
                } else if let Some(pid) = relatif.strip_suffix("/status").and_then(|p| p.parse::<u32>().ok()) {
                    proc_status(pid)?
                } else {
                    return None;
                }
            }
        };
        Some(Contenu(octets))
    }

    /// BOUCHAUD_VFS_DOSSIERS_MONTES_V1 : `ls /proc` montre les processus
    /// VIVANTS (un repertoire par pid, releve a l'ouverture) ; chaque
    /// repertoire liste ce que `ouvre` sait y servir.
    fn liste(&self, relatif: &str) -> Option<Vec<crate::fs::vfs::Entree>> {
        use crate::fs::vfs::Entree;
        const PAR_PID: [&str; 3] = ["stat", "status", "cmdline"];
        Some(match relatif {
            "" => {
                let mut e: Vec<Entree> = ["meminfo", "uptime", "mounts", "stat"]
                    .iter().map(|n| Entree::fichier(n)).collect();
                e.push(Entree::dossier("self"));
                e.push(Entree::dossier("bouchaud"));
                for process in crate::kernel::task::processes() {
                    e.push(Entree { nom: alloc::format!("{}", process.pid), dossier: true });
                }
                e
            }
            "self" => {
                let mut e: Vec<Entree> = ["stat", "status", "cmdline", "maps", "smaps", "mounts", "reveil", "fil"]
                    .iter().map(|n| Entree::fichier(n)).collect();
                e.push(Entree::dossier("fd"));
                e
            }
            "self/fd" => descripteurs_ouverts(),
            "bouchaud" => alloc::vec![
                Entree::fichier("memoire"), Entree::fichier("ota"), Entree::fichier("maj-applications"), Entree::fichier("appels"),
                Entree::fichier("journal"), Entree::fichier("journal_octets"),
                Entree::fichier("systeme"), Entree::fichier("rapide"), Entree::fichier("osi"), Entree::fichier("connexions"), Entree::fichier("fenetres"),
                Entree::fichier("metrics"), Entree::fichier("metrics.json"), Entree::fichier("apparence"), Entree::fichier("personnalisation"),
            ],
            pid if !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) => {
                let pid = pid.parse::<u32>().ok()?;
                crate::kernel::task::process_by_pid(pid)?;
                PAR_PID.iter().map(|n| Entree::fichier(n)).collect()
            }
            _ => return None,
        })
    }
}

/// Le processus que nomme `self` ou un pid dans `/proc`.
fn processus_de(nom: &str) -> Option<Arc<crate::kernel::task::Process>> {
    if nom == "self" {
        return Some(crate::kernel::task::current_process());
    }
    if nom.is_empty() || !nom.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    crate::kernel::task::process_by_pid(nom.parse().ok()?)
}

/// `/proc/self/{fd/<n>,cwd}/<reste>` devient `<dossier>/<reste>`. Le lien seul
/// n'est pas touche : `readlink` et `lstat` doivent le voir.
pub fn traverse_lien_proc(path: &str) -> Option<String> {
    let apres = path.strip_prefix("/proc/self/")?;
    let long = if apres.starts_with("fd/") { 3 + apres[3..].find('/')? } else { apres.find('/')? };
    let (lien, reste) = apres.split_at(long);
    if lien == "exe" || reste.trim_matches('/').is_empty() {
        return None;
    }
    let mut cible = lien_proc(&path[..path.len() - reste.len()])?;
    if cible == "/" {
        cible.clear();
    }
    cible.push_str(reste);
    Some(cible)
}

/// Cible de `/proc/<pid|self>/exe`, `/cwd` et `/fd/<n>` (fichier ou dossier).
pub fn lien_proc(path: &str) -> Option<String> {
    let (nom, lien) = path.strip_prefix("/proc/")?.split_once('/')?;
    if let Some(numero) = lien.strip_prefix("fd/") {
        // Bun resout ainsi un dossier : il l'ouvre, puis lit ce lien.
        let process = processus_de(nom)?;
        let node = match process.files.lock().get(numero.parse().ok()?)?.kind {
            FdKind::File(node) | FdKind::Dir(node) => node,
            _ => return None,
        };
        let fs = crate::fs::ramfs::fs();
        let chemin = crate::fs::ramfs::path_string(&fs, node);
        // Supprime depuis l'ouverture : son ancien nom peut en designer un autre.
        return (fs.resolve(&chemin, 0) == Some(node)).then_some(chemin);
    }
    if !matches!(lien, "exe" | "cwd") {
        return None;
    }
    let process = processus_de(nom)?;
    let (image, cwd) = { let m = process.metadata.lock(); (m.name.clone(), m.cwd) };
    if lien == "exe" {
        return Some(image);
    }
    let chemin = crate::fs::ramfs::path_string(&crate::fs::ramfs::fs(), cwd);
    Some(if chemin.is_empty() { String::from("/") } else { chemin })
}

/// `/proc/meminfo`, au moment de l'ouverture (meme format que l'instantane).
fn proc_meminfo() -> Vec<u8> {
    let (_, libres, total) = crate::kernel::vmm::frame_stats();
    let (total_kb, libre_kb) = (total * 4, libres * 4);
    alloc::format!(
        "MemTotal:       {:>8} kB\nMemFree:        {:>8} kB\nMemAvailable:   {:>8} kB\nSwapTotal:             0 kB\nSwapFree:              0 kB\n",
        total_kb, libre_kb, libre_kb + crate::kernel::clean_page_cache::indice_recuperables() as u64 * 4
    ).into_bytes()
}

fn proc_uptime() -> Vec<u8> {
    let ms = crate::kernel::timer::monotonic_ms();
    alloc::format!("{}.{:02} 0.00\n", ms / 1000, (ms % 1000) / 10).into_bytes()
}

/// `/proc/mounts` : la table de montages REELLE, au format de Linux.
fn proc_mounts() -> Vec<u8> {
    let mut texte = alloc::string::String::from("ramfs / ramfs rw 0 0\n");
    for (point, nom) in montages().montages() {
        texte.push_str(&alloc::format!("{} {} {} rw 0 0\n", nom, point, nom));
    }
    texte.into_bytes()
}

/// `/proc/bouchaud/appels` : les 40 appels systeme au plus fort CPU noyau
/// cumule depuis le demarrage (BOUCHAUD_COUT_APPELS_V1). Colonnes : nom,
/// appels non commutes, ns cumules, ns moyens, ns pire, appels commutes.
fn proc_appels() -> Vec<u8> {
    use crate::kernel::abi::profil::{plus_couteux, Cout};
    let mut table = [Cout { numero: 0, purs: 0, cycles: 0, pire: 0, bloques: 0 }; 40];
    let n = plus_couteux(&mut table);
    let par_ms = crate::kernel::timer::cycles_par_ms().max(1);
    let ns = |c: u64| (c as u128 * 1_000_000 / par_ms as u128) as u64;
    let mut texte = alloc::string::String::from("# appel purs ns_total ns_moyen ns_pire commutes\n");
    for c in &table[..n] {
        let moyen = if c.purs == 0 { 0 } else { c.cycles / c.purs as u64 };
        texte.push_str(&alloc::format!(
            "{} {} {} {} {} {}\n",
            crate::kernel::abi::nr::name(c.numero as u64), c.purs, ns(c.cycles), ns(moyen), ns(c.pire), c.bloques,
        ));
    }
    texte.into_bytes()
}

/// `/proc/bouchaud/memoire` : la Memory Fabric en chiffres.
fn proc_memoire_bouchaud() -> Vec<u8> {
    let (partagees, partages, exclusives, copies, promotions, echecs) = crate::kernel::vmm::cow_stats();
    let (zero_proj, zero_mat) = crate::kernel::vmm::page_zero_stats();
    let (rendus, pages_rendues, gardes) = crate::kernel::task::espaces_rendus_stats();
    let (victimes, abandons, attentes) = crate::kernel::task::oom_stats();
    alloc::format!(
        "cow_frames_partagees {}\ncow_partages {}\ncow_redevenues_exclusives {}\ncow_copies {}\ncow_promotions {}\ncow_echecs_allocation {}\n\
page_zero_projetees {}\npage_zero_materialisees {}\nespaces_rendus_a_la_mort {}\npages_rendues_a_la_mort {}\n\
espaces_gardes {}\noom_victimes {}\noom_abandons {}\noom_attentes {}\nbarrieres_cr3 {}\ninvalidations_evitees {}\n",
        partagees, partages, exclusives, copies, promotions, echecs, zero_proj, zero_mat,
        rendus, pages_rendues, gardes, victimes, abandons, attentes,
        crate::kernel::vmm::barrieres_cr3(),
        crate::kernel::vmm::invalidations_evitees(),
    ).into_bytes()
}

/// `/proc/<pid>/status` (sous-ensemble) : nom, pid, pere, fils, RSS.
fn proc_status(pid: u32) -> Option<Vec<u8>> {
    let process = crate::kernel::task::process_by_pid(pid)?;
    let nom = process.metadata.lock().name.clone();
    let rss_kb = process.mm.lock().space.mapped_pages() * 4;
    let (zombie, fils) = {
        let l = process.lifecycle.lock();
        (l.zombie, l.threads)
    };
    Some(alloc::format!(
        "Name:\t{}\nState:\t{}\nPid:\t{}\nPPid:\t{}\nThreads:\t{}\nVmRSS:\t{} kB\n",
        nom.rsplit('/').next().unwrap_or(&nom),
        if zombie { "Z (zombie)" } else { "R (running)" },
        pid, crate::kernel::task::ppid_visible(process.parent), fils, rss_kb,
    ).into_bytes())
}

// BOUCHAUD_V13_PROC_STATS_DYNAMIQUES_FORMAT
const PROC_USER_HZ: u64 = 100;
const PROC_TICK_NS: u64 = 1_000_000_000 / PROC_USER_HZ;

fn proc_ticks(ns: u64) -> u64 { ns / PROC_TICK_NS }

fn proc_pid_stat_depuis_chemin(path: &str) -> Option<u32> {
    let reste = path.strip_prefix("/proc/")?;
    let (pid, feuille) = reste.split_once('/')?;
    if feuille != "stat" || pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    pid.parse::<u32>().ok()
}

fn proc_reveil() -> Vec<u8> {
    use alloc::format;
    let r = crate::kernel::task::current().attribution_reveil.releve();
    let t = crate::kernel::attribution_reveil::releve_tics();
    let m = crate::kernel::attribution_reveil::releve_masquage();
    // Le nom est resolu ICI, hors interruption : le balayage n'a garde que
    // pid et tid.
    let par = match crate::kernel::attribution_reveil::depaquete_par(r.par) {
        None => alloc::string::String::from("-"),
        Some((pid, tid, noyau, en_irq)) => {
            let nom = crate::kernel::task::proc_processus_cumul(pid as u32)
                .map(|c| c.nom.rsplit('/').next().unwrap_or("").replace(' ', "_"))
                .unwrap_or_else(|| alloc::string::String::from("?"));
            format!("{}:pid={}:tid={}:noyau={}:irq={}", nom, pid, tid, noyau as u8, en_irq as u8)
        }
    };
    let us = |ns: u64| ns / 1000;
    let cyc_us = |c: u64| match crate::kernel::timer::cycles_par_ms() {
        0 => 0,
        par_ms => c.saturating_mul(1000) / par_ms,
    };
    let site = |s: u64| -> alloc::string::String {
        use crate::kernel::attribution_reveil::SITE_VECTEUR;
        if s == 0 {
            alloc::string::String::from("-")
        } else if s & SITE_VECTEUR != 0 {
            format!("irq:{:#x}", s & 0xff)
        } else {
            // SAFETY : `s` vient d'un `&'static Location` (SpinLockIrq).
            let l = unsafe { &*(s as usize as *const core::panic::Location<'static>) };
            format!("{}:{}", l.file(), l.line())
        }
    };
    let ligne1 = format!(
        "reveils={} pire_total_us={} tardif_us={} attente_us={} reprise_us={} dormi_ms={} tics_vus={} \
         sans_balayage={} cpu={} a_ms={} tardifs_gt_5ms={} attentes_gt_1ms={} sommeils_tics_manquants={} \
         tic_ecart_pire_us={} tic_rip={:#x} tic_ring3={} tic_cpu={} tic_a_ms={} tic_ecarts_gt_2ms={} \
         masque_avant_ecart_us={} masque_avant_ecart_site={} masque_pire_us={} masque_pire_site={} masques_gt_1ms={} \
         reveille_par={} reprise_commutation_us={} reprise_passation_us={} reprise_retour_us={}\n",
        r.reveils, us(r.pire.total_ns), us(r.pire.tardif_ns), us(r.pire.attente_ns), us(r.pire.reprise_ns),
        r.pire.dormi_ms, r.pire.tics_vus, r.pire.sans_balayage as u8, r.cpu, r.a_ns / 1_000_000,
        r.tardifs_signales, r.attentes_signalees, r.sommeils_tics_manquants,
        us(t.pire_ns), t.rip, t.ring3 as u8, t.cpu, t.a_ns / 1_000_000, t.signales,
        cyc_us(m.avant_ecart_cyc), site(m.avant_ecart_site), cyc_us(m.pire_cyc), site(m.pire_site), m.signalees,
        par, us(r.pire.commutation_ns), us(r.pire.passation_ns), us(r.pire.retour_ns),
    );
    // BOUCHAUD_ATTRIBUTION_REVEIL_V2 : seconde ligne, la ventilation des
    // reveils en retard de plus d'une milliseconde depuis le releve precedent
    // (`n:somme_us:pire_us` par part, n = reveils dont la part depassait le
    // seuil). BOUCHAUD_PREUVE_HOTE_V1 : « externe » = prouve par l'hote ;
    // les parts ni masquees ni prouvees sont « inexpliquees ».
    let v = crate::kernel::task::current().ventilation_reveil.releve();
    let (externes, masquees, inexpliquees) = crate::kernel::attribution_reveil::absences_comptees();
    let part = |c: crate::kernel::attribution_reveil::ReleveCompteur| format!("{}:{}:{}", c.n, us(c.somme_ns), us(c.pire_ns));
    let ligne2 = format!(
        "ventilation seuil_us={} preuve_hote={} ventiles={} contamines={} inexpliques={} incompletes={} \
         livraison_externe={} livraison_masquee={} livraison_inexpliquee={} detection={} election={} \
         election_externe={} election_inexpliquee={} reprise={} reprise_externe={} reprise_inexpliquee={} \
         absences_externes_boot={} absences_masquees_boot={} absences_inexpliquees_boot={}\n",
        crate::kernel::attribution_reveil::SEUIL_CONTAMINATION_NS / 1000,
        preuve_hote(),
        v.ventiles, v.contamines, v.inexpliques, v.incompletes,
        part(v.livraison_externe), part(v.livraison_masquee), part(v.livraison_inexpliquee),
        part(v.detection), part(v.election), part(v.election_externe), part(v.election_inexpliquee),
        part(v.reprise), part(v.reprise_externe), part(v.reprise_inexpliquee),
        externes, masquees, inexpliquees,
    );
    let mut sortie = ligne1.into_bytes();
    sortie.extend_from_slice(ligne2.as_bytes());
    sortie
}

/// `kvm-steal` si l'hyperviseur publie le vol d'au moins un coeur, sinon
/// `absente` (TCG, materiel nu) : aucune absence n'y est prouvee externe.
fn preuve_hote() -> &'static str {
    if crate::kernel::vol_hote::disponible() { "kvm-steal" } else { "absente" }
}

/// BOUCHAUD_PREUVE_HOTE_V1 : les cumuls du fil appelant
/// (`attribution_reveil::ComptesFil`) et le vol cumule de tous les coeurs ;
/// puis, depuis l'ouverture precedente, les sommeils que l'enregistreur a
/// ranges pour ce fil (`sommeils n=K perdus=L`, puis K lignes `echeance_us
/// entree_us externe_ns inexplique_ns masque_ns pret_ns`) et les absences de
/// son coeur closes pendant qu'il le tenait (`absences n=A incomplet=0|1`,
/// puis A lignes `fin_us E|M|I part_ns`). L'ouverture REARME l'enregistreur :
/// la sonde ouvre avant sa serie, puis apres.
fn proc_fil() -> Vec<u8> {
    use crate::kernel::attribution_reveil::{Cause, ENREGISTREUR};
    use alloc::format;
    let maintenant = crate::kernel::timer::monotonic_ns();
    let tache = crate::kernel::task::indice_courant();
    let f = crate::kernel::task::current().comptes_fil.cumuls();
    let (vol_total, coeurs) = crate::kernel::vol_hote::vole_total_ns();
    let mut sommeils = alloc::string::String::new();
    let mut n = 0usize;
    let perdus = ENREGISTREUR.lis(tache, |s| {
        n += 1;
        sommeils.push_str(&format!(
            "{} {} {} {} {} {}\n",
            s.echeance_ns / 1000, s.entree_ns / 1000, s.comptes.externe_ns, s.comptes.inexplique_ns,
            s.comptes.masque_ns, s.comptes.pret_ns
        ));
    });
    // Les absences closes pendant que le fil tenait son coeur, rangees par
    // le gestionnaire de battement depuis l'armement.
    let mut absences = alloc::string::String::new();
    let mut na = 0usize;
    let incomplet = ENREGISTREUR.lis_absences(tache, |a| {
        let cause = match a.cause {
            Cause::Externe => 'E',
            Cause::Masquee => 'M',
            Cause::Inexpliquee => 'I',
        };
        absences.push_str(&format!("{} {} {}\n", a.fin_ns / 1000, cause, a.part_ns));
        na += 1;
    });
    ENREGISTREUR.arme(tache, maintenant);
    let mut sortie = format!(
        "fil preuve_hote={} externe_ns={} inexplique_ns={} masque_ns={} pret_ns={} incompletes={} \
         vol_total_ns={} vol_coeurs={} a_ns={}\nsommeils n={} perdus={}\n",
        preuve_hote(), f.externe_ns, f.inexplique_ns, f.masque_ns, f.pret_ns, f.incompletes,
        vol_total, coeurs, maintenant, n, perdus,
    );
    sortie.push_str(&sommeils);
    sortie.push_str(&format!("absences n={} incomplet={}\n", na, incomplet as u8));
    sortie.push_str(&absences);
    sortie.into_bytes()
}

fn proc_stat_global() -> Vec<u8> {
    use alloc::format;
    // V16: l'agregation est faite a partir de points coherents PAR CPU.
    // La fonction raw proc_cpu_cumul() conserve tous ses diagnostics physiques.
    let c = crate::kernel::task::proc_cpu_publie();
    let mut texte = format!(
        "cpu  {} 0 {} {} 0 0 0 0 0 0\n",
        proc_ticks(c.user_ns),
        proc_ticks(c.system_ns),
        proc_ticks(c.idle_ns),
    );
    // Une ligne par coeur logique, au format de Linux : `cpuN user nice
    // system idle ...`. Les points viennent de `proc_cpu_publie` ci-dessus.
    for (coeur, user, system, idle) in crate::kernel::task::proc_cpu_par_coeur() {
        texte.push_str(&format!(
            "cpu{} {} 0 {} {} 0 0 0 0 0 0\n",
            coeur, proc_ticks(user), proc_ticks(system), proc_ticks(idle),
        ));
    }
    texte.into_bytes()
}

fn proc_stat_processus(pid: u32) -> Option<Vec<u8>> {
    use alloc::format;
    let c = crate::kernel::task::proc_processus_cumul(pid)?;
    // Le parser Ladybird epingle lit exactement 14=utime, 15=stime, 24=rss.
    // On fournit aussi ppid, nombre de threads et vsize pour rester utile aux
    // autres consommateurs. `comm` est nettoye car le parser amont emploie %s.
    // Le ppid est celui de `status` (`ppid_visible`) : un orphelin a 1 pour pere.
    let mut nom = c.nom.rsplit('/').next().unwrap_or(&c.nom).replace(' ', "_");
    nom = nom.replace(')', "_");
    let rss_pages = c.rss_octets / crate::kernel::vmm::PAGE_SIZE;
    // Les 52 champs de Linux (38 = exit_signal, SIGCHLD ; les inconnus a 0).
    // busybox `ps`, `top` et `pgrep` avancent jusqu'au 39e sans regarder la
    // fin de la ligne : avec 24 champs, ils lisaient au-dela de leur pile.
    Some(format!(
        "{} ({}) {} {} 0 0 0 0 0 0 0 0 0 {} {} 0 0 0 0 {} 0 0 {} {} \
         0 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n",
        c.pid,
        nom,
        c.etat as char,
        crate::kernel::task::ppid_visible(c.ppid),
        proc_ticks(c.user_ns),
        proc_ticks(c.system_ns),
        c.threads,
        c.vss_octets,
        rss_pages,
    ).into_bytes())
}

/// Contenu de `/proc/self/maps` pour le processus courant.
///
/// ## Pourquoi ce fichier existe
///
/// Parce que la glibc en a besoin pour repondre a une question qu'elle ne sait
/// pas resoudre autrement : **ou commence et ou finit la pile du thread
/// principal ?**
///
/// Pour un thread cree par `pthread_create`, la reponse est connue — c'est la
/// libc qui a alloue la pile. Pour le thread principal, c'est le noyau qui l'a
/// posee, et rien dans l'ABI ne la lui communique. `pthread_getattr_np()` ouvre
/// donc `/proc/self/maps`, y cherche la ligne dont la plage contient
/// `__libc_stack_end`, et en deduit les bornes. Sans le fichier, elle rend
/// `ENOENT`.
///
/// Ce n'est pas un detail de confort. `AK::StackInfo` appelle
/// `pthread_getattr_np` et fait un `VERIFY_NOT_REACHED()` sur echec : **toute**
/// brique de Ladybird s'arrete la — AK, LibGC, LibJS. Et LibGC en a besoin pour
/// une raison de fond, pas seulement de demarrage : c'est un ramasse-miettes
/// **conservateur**, qui balaie la pile a la recherche de racines. Des bornes
/// fausses ne le feraient pas planter, elles lui feraient recolter des objets
/// vivants — un defaut qui se manifeste ailleurs, plus tard, sans lien apparent
/// avec sa cause.
///
/// ## Ce qu'on decrit
///
/// Les quatre regions que le noyau connait exactement : l'image, le tas `brk`,
/// la zone `mmap` et la pile. Le format est celui de Linux, que la glibc analyse
/// par `sscanf("%lx-%lx")` :
///
/// ```text
///   400000000000-400000001000 r-xp 00000000 00:00 0    /chemin/du/binaire
///   407efe000000-407effffffff rw-p 00000000 00:00 0    [stack]
/// ```
///
/// Seule la ligne `[stack]` compte pour `pthread_getattr_np`, mais les autres
/// coutent quelques lignes et rendent le fichier utile a `pmap`, aux
/// bibliotheques qui comptent leurs pages, et au diagnostic.
fn carte_memoire() -> Vec<u8> {
    use alloc::format;
    use alloc::string::String;

    let processus = crate::kernel::task::current_process();
    let p = processus.mm.lock();
    let name = processus.metadata.lock().name.clone();

    let sommet = crate::kernel::vmm::user_stack_top();
    let base_pile = sommet - crate::kernel::vmm::USER_STACK_SIZE;

    let mut texte = String::new();

    // L'image chargee. On n'en connait pas le decoupage en segments ici : une
    // seule ligne couvrant du debut de l'image au debut du tas suffit aux
    // consommateurs, et vaut mieux qu'une ligne inventee par segment.
    // Un executable a adresse fixe commence a sa premiere promesse, sous la
    // base des PIE (BOUCHAUD_FENETRE_BASSE_V1).
    let base_pie = crate::kernel::vmm::user_load_base();
    let base_image = p.promesses.iter().next().map_or(base_pie, |v| v.debut.min(base_pie));
    if p.brk_start > base_image {
        texte.push_str(&format!(
            "{:012x}-{:012x} r-xp 00000000 00:00 0                          /{}\n",
            base_image, p.brk_start, name
        ));
    }

    // Le tas `brk`. Vide tant que rien n'a ete demande — on ne l'ecrit alors
    // pas, plutot que d'annoncer une region de taille nulle.
    if p.brk > p.brk_start {
        texte.push_str(&format!(
            "{:012x}-{:012x} rw-p 00000000 00:00 0                          [heap]\n",
            p.brk_start, p.brk
        ));
    }

    // La zone `mmap`, de sa base au premier emplacement libre.
    let base_mmap = crate::kernel::vmm::user_mmap_base();
    if p.mmap_next > base_mmap {
        texte.push_str(&format!(
            "{:012x}-{:012x} rw-p 00000000 00:00 0\n",
            base_mmap, p.mmap_next
        ));
    }

    // La pile — la seule ligne dont `pthread_getattr_np` a reellement besoin.
    texte.push_str(&format!(
        "{:012x}-{:012x} rw-p 00000000 00:00 0                          [stack]\n",
        base_pile, sommet
    ));

    texte.into_bytes()
}
