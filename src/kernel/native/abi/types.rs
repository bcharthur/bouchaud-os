use core::ops::{BitAnd, BitOr, BitOrAssign};

pub const ABI_MAJOR: u16 = 1;
/// 1.1 (BOUCHAUD_NATIVE_ABI_1_1) : PROCESS_SPAWN/INFO/KILL, WAITSET_WAIT,
/// TIME_NOW, objet Process, signal TERMINATED, erreur TimedOut. Purement
/// additif : un programme 1.0 ne voit aucune difference.
/// 1.7 (BOUCHAUD_SHM_PROJECTION_V1) : SHM_MAP / SHM_UNMAP, additif.
/// 1.8 (BOUCHAUD_WAITSET_INTERET_V1) : WAITSET_ADD prend un masque d'interet
/// (arg 3). 0 = interet par defaut : tout SAUF `WRITABLE`. Un canal ouvert
/// est presque toujours inscriptible : le surveiller sans le demander rendait
/// tout waitset contenant un canal perpetuellement pret, et WAITSET_WAIT ne
/// dormait plus jamais (services natifs a 100 % d'un coeur, Trigkey et QEMU).
/// Tous les appelants connus passaient 0 et aucun n'attendait `WRITABLE`.
/// 1.9 (BOUCHAUD_REPARTITEUR_GRAPHIQUE_V1) : objet Graphismes, droit
/// GRAPHICS_CONTROL, GRAPHICS_STATE / ORDER / LOADS, additif.
/// 1.10 (BOUCHAUD_API_NATIVE_V1) : manifeste d'application, objets Dossier,
/// Fichier, Reseau et Flux, erreurs AlreadyExists et NotEmpty, additif.
/// 1.12 (BOUCHAUD_AVIS_V1) : le bureau recoit `Genre::Previent`, additif.
/// 1.13 (BOUCHAUD_PARTAGE_V1) : un canal vers l'application que la personne
/// choisit, champ `recoit` du manifeste, message `Genre::Partage`, additif.
/// 1.14 (BOUCHAUD_SERVICE_V1) : une application ecoute un port du reseau local,
/// champ `ecoute` du manifeste, objet Service, additif.
/// 1.16 (BOUCHAUD_SON_NATIF_V1) : objet Son, SON_JOUE / SON_RESTE, additif.
pub const ABI_MINOR: u16 = 16;
pub const ABI_VERSION_PACKED: u64 = ((ABI_MAJOR as u64) << 16) | ABI_MINOR as u64;

/// Native syscall namespace. Linux x86-64 syscalls currently used by the
/// compatibility layer are below 512; the "BO" prefix makes accidental
/// collision visible in a register dump.
pub const NATIVE_BASE: u64 = 0x424f_0000;
pub const NATIVE_LAST: u64 = NATIVE_BASE + 0x00ff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Error {
    InvalidCall = 1,
    InvalidArgument = 2,
    BadHandle = 3,
    WrongType = 4,
    AccessDenied = 5,
    WouldBlock = 6,
    BufferTooSmall = 7,
    QueueFull = 8,
    PeerClosed = 9,
    NoSpace = 10,
    Fault = 11,
    TooLarge = 12,
    NotFound = 13,
    TimedOut = 14,
    /// BOUCHAUD_COMPOSITORD_PRESENTATION_V1 (ABI 1.3) : le peripherique a
    /// refuse (presentation non affichee, relecture impossible).
    DeviceError = 15,
    /// BOUCHAUD_API_NATIVE_V1 (ABI 1.10).
    AlreadyExists = 16,
    NotEmpty = 17,
    /// BOUCHAUD_CHOIX_V1 (ABI 1.11) : la personne a renonce.
    Cancelled = 18,
}

