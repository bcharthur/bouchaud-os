#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Capabilities(pub u64);

impl Capabilities {
    pub const NONE: Self = Self(0);
    pub const EXEC: Self = Self(1 << 0);
    pub const EXEC_UNTRUSTED: Self = Self(1 << 1);
    pub const JIT: Self = Self(1 << 2);
    pub const DEVICE_IO: Self = Self(1 << 3);
    pub const PROCESS_CONTROL: Self = Self(1 << 4);
    pub const SET_IDENTITY: Self = Self(1 << 5);
    pub const FS_ADMIN: Self = Self(1 << 6);
    pub const NETWORK_ADMIN: Self = Self(1 << 7);
    pub const IPC_TRANSFER: Self = Self(1 << 8);
    pub const DEBUG: Self = Self(1 << 9);
    pub const SYSTEM_ADMIN: Self = Self(1 << 10);
    /// Ouvrir une socket, quelle qu'elle soit.
    ///
    /// BOUCHAUD_C6_RESEAU_AU_SEUL_PROPRIETAIRE_V1
    ///
    /// `NETWORK_ADMIN` ne gardait que les sockets BRUTES ; toute autre socket
    /// etait ouverte a tout le monde. Un moteur de rendu compromis pouvait donc
    /// parler a n'importe quel hote, ce qui vide de son sens l'architecture ou
    /// le reseau appartient a RequestServer.
    ///
    /// Ce droit est celui d'ouvrir une socket TOUT COURT. Il est donne a tout
    /// ce qui en a legitimement besoin -- systeme, utilisateur, courtier,
    /// serveur de requetes -- et refuse aux roles de RENDU.
    pub const NET_CONNECT: Self = Self(1 << 11);
    /// Pages ANONYMES PRIVEES a la fois inscriptibles et executables.
    ///
    /// BOUCHAUD_JIT_RWX_V1 : la seule exception a W^X. HotSpot (la JVM
    /// d'OpenJDK) exige des pages RWX -- son controle `check_pax` au
    /// demarrage, puis son cache de code JIT -- et ne sait pas basculer RW/RX
    /// comme le fait un JIT ecrit pour W^X (`JIT`).
    ///
    /// Elle n'est PAS dans `ALL` : root lui-meme ne l'a pas. Seul le profil
    /// `RuntimeJit` la recoit, a l'exec d'un lanceur `java` installe sous
    /// `/usr/lib/jvm` et appartenant a root (`policy::accorde_jit_rwx`).
    pub const JIT_RWX: Self = Self(1 << 12);
    /// Lire les identifiants de l'utilisateur, ecrire ce que le systeme et le
    /// terminal executent.
    ///
    /// BOUCHAUD_SECRETS_V1 : une application telechargee tourne avec l'uid de
    /// l'utilisateur, donc avec ses droits sur les jetons de Claude et de
    /// GitHub, les cles SSH, le Wi-Fi. Elle et Wine n'ont pas ce droit, et leurs
    /// enfants ne peuvent pas le regagner. Voir `chemins::secret`.
    pub const SECRETS: Self = Self(1 << 13);

    pub const ALL: Self = Self(
        Self::EXEC.0
            | Self::EXEC_UNTRUSTED.0
            | Self::JIT.0
            | Self::DEVICE_IO.0
            | Self::PROCESS_CONTROL.0
            | Self::SET_IDENTITY.0
            | Self::FS_ADMIN.0
            | Self::NETWORK_ADMIN.0
            | Self::IPC_TRANSFER.0
            | Self::DEBUG.0
            | Self::SYSTEM_ADMIN.0
            | Self::NET_CONNECT.0
            | Self::SECRETS.0,
    );

    #[inline]
    pub const fn contains(self, wanted: Self) -> bool {
        (self.0 & wanted.0) == wanted.0
    }

    #[inline]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn without(self, removed: Self) -> Self {
        Self(self.0 & !removed.0)
    }
}