impl Error {
    #[inline]
    pub const fn neg(self) -> i64 { -(self as i64) }
}

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum ObjectKind {
    Channel = 1,
    Event = 2,
    WaitSet = 3,
    SharedRegion = 4,
    Process = 5,
    /// BOUCHAUD_UPDATE_MECANISME_V1 : capacite de mise a jour (ABI 1.2).
    /// Jamais creee par un appel : le noyau la donne au superviseur systeme.
    Update = 6,
    /// BOUCHAUD_COMPOSITORD_PRESENTATION_V1 : capacite d'affichage (ABI 1.3).
    /// Jamais creee par un appel : le noyau la donne a `/bin/composited`.
    Display = 7,
    /// BOUCHAUD_BUREAU_RING3_2A : fenetre d'une application, confiee au
    /// compositeur (ABI 1.4). Jamais creee par un appel : le noyau la donne a
    /// `/bin/composited` avec le client qu'il lance pour lui.
    Fenetre = 8,
    /// BOUCHAUD_REPARTITEUR_GRAPHIQUE_V1 : capacite graphique (ABI 1.9). Jamais
    /// creee par un appel : le noyau la donne au superviseur, qui la confie a
    /// `/bin/graphismed`.
    Graphismes = 9,
    /// BOUCHAUD_API_NATIVE_V1 (ABI 1.10) : ce qu'une application native recoit
    /// pour ce que son manifeste annonce et que la personne accorde.
    Dossier = 10,
    Fichier = 11,
    /// Une destination reseau, et une seule.
    Reseau = 12,
    Flux = 13,
    /// BOUCHAUD_SERVICE_V1 (ABI 1.14) : un port ouvert au reseau local.
    Service = 14,
    /// BOUCHAUD_SON_NATIF_V1 (ABI 1.16) : une voix dans ce que la carte joue.
    Son = 15,
    LegacyFile = 0x100,
    LegacyWindow = 0x101,
    LegacySocket = 0x102,
    LegacyDevice = 0x103,
}

/// Opaque process-local identity: 31-bit generation + 32-bit slot.
///
/// Bit 63 stays zero, so a successful handle can always be returned as a
/// positive `i64`; native errors stay negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct HandleId(u64);

impl HandleId {
    pub const INVALID: Self = Self(0);

    #[inline]
    pub const fn new(slot: u32, generation: u32) -> Self {
        Self((((generation & 0x7fff_ffff) as u64) << 32) | slot as u64)
    }

    #[inline]
    pub const fn from_raw(raw: u64) -> Self { Self(raw & 0x7fff_ffff_ffff_ffff) }

    #[inline]
    pub const fn raw(self) -> u64 { self.0 }

    #[inline]
    pub const fn slot(self) -> u32 { self.0 as u32 }

    #[inline]
    pub const fn generation(self) -> u32 { ((self.0 >> 32) as u32) & 0x7fff_ffff }

    #[inline]
    pub const fn valid(self) -> bool { self.0 != 0 && self.generation() != 0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Rights(pub u32);

impl Rights {
    pub const NONE: Self = Self(0);
    pub const READ: Self = Self(1 << 0);
    pub const WRITE: Self = Self(1 << 1);
    pub const SIGNAL: Self = Self(1 << 2);
    pub const MAP: Self = Self(1 << 3);
    pub const DUP: Self = Self(1 << 4);
    pub const TRANSFER: Self = Self(1 << 5);
    pub const INSPECT: Self = Self(1 << 6);
    pub const WAIT: Self = Self(1 << 7);
    /// Capacite Update : declarer le boot courant sain (ABI 1.2).
    pub const UPDATE_HEALTH: Self = Self(1 << 8);
    /// Capacite Update : ecrire le slot INACTIF et y poser un candidat
    /// (ABI 1.2 ; reserve a `updated`, aucune operation ne l'accepte encore).
    pub const UPDATE_INSTALL: Self = Self(1 << 9);
    /// Capacite Display : poser un rectangle d'une region a l'ecran (ABI 1.3).
    pub const DISPLAY_PRESENT: Self = Self(1 << 10);
    /// Capacite Graphismes : piloter le mode, la copie et la classe des rendus (ABI 1.9).
    pub const GRAPHICS_CONTROL: Self = Self(1 << 11);

    /// Tous les droits definis.
    ///
    /// Sert de masque « ne rien attenuer » : c'est la valeur qui reproduit
    /// exactement le comportement d'avant l'attenuation de transfert, et donc
    /// celle qu'un appelant non migre doit pouvoir passer sans y penser.
    pub const TOUS: Self = Self(
        Self::READ.0 | Self::WRITE.0 | Self::SIGNAL.0 | Self::MAP.0 |
        Self::DUP.0 | Self::TRANSFER.0 | Self::INSPECT.0 | Self::WAIT.0 |
        Self::UPDATE_HEALTH.0 | Self::UPDATE_INSTALL.0 | Self::DISPLAY_PRESENT.0 |
        Self::GRAPHICS_CONTROL.0
    );

    pub const CHANNEL_DEFAULT: Self = Self(
        Self::READ.0 | Self::WRITE.0 | Self::DUP.0 | Self::TRANSFER.0 |
        Self::INSPECT.0 | Self::WAIT.0
    );
    pub const EVENT_DEFAULT: Self = Self(
        Self::SIGNAL.0 | Self::DUP.0 | Self::TRANSFER.0 |
        Self::INSPECT.0 | Self::WAIT.0
    );
    pub const WAITSET_DEFAULT: Self = Self(
        Self::READ.0 | Self::WRITE.0 | Self::DUP.0 |
        Self::TRANSFER.0 | Self::INSPECT.0 | Self::WAIT.0
    );
    /// Un handle de processus : attendre sa mort, l'inspecter, le tuer. Pas
    /// de WRITE/READ : un processus n'est pas un flux.
    pub const PROCESS_DEFAULT: Self = Self(
        Self::SIGNAL.0 | Self::DUP.0 | Self::TRANSFER.0 |
        Self::INSPECT.0 | Self::WAIT.0
    );
    pub const SHM_DEFAULT: Self = Self(
        Self::READ.0 | Self::WRITE.0 | Self::MAP.0 | Self::DUP.0 |
        Self::TRANSFER.0 | Self::INSPECT.0
    );

    /// Dossiers et fichiers (ABI 1.10) : `INSPECT` donne la taille.
    pub const STOCKAGE_DEFAULT: Self = Self(
        Self::READ.0 | Self::WRITE.0 | Self::DUP.0 | Self::TRANSFER.0 | Self::INSPECT.0
    );
    pub const RESEAU_DEFAULT: Self = Self::STOCKAGE_DEFAULT;

    #[inline]
    pub const fn contains(self, wanted: Self) -> bool {
        (self.0 & wanted.0) == wanted.0
    }

    #[inline]
    pub const fn intersection(self, other: Self) -> Self { Self(self.0 & other.0) }

    #[inline]
    pub const fn without(self, removed: Self) -> Self { Self(self.0 & !removed.0) }

    #[inline]
    pub const fn subset_of(self, parent: Self) -> bool { parent.contains(self) }
}

impl BitOr for Rights {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self::Output { Self(self.0 | rhs.0) }
}
impl BitOrAssign for Rights {
    fn bitor_assign(&mut self, rhs: Self) { self.0 |= rhs.0; }
}
impl BitAnd for Rights {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self::Output { Self(self.0 & rhs.0) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Signals(pub u32);

impl Signals {
    pub const NONE: Self = Self(0);
    pub const READABLE: Self = Self(1 << 0);
    pub const WRITABLE: Self = Self(1 << 1);
    pub const SIGNALED: Self = Self(1 << 2);
    pub const PEER_CLOSED: Self = Self(1 << 3);
    pub const TERMINATED: Self = Self(1 << 4);
    /// Tous les signaux definis.
    pub const TOUS: Self = Self(0x1F);
    /// BOUCHAUD_WAITSET_INTERET_V1 : ce qu'une surveillance attend quand
    /// l'appelant ne precise rien -- « il y a quelque chose a traiter ».
    /// `WRITABLE` n'en fait pas partie : c'est un etat, pas un evenement.
    pub const INTERET_DEFAUT: Self = Self(0x1F & !(1 << 1));

    #[inline]
    pub const fn is_empty(self) -> bool { self.0 == 0 }
}

impl BitOr for Signals {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self::Output { Self(self.0 | rhs.0) }
}
impl BitOrAssign for Signals {
    fn bitor_assign(&mut self, rhs: Self) { self.0 |= rhs.0; }
}
impl BitAnd for Signals {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self::Output { Self(self.0 & rhs.0) }
}
