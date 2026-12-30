//! Sockets POSIX, branchees sur la pile TCP/IP du noyau.
//!
//! La pile de `src/net/` existait deja mais n'etait accessible qu'aux commandes
//! du shell. Ce module l'expose sous l'ABI socket de Linux, ce qui suffit a
//! faire fonctionner `getaddrinfo`, `connect`, `send`/`recv` d'une libc — donc
//! tout client HTTP compile pour Linux.
//!
//! ## Ce qui est couvert
//!
//! - **TCP client** : `socket`/`connect`/`send`/`recv`/`shutdown`/`close`,
//!   au-dessus de [`TcpConn`] ;
//! - **UDP** : `sendto`/`recvfrom`, sans lesquels la resolution de noms d'une
//!   libc ne fonctionne pas (elle parle au serveur DNS elle-meme, elle
//!   n'appelle pas le resolveur du noyau) ;
//! - **`socketpair`** : deux tubes croises, ce que reclament plusieurs
//!   bibliotheques pour leur reveil interne.
//!
//! Les serveurs locaux AF_UNIX et 127.0.0.1 utilisent des canaux croises.
//! Aucune ecoute TCP sur une interface reseau, meme avec INADDR_ANY.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use crate::kernel::sync::SpinLock;

use crate::kernel::abi::{errno, user_read, user_write};
use crate::kernel::fd::{FdKind, FileDesc};
use crate::kernel::task;
use crate::net::internet::ipv4::Ipv4Addr;
use crate::net::transport::tcp::{Avancee, Poignee, TcpConn};

pub const AF_UNIX: u32 = 1;
pub const AF_INET: u32 = 2;
pub const AF_INET6: u32 = 10;

pub const SOCK_STREAM: u32 = 1;
pub const SOCK_DGRAM: u32 = 2;
/// Drapeaux combinables au type (`SOCK_NONBLOCK`, `SOCK_CLOEXEC`).
pub const SOCK_NONBLOCK: u32 = 0o4000;
pub const SOCK_CLOEXEC: u32 = 0o2000000;

/// Drapeau persistant du descripteur, pose par `fcntl(F_SETFL)`/`FIONBIO`.
const O_NONBLOCK: u32 = 0o4000;
/// Drapeau Linux de `recv`/`recvmsg` : ne vaut que pour **cet appel**.
/// Ladybird l'utilise pour drainer son transport jusqu'a `EAGAIN` sans rendre
/// le socket lui-meme non bloquant.
const MSG_DONTWAIT: u32 = 0x40;
/// BOUCHAUD_MSG_PEEK_V1 : regarder sans retirer. Ignore, `recv(1, MSG_PEEK)`
/// mangeait un octet : le serveur de Wine sonde ainsi chaque connexion, et la
/// banniere « SSH-2.0 » arrivait a PuTTY sans son « S ».
const MSG_PEEK: u32 = 0x02;
// P17_SCM_RIGHTS_CLOEXEC
const MSG_CMSG_CLOEXEC: u32 = 0x4000_0000;

/// Nature d'un socket.
#[derive(Clone, Copy, PartialEq)]
pub enum SocketKind {
    Tcp,
    Udp,
}

/// Etat d'un socket.
pub struct SocketState {
    pub kind: SocketKind,
    /// Connexion TCP etablie, le cas echeant.
    pub conn: Option<TcpConn>,
    /// Port local (choisi a la volee ou impose par `bind`).
    pub local_port: u16,
    boucle: bool,
    /// Ouverte par un processus qui detient `SECRETS`.
    secrets: bool,
    /// Pair courant : destination par defaut d'un `send` sans adresse.
    pub peer: Option<(Ipv4Addr, u16)>,
    /// Datagrammes UDP recus et non encore lus : (source, port, donnees).
    pub datagrams: alloc::collections::VecDeque<(Ipv4Addr, u16, Vec<u8>)>,
    /// Le pair a ferme, ou la connexion a echoue.
    pub eof: bool,
    /// Internet a ete retire a son application : plus rien n'entre ni ne sort.
    /// Distinct de `eof`, que `shutdown` pose aussi.
    coupee: bool,
    /// CE SOCKET A-T-IL DEJA INTERROGE UN RESOLVEUR ?
    ///
    /// Les trois derniers barreaux de l'echelle DNS -- `poll_ready`,
    /// `recv_success`, `recv_eagain` -- n'ont de sens que pour un socket qui
    /// attend une reponse DNS. Les compter sur tous les sockets UDP noierait
    /// les quelques evenements qui comptent sous chaque sondage a vide de
    /// chaque boucle d'evenements : un compteur qu'on ne peut pas lire ne
    /// mesure rien.
    pub interroge_dns: bool,
    /// Conserver la famille meme avant bind (adresse UNIX anonyme).
    unix: bool,
    /// Nom `AF_UNIX` pose par `bind` (chemin, ou nom abstrait precede d'un 0).
    pub unix_nom: Option<Vec<u8>>,
    /// Le fichier que `bind` a cree pour un chemin (`NodeKind::Prise`).
    prise: u64,
    /// La connexion TCP en train de s'ouvrir, et l'erreur que `SO_ERROR` rendra.
    poignee: Option<(Poignee, bool)>,
    erreur: i64,
    /// `SO_RCVTIMEO`, en millisecondes ; 0 : attendre sans limite.
    patience_lecture_ms: u64,
    /// Sa ligne dans `/proc/bouchaud/connexions`, une fois la voie ouverte.
    suivi: Option<crate::net::connexions::Ligne>,
    /// Present quand le socket `AF_UNIX` ecoute (`listen`).
    pub ecoute_locale: Option<Arc<SpinLock<EcouteLocale>>>,
}

/// File d'attente d'un socket `AF_UNIX` en ecoute : les extremites serveur des
/// connexions deja etablies par `connect` et pas encore prises par `accept`.
pub struct EcouteLocale {
    capacite: usize,
    reservations: usize,
    generation: u64,
    attente: alloc::collections::VecDeque<FileDesc>,
    cle: usize,
    auteur: (u32, u32, u32),
    /// Ouverte par un processus qui detient `SECRETS`.
    secrets: bool,
}

/// BOUCHAUD_FRONTIERES_V1 : une application installee n'atteint ni l'ecran X de
/// l'IDE, ni ses services locaux. Les roles sandboxes du navigateur ont leurs
/// propres portes (sockets passees par le courtier, page sur `127.0.0.1`).
fn sans_secrets() -> bool {
    use crate::kernel::security::{capability::Capabilities, policy, profile};
    let s = policy::current();
    !s.capabilities.contains(Capabilities::SECRETS) && !profile::sandboxe(s.profile)
}

/// Prendre le nom abstrait d'un ecran prive serait se faire passer pour lui.
fn nom_abstrait_reserve(nom: &[u8]) -> bool {
    nom.first() == Some(&0)
        && core::str::from_utf8(&nom[1..]).is_ok_and(crate::kernel::security::chemins::ecran_prive)
        && sans_secrets()
}

/// L'identite que `SO_PEERCRED` montrera a l'autre bout.
fn identite_courante() -> (u32, u32, u32) {
    let s = crate::kernel::security::policy::current();
    (s.pid, s.credentials.euid as u32, s.credentials.egid as u32)
}

const BOUCLE: Ipv4Addr = [127, 0, 0, 1];

#[derive(PartialEq)]
enum AdresseLocale {
    /// Nom abstrait.
    Unix(Vec<u8>),
    /// Chemin : c'est le FICHIER qui compte, pas la chaine. `connect` peut
    /// l'atteindre par un autre chemin, ou relatif a un autre dossier.
    Prise(u64),
    Boucle(u16),
}

/// Le registre ne doit garder en vie ni l'écouteur ni ses connexions en attente.
static ECOUTEURS_LOCAUX: SpinLock<Vec<(AdresseLocale, Weak<SpinLock<EcouteLocale>>)>> = SpinLock::new(Vec::new());

fn ecouteur_vivant(nom: &AdresseLocale) -> Option<Arc<SpinLock<EcouteLocale>>> {
    ECOUTEURS_LOCAUX.lock().iter()
        .find(|(n, _)| n == nom)
        .and_then(|(_, e)| e.upgrade())
}

/// Nom d'une `sockaddr_un`, ou `None` si l'adresse n'est pas `AF_UNIX`.
fn lit_nom_unix(addr: u64, len: usize) -> Option<Vec<u8>> {
    if addr == 0 || len < 3 {
        return None;
    }
    let bytes = user_read(addr, core::cmp::min(len, 110))?;
    if u16::from_le_bytes([bytes[0], bytes[1]]) as u32 != AF_UNIX {
        return None;
    }
    let corps = &bytes[2..];
    if corps[0] == 0 {
        return Some(corps.to_vec());          // abstrait : tous les octets comptent
    }
    let fin = corps.iter().position(|&b| b == 0).unwrap_or(corps.len());
    Some(corps[..fin].to_vec())
}

impl SocketState {
    /// Une prise du reseau, pas une prise locale `AF_UNIX`.
    pub fn est_internet(&self) -> bool { !self.unix }

    /// L'acces au reseau est retire (`security::retrait`) : la connexion se
    /// ferme pour tous ceux qui la partagent, ce qui attendait est perdu.
    pub fn coupe(&mut self) {
        if let Some(conn) = self.conn.as_mut() { conn.close(); }
        self.poignee = None;
        self.datagrams.clear();
        self.eof = true;
        self.coupee = true;
    }

    fn new(kind: SocketKind, unix: bool) -> Self {
        SocketState {
            kind,
            unix,
            conn: None,
            local_port: 0,
            boucle: false,
            secrets: !sans_secrets(),
            peer: None,
            datagrams: alloc::collections::VecDeque::new(),
            eof: false,
            coupee: false,
            interroge_dns: false,
            unix_nom: None,
            prise: 0,
            poignee: None,
            erreur: 0,
            patience_lecture_ms: 0,
            suivi: None,
            ecoute_locale: None,
        }
    }
}

/// Alloue un port local ephemere.
// BOUCHAUD_C8_RECV_SANS_BKL_V2
//
// BIND pouvait s'appuyer sur le BKL pour masquer la course sur NEXT.
// Maintenant que BIND sort du verrou global, l'etat devient explicitement
// atomique.
fn ephemeral_port() -> u16 {
    // Le meme compteur que TCP : BOUCHAUD_PORT_EPHEMERE_MONOTONE_V1.
    crate::net::port_ephemere()
}

/// Lit une `struct sockaddr_in` : famille, port (gros-boutiste), adresse.
fn read_sockaddr(addr: u64, len: usize) -> Option<(Ipv4Addr, u16)> {
    if addr == 0 || len < 8 {
        return None;
    }
    let bytes = user_read(addr, 8)?;
    let family = u16::from_le_bytes([bytes[0], bytes[1]]) as u32;
    if family != AF_INET {
        return None;
    }
    // Le port et l'adresse sont en ordre reseau, pas en ordre machine.
    let port = u16::from_be_bytes([bytes[2], bytes[3]]);
    Some(([bytes[4], bytes[5], bytes[6], bytes[7]], port))
}

/// Ecrit une `struct sockaddr_in` (16 octets) vers l'espace utilisateur.
fn write_sockaddr(addr: u64, len_addr: u64, ip: Ipv4Addr, port: u16) -> bool {
    if addr == 0 {
        return true;
    }
    let mut buffer = [0u8; 16];
    buffer[0..2].copy_from_slice(&(AF_INET as u16).to_le_bytes());
    buffer[2..4].copy_from_slice(&port.to_be_bytes());
    buffer[4..8].copy_from_slice(&ip);
    let n = if len_addr == 0 { 16 } else {
        let Some(taille) = crate::kernel::abi::user_read_u32(len_addr) else { return false };
        (taille as usize).min(16)
    };
    if n > 0 && !user_write(addr, &buffer[..n]) {
        return false;
    }
    if len_addr != 0 {
        user_write(len_addr, &16u32.to_le_bytes())
    } else {
        true
    }
}

/// Le descripteur est-il une extremite de `socketpair` ?
///
/// Une paire n'a pas de `SocketState` : ce sont deux tubes croises, sans
/// adresse ni connexion. Elle reste pourtant un **socket** du point de vue de
/// l'espace utilisateur, et les appels qui l'interrogent doivent repondre
/// plutot que de la renier.
///
/// Ce que cela a coute : `socket.socketpair()` de CPython enveloppe chacun des
/// deux descripteurs rendus par le noyau dans un objet `socket`, et le
/// constructeur de CPython **valide** le descripteur en lui demandant son type
/// (`getsockopt(SO_TYPE)`). Ce chemin passait par `socket_of`, qui ne
/// connaissait que `FdKind::Socket` et rendait `ENOTSOCK` — si bien que
/// `socketpair` reussissait au niveau de l'appel systeme et echouait au niveau
/// de Python, avec « Socket operation on non-socket » pour tout indice.
///
/// Le navigateur ne pouvait donc pas creer son processus de rendu : la
/// separation eprouvee sur Linux, ou `socketpair` est complet, n'avait jamais
/// tourne sous Bouchaud OS.
fn est_paire(fd: i32) -> bool {
    let process = task::current_process();
    let borrowed = process.files.lock();
    matches!(borrowed.get(fd).map(|desc| &desc.kind),
             Some(FdKind::SocketPair(_, _)))
}

/// Le descripteur a-t-il ete place durablement en mode non bloquant ?
///
/// `FileDesc::flags` porte seul ce mode, de `SOCK_NONBLOCK` a `FIONBIO`. Une
/// copie dans la prise survivait a `FIONBIO 0` : `connect_timeout` de Rust,
/// puis une lecture « bloquante », rendaient EAGAIN aussitot.
fn fd_non_bloquant(fd: i32) -> bool {
    let process = task::current_process();
    let borrowed = process.files.lock();
    borrowed.get(fd)
        .map(|desc| desc.flags & O_NONBLOCK != 0)
        .unwrap_or(false)
}

/// Recupere l'etat d'un socket depuis son descripteur.
fn socket_of(fd: i32) -> Result<Arc<SpinLock<SocketState>>, i64> {
    let process = task::current_process();
    let borrowed = process.files.lock();
    match borrowed.get(fd) {
        Some(desc) => match &desc.kind {
            FdKind::Socket(state) => Ok(state.clone()),
            _ => Err(-errno::ENOTSOCK),
        },
        None => Err(-errno::EBADF),
    }
}

/// `socket`.
pub fn sys_socket(domain: u32, kind: u32, _protocol: u32) -> i64 {
    let nonblocking = kind & SOCK_NONBLOCK != 0;
    let cloexec = kind & SOCK_CLOEXEC != 0;
    let base = kind & 0xFF;

    if domain == AF_INET6 {
        // Pas d'IPv6 dans la pile : le dire franchement fait retomber
        // `getaddrinfo` sur IPv4 au lieu de le faire echouer.
        return -errno::EAFNOSUPPORT;
    }
    if domain != AF_INET && domain != AF_UNIX {
        return -errno::EAFNOSUPPORT;
    }
    let socket_kind = match base {
        SOCK_STREAM => SocketKind::Tcp,
        SOCK_DGRAM => SocketKind::Udp,
        _ => return -errno::EPROTONOSUPPORT,
    };

    let state = SocketState::new(socket_kind, domain == AF_UNIX);
    let state = Arc::new(SpinLock::new(state));
    if socket_kind == SocketKind::Udp && domain == AF_INET {
        let mut prises = PRISES_UDP.lock();
        prises.retain(|p| p.strong_count() != 0);
        prises.push(Arc::downgrade(&state));
    }
    let mut desc = FileDesc::new(FdKind::Socket(state));
    desc.cloexec = cloexec;
    if nonblocking { desc.flags |= O_NONBLOCK; }
    let process = task::current_process();
    let fd = process.files.installe(desc);
    fd as i64
}

/// BOUCHAUD_UDP_TOUS_PROCESSUS_V1 : toutes les prises UDP de la machine.
static PRISES_UDP: SpinLock<Vec<alloc::sync::Weak<SpinLock<SocketState>>>> = SpinLock::new(Vec::new());

/// Datagrammes en attente dans une prise que personne ne lit : au-dela, le
/// nouveau venu est jete, comme quand `SO_RCVBUF` est plein.
const DATAGRAMMES_EN_ATTENTE: usize = 1024;

/// `connect`.
/// « 93.184.216.34:443 », ou `None` si l'adresse n'est pas une adresse IP.
pub fn destination_ip(addr: u64, len: usize) -> Option<alloc::string::String> {
    if lit_nom_unix(addr, len).is_some() { return None; }
    let (ip, port) = read_sockaddr(addr, len)?;
    Some(alloc::format!("{}.{}.{}.{}:{}", ip[0], ip[1], ip[2], ip[3], port))
}

pub fn sys_connect(fd: i32, addr: u64, len: usize) -> i64 {
    let state = match socket_of(fd) {
        Ok(state) => state,
        Err(code) => return code,
    };
    if let Some(nom) = lit_nom_unix(addr, len) {
        if !state.lock().unix { return -errno::EAFNOSUPPORT; }
        let adresse = if nom.first().is_some_and(|&o| o != 0) {
            match super::file::trouve_prise(&nom) {
                Ok(numero) => AdresseLocale::Prise(numero),
                Err(code) => return code,
            }
        } else {
            AdresseLocale::Unix(nom)
        };
        return connecte_local(fd, &state, adresse);
    }
    let (ip, port) = match read_sockaddr(addr, len) {
        Some(value) => value,
        None => return -errno::EAFNOSUPPORT,
    };

    let kind = state.lock().kind;
    match kind {
        SocketKind::Udp => {
            // En UDP, `connect` ne fait que fixer la destination par defaut.
            let mut borrowed = state.lock();
            borrowed.peer = Some((ip, port));
            if borrowed.local_port == 0 {
                borrowed.local_port = ephemeral_port();
            }
            0
        }
        SocketKind::Tcp => {
            if avance_poignee(&state) {
                return if fd_non_bloquant(fd) { -errno::EALREADY } else { attend_connexion(&state) };
            }
            if state.lock().conn.is_some() {
                return -errno::EISCONN;
            }
            // Un second `connect` rend d'abord l'echec du premier.
            let erreur = core::mem::take(&mut state.lock().erreur);
            if erreur != 0 {
                return -erreur;
            }
            if ip[0] == 127 {
                if ip != BOUCLE || state.lock().unix { return -errno::ECONNREFUSED; }
                return connecte_local(fd, &state, AdresseLocale::Boucle(port));
            }
            // LE SEUL ENDROIT OU LE NOYAU VOIT NAVIGUER LE NAVIGATEUR.
            //
            // `net::fetch_document` est le chemin NOYAU -- wget, pip, git. Le
            // navigateur, lui, vit en anneau 3 et ouvre ses connexions par
            // cet appel systeme. Sans cette sonde, le pipeline de navigation
            // resterait vide precisement pendant qu'on navigue.
            //
            // L'URL n'existe pas ici : le noyau voit une adresse et un port,
            // pas un nom de page. On inscrit donc ce qu'on voit -- et rien de
            // plus.
            let observe = navigation_du_navigateur();
            if observe {
                nav_debute_depuis_socket(ip, port);
            }
            {
                let mut s = state.lock();
                s.erreur = 0;
                s.peer = Some((ip, port));
                s.poignee = Some((Poignee::commence(ip, port), observe));
            }
            if fd_non_bloquant(fd) {
                return -errno::EINPROGRESS;
            }
            attend_connexion(&state)
        }
    }
}

/// Fait avancer une connexion en cours ; vrai si elle l'est encore.
/// `poll`, `epoll` et chaque appel sur le socket passent ici.
fn avance_poignee(state: &Arc<SpinLock<SocketState>>) -> bool {
    let (observe, pair, issue) = {
        let mut s = state.lock();
        let Some((p, observe)) = s.poignee.as_mut() else { return false };
        let observe = *observe;
        let issue = match p.avance() {
            Avancee::EnCours => return true,
            Avancee::Ouverte(conn) => { s.conn = Some(conn); 0 }
            Avancee::Refusee => errno::ECONNREFUSED,
            Avancee::Expiree => errno::ETIMEDOUT,
        };
        s.poignee = None;
        s.erreur = issue;
        (observe, s.peer, issue)
    };
    let port = pair.map_or(0, |(_, port)| port);
    if let Some((ip, port)) = pair.filter(|_| issue == 0) {
        let ligne = crate::net::connexions::Ligne::ouvre(ip, port, true);
        state.lock().suivi = Some(ligne);
    }
    crate::kernel::fd::note_activite(cle_sortie(state));
    crate::kernel::fd::note_activite(crate::kernel::fd::cle_de(state));
    if observe {
        if issue == 0 { nav_tcp_ouvert(port) } else { nav_tcp_echoue() }
    }
    false
}

/// Le reste d'un `connect` bloquant.
fn attend_connexion(state: &Arc<SpinLock<SocketState>>) -> i64 {
    let _signalable = task::AttenteSignalable::entre();
    while avance_poignee(state) {
        if task::signal_interrompt_attente() {
            return -errno::EINTR;
        }
        task::attends_un_tick();
    }
    -core::mem::take(&mut state.lock().erreur)
}

/// Une connexion ratee dont personne n'a encore lu l'erreur : `POLLERR`.
pub fn socket_en_erreur(state: &Arc<SpinLock<SocketState>>) -> bool {
    state.lock().erreur != 0
}

// ---------------------------------------------------------------------------
// Le pipeline de navigation, vu depuis les appels systeme
// ---------------------------------------------------------------------------

/// L'appelant appartient-il au navigateur ?
///
/// Un `connect` vient de n'importe quel programme d'anneau 3. Attribuer la
/// navigation a tous ferait remonter `wget` ou un outil de paquets dans la
/// chaine du navigateur, et la fenetre Services designerait la mauvaise
/// etape.
fn navigation_du_navigateur() -> bool {
    let pid = crate::kernel::native::handle::current_pid();
    crate::kernel::navigateur::supervision::etat(pid).is_some()
}

/// Une connexion sortante commence : c'est le debut observable d'une
/// navigation, faute d'URL.
fn nav_debute_depuis_socket(ip: [u8; 4], port: u16) {
    use crate::kernel::services::navigation::{self, Etape};
    let maintenant = crate::kernel::timer::monotonic_ns();
    let mut etiquette = alloc::format!("{}.{}.{}.{}:{}", ip[0], ip[1], ip[2], ip[3], port);
    etiquette.truncate(navigation::URL_MAX);
    navigation::debute(&etiquette, maintenant);
    // Le nom a deja ete resolu ailleurs -- ou n'avait pas a l'etre : le noyau
    // recoit une adresse. On ne pretend pas avoir mesure la resolution.
    navigation::saute(Etape::Dns, "adresse fournie par l'appelant", maintenant);
    navigation::entre(Etape::Tcp, maintenant);
}

fn nav_tcp_ouvert(port: u16) {
    use crate::kernel::services::navigation::{self, Etape};
    let maintenant = crate::kernel::timer::monotonic_ns();
    navigation::reussit(Etape::Tcp, 0, maintenant);
    if port == 443 {
        // La poignee TLS se joue en anneau 3, dans le navigateur : on sait
        // qu'elle commence, on ne sait pas comment elle finit.
        navigation::entre(Etape::Tls, maintenant);
    } else {
        navigation::saute(Etape::Tls, "port en clair", maintenant);
        navigation::entre(Etape::Http, maintenant);
    }
}

fn nav_tcp_echoue() {
    use crate::kernel::services::navigation::{self, Etape};
    navigation::echoue(Etape::Tcp, crate::kernel::timer::monotonic_ns());
}

/// `bind` : n'a de sens ici que pour fixer le port source d'un socket UDP.
pub fn sys_bind(fd: i32, addr: u64, len: usize) -> i64 {
    let state = match socket_of(fd) {
        Ok(state) => state,
        Err(code) => return code,
    };
    if let Some(nom) = lit_nom_unix(addr, len) {
        if !state.lock().unix { return -errno::EAFNOSUPPORT; }
        if state.lock().unix_nom.is_some() { return -errno::EINVAL; }
        if nom_abstrait_reserve(&nom) { return -errno::EACCES; }
        let mut prise = 0;
        if nom.first().is_some_and(|&o| o != 0) {
            use core::sync::atomic::{AtomicU64, Ordering};
            static NUMERO: AtomicU64 = AtomicU64::new(1);
            prise = NUMERO.fetch_add(1, Ordering::Relaxed);
            if let Err(code) = super::file::pose_prise(&nom, prise) { return code; }
        } else if ecouteur_vivant(&AdresseLocale::Unix(nom.clone())).is_some() {
            return -errno::EADDRINUSE;
        }
        let mut s = state.lock();
        (s.unix_nom, s.prise) = (Some(nom), prise);
        return 0;
    }
    let Some((ip, port)) = read_sockaddr(addr, len) else { return -errno::EINVAL };
    let mut borrowed = state.lock();
    if borrowed.unix || borrowed.ecoute_locale.is_some() { return -errno::EINVAL; }
    borrowed.boucle = ip == BOUCLE;
    if borrowed.boucle && port != 0 && borrowed.kind == SocketKind::Tcp
        && ecouteur_vivant(&AdresseLocale::Boucle(port)).is_some() {
        return -errno::EADDRINUSE;
    }
    borrowed.local_port = if port == 0 { ephemeral_port() } else { port };
    0
}

/// Le filtre ne concerne que le service reseau du navigateur. Rendre une
/// reponse negative locale evite les retransmissions et les delais DNS.
fn filtre_ladybird(state: &Arc<SpinLock<SocketState>>, ip: Ipv4Addr, data: &[u8]) -> bool {
    let Some(fin) = super::publicites::bloquee(data) else { return false };
    let process = task::current_process();
    if process.metadata.lock().name.rsplit('/').next() != Some("RequestServer") {
        return false;
    }
    let mut reponse = data[..fin].to_vec();
    reponse[2] = 0x80 | (data[2] & 1);
    reponse[3] = 0x83; // recursion disponible, NXDOMAIN
    reponse[10..12].fill(0);
    {
        let mut s = state.lock();
        if s.coupee || s.datagrams.len() >= 128 { return true; }
        s.datagrams.push_back((ip,53,reponse));
    }
    static TOTAL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    let n = TOTAL.fetch_add(1,core::sync::atomic::Ordering::Relaxed)+1;
    if n.is_power_of_two() {
        crate::serial_println!("BOUCHAUD_LADYBIRD_PUB bloquees={}",n);
    }
    true
}


/// `sendto` / `send` / `write` sur un socket.
pub fn sys_sendto(fd: i32, buffer: u64, len: usize, flags: u32, addr: u64, addr_len: usize) -> i64 {
    if len == 0 {
        return 0;
    }
    let data = match user_read(buffer, len) {
        Some(data) => data,
        None => return -errno::EFAULT,
    };
    envoie_octets(fd, &data, flags, addr, addr_len)
}

/// `sendto`, une fois les octets deja en memoire noyau.
///
/// Separe de [`sys_sendto`] pour `sendfile` : sa source est un fichier, sa
/// destination une socket, et rien dans l'operation ne passe par l'espace
/// utilisateur.
pub fn envoie_octets(fd: i32, data: &[u8], _flags: u32, addr: u64, addr_len: usize) -> i64 {
    let len = data.len();
    if len == 0 {
        return 0;
    }
    // Une extremite de `socketpair` est un tube croise : elle n'a ni pair ni
    // adresse, et `send`/`sendall` sur elle n'est rien d'autre qu'un `write`.
    // Sans cette bifurcation, `socket_of` rendait `ENOTSOCK` — c'est-a-dire
    // qu'une paire creee avec succes refusait ensuite le moindre octet.
    if est_paire(fd) {
        return crate::kernel::abi::file::ecrit_octets(fd, data);
    }
    let state = match socket_of(fd) {
        Ok(state) => state,
        Err(code) => return code,
    };
    let kind = state.lock().kind;
    match kind {
        SocketKind::Tcp => ecrit_tcp(fd, &state, data, _flags),
        SocketKind::Udp => {
            let target = match read_sockaddr(addr, addr_len) {
                Some(value) => Some(value),
                None => state.lock().peer,
            };
            let (ip, port) = match target {
                Some(value) => value,
                None => return -errno::EDESTADDRREQ,
            };
            let source_port = {
                let mut borrowed = state.lock();
                if borrowed.local_port == 0 {
                    borrowed.local_port = ephemeral_port();
                }
                // CE SOCKET ATTEND UNE REPONSE DNS.
                //
                // C'est lui, et lui seul, dont les sondages a vide et les
                // reveils de `poll` valent la peine d'etre comptes : compter
                // sur tous les sockets UDP noierait les quelques evenements
                // qui comptent sous chaque sondage de chaque boucle.
                //
                // Les DEUX chemins d'emission le posent -- `sendto` et
                // `sendmsg` : le navigateur peut prendre l'un ou l'autre, et
                // une sonde qui ne couvre qu'une moitie ne mesure rien.
                if port == 53 {
                    borrowed.interroge_dns = true;
                }
                borrowed.local_port
            };
            if port == 53 && filtre_ladybird(&state, ip, data) {
                return data.len() as i64;
            }
            // Un datagramme ne depasse pas 65 507 octets : rien a reserver au-dela.
            if len > 65_507 {
                return -errno::EMSGSIZE;
            }
            if ip[0] == 127 || ip == crate::net::our_ip() {
                return envoie_ici(ip, source_port, port, data);
            }
            let mut packet = alloc::vec![0u8; len + 8];
            let size = match crate::net::transport::udp::build(&mut packet, source_port, port, &data) {
                Some(size) => size,
                None => return -errno::EMSGSIZE,
            };
            let parti = crate::net::send_ip(ip, crate::net::internet::ipv4::PROTO_UDP, &packet[..size]);
            if trace_dns(port, source_port) {
                crate::serial_println!(
                    "[ladybird-bouchaud] M17_UDP_TX dst={}.{}.{}.{}:{} src_port={} octets={} parti={}",
                    ip[0], ip[1], ip[2], ip[3], port, source_port, len, parti
                );
            }
            if parti {
                note_emis_udp(&state, ip, port, len);
                len as i64
            } else {
                -errno::ENETUNREACH
            }
        }
    }
}

/// Un datagramme pour cette machine : la carte ne se parle pas a elle-meme.
/// Personne n'ecoute : perdu sans erreur, comme tout datagramme.
fn envoie_ici(ip: Ipv4Addr, de: u16, vers: u16, donnees: &[u8]) -> i64 {
    /// 65 535, moins les en-tetes IP et UDP.
    const DATAGRAMME_MAX: usize = 65_507;
    if donnees.len() > DATAGRAMME_MAX {
        return -errno::EMSGSIZE;
    }
    if !livre_datagramme(ip, de, vers, donnees) {
        let (pid, uid, _) = identite_courante();
        crate::kernel::security::audit::deny(pid, uid, "udp-secrets", vers as u64);
        return -errno::EACCES;
    }
    donnees.len() as i64
}

/// Compte un datagramme parti dans `/proc/bouchaud/connexions`. La ligne
/// s'ouvre hors du verrou du socket : elle lit le nom du processus.
fn note_emis_udp(state: &Arc<SpinLock<SocketState>>, ip: Ipv4Addr, port: u16, octets: usize) {
    let connue = state.lock().suivi.as_ref().is_some_and(|l| l.vers(ip, port));
    if !connue {
        let ligne = crate::net::connexions::Ligne::ouvre(ip, port, false);
        let ancienne = state.lock().suivi.replace(ligne);
        drop(ancienne);
    }
    if let Some(suivi) = &state.lock().suivi {
        suivi.emis(octets);
    }
}

/// Recupere les datagrammes UDP destines a ce socket.
///
/// La pile ne recoit que lorsqu'on l'interroge : c'est donc ici, dans le
/// `recvfrom` de l'appelant, que les paquets sont effectivement lus sur la
/// carte. Les datagrammes qui ne nous sont pas destines sont ignores.
/// Nombre maximal de datagrammes traites en un passage.
///
/// Il ne s'agit pas d'un budget d'attente mais d'une borne de politesse : un
/// flux soutenu ne doit pas retenir l'appelant dans le noyau indefiniment. La
/// boucle s'arrete de toute facon des que l'anneau est vide.
const DATAGRAMMES_PAR_PASSAGE: u32 = 64;

/// Le port 53 est-il en cause dans ce datagramme ?
///
/// ## Pourquoi une sonde ici, et pourquoi bornee au port 53
///
/// Les sondes M16 ont ferme deux des trois hypotheses sur le blocage DNS : la
/// socket vers le resolveur est bien creee (`M16_DNS_SOCKET_OK`), et la requete
/// part reellement (`M16_DNS_TX id=57801 octets=46`). Le minuteur de
/// retransmission tire (`M16_DNS_REPEAT`), donc la boucle d'evenements vit.
/// Mais `M16_DNS_READY` n'apparait **jamais** : la socket ne se declare jamais
/// lisible, pendant cinq minutes.
///
/// Reste un seul segment sans mesure — celui qui va de la carte a la file du
/// socket. Trois issues y sont possibles et rien ne les distingue :
///
///  1. le datagramme n'arrive jamais sur la carte ;
///  2. il arrive, et `livre_datagramme` ne trouve aucun socket a qui le rendre ;
///  3. il arrive et il est rendu — et c'est alors `poll` ou le notificateur
///     qu'il faut regarder, pas le reseau.
///
/// La sonde se limite au port 53. Ce n'est pas de la prudence : c'est ce qui la
/// rend utilisable. Une trace de tout l'UDP noierait la console serie sous le
/// trafic ordinaire, et une trace qu'on ne peut pas lire ne mesure rien. Deux a
/// quatre paquets par resolution, c'est exactement le volume qu'on veut voir.
///
/// Elle est **temporaire** et disparaitra avec le defaut qu'elle sert a nommer.
fn trace_dns(port_a: u16, port_b: u16) -> bool {
    port_a == 53 || port_b == 53
}

/// Livre un datagramme a la prise qui l'attend, dans N'IMPORTE QUEL processus.
///
/// Une seule carte alimente toutes les prises : qui vide l'anneau en sort aussi
/// les trames des autres, et les jeter les perd pour de bon. Le routage ne
/// regardait que les prises du processus COURANT : avec plusieurs programmes
/// ouverts, les reponses DNS et QUIC des uns disparaissaient chez les autres.
///
/// Aucun appelant ne tient de `SocketState` : on peut donc attendre les verrous
/// un par un, au lieu de perdre un datagramme parce qu'un autre coeur
/// consultait la prise a cet instant.
///
/// Rend faux quand l'expediteur local n'a pas le droit d'atteindre la prise :
/// comme en TCP, une application installee ne parle a un service qui detient
/// `SECRETS` que s'il s'est lui-meme adresse a elle (`connect`).
fn livre_datagramme(source: Ipv4Addr, de: u16, vers: u16, donnees: &[u8]) -> bool {
    let local = source[0] == 127;
    let interne = local || source == crate::net::our_ip();
    let prises: Vec<Arc<SpinLock<SocketState>>> =
        PRISES_UDP.lock().iter().filter_map(|p| p.upgrade()).collect();
    // Une prise connectee a la source l'emporte sur une prise simplement liee,
    // comme le veut la specification des sockets.
    let mut lie = None;
    let mut connecte = None;
    for prise in &prises {
        let (port, pair, boucle, coupee) = {
            let etat = prise.lock();
            (etat.local_port, etat.peer, etat.boucle, etat.coupee)
        };
        // Liee a 127.0.0.1, une prise n'entend que cette machine. Coupee, elle
        // n'entend plus rien, meme si un appel en cours la tient encore.
        if coupee || port != vers || (boucle && !local) {
            continue;
        }
        match pair {
            Some((ip, port)) if ip == source && port == de => {
                connecte = Some(prise);
                break;
            }
            Some(_) => {}
            None => lie = lie.or(Some(prise)),
        }
    }

    let trace = trace_dns(de, vers);
    let suivi = crate::net::sonde_dns::concerne(de, vers);
    let Some(destination) = connecte.or(lie) else {
        if trace {
            crate::serial_println!(
                "[ladybird-bouchaud] M17_UDP_SANS_DESTINATAIRE src={}.{}.{}.{}:{} vers_port={} octets={}",
                source[0], source[1], source[2], source[3],
                de, vers, donnees.len()
            );
        }
        return true;
    };
    if interne && connecte.is_none() && destination.lock().secrets && sans_secrets() {
        return false;
    }
    if suivi {
        crate::net::sonde_dns::note(crate::net::sonde_dns::Barreau::SocketTrouve);
    }
    {
        let mut etat = destination.lock();
        // Relu ici : le retrait a pu passer depuis le choix de la prise.
        if etat.coupee || etat.datagrams.len() >= DATAGRAMMES_EN_ATTENTE {
            return true;
        }
        etat.datagrams.push_back((source, de, donnees.to_vec()));
        if let Some(suivi) = etat.suivi.as_ref().filter(|s| s.vers(source, de)) {
            suivi.recu(donnees.len());
        }
    }
    if de == 53 {
        crate::net::connexions::apprend(donnees);
    }
    if suivi {
        crate::net::sonde_dns::note(crate::net::sonde_dns::Barreau::SocketLivre);
    }
    if trace {
        crate::serial_println!(
            "[ladybird-bouchaud] M17_UDP_LIVRE src={}.{}.{}.{}:{} vers_port={} octets={} connecte={}",
            source[0], source[1], source[2], source[3],
            de, vers, donnees.len(), connecte.is_some()
        );
    }
    // Le destinataire dort peut-etre dans un autre processus.
    crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(destination));
    true
}

/// Vide l'anneau de reception et route ce qu'il contient.
///
/// `poll_ip` est **non bloquant** : lorsqu'il rend `None`, l'anneau est vide a
/// cet instant. Le rappeler des milliers de fois ne peut donc rien faire
/// arriver — c'etait la boucle a plein processeur observee pendant l'attente
/// d'une reponse DNS, et le motif pour lequel un `recvfrom` bloquant coutait
/// cinq secondes de cœur au lieu de cinq secondes de sommeil.
fn pump_udp(state: &Arc<SpinLock<SocketState>>) {
    if state.lock().local_port == 0 {
        return;
    }
    let mut payload = [0u8; 2048];
    for _ in 0..DATAGRAMMES_PAR_PASSAGE {
        let received = crate::net::poll_ip(
            crate::net::internet::ipv4::PROTO_UDP,
            None,
            &mut payload,
        );
        let (source, size) = match received {
            Some(value) => value,
            None => break,
        };
        let header = match crate::net::transport::udp::parse(&payload[..size]) {
            Some(header) => header,
            None => continue,
        };
        let start = header.payload_off;
        let end = start + header.payload_len;
        // Venue du reseau, une source 127.x est une usurpation.
        if end <= size && source[0] != 127 {
            livre_datagramme(source, header.src_port, header.dst_port, &payload[start..end]);
        }
    }
}

/// Section courte de la pile inet historique : l'operation fournie ne dort
/// jamais, et tout ce qu'elle touche a son verrou propre -- l'etat du socket
/// (`SocketState`), la file des paquets routes, l'anneau RX et le cache ARP
/// (`VERROU_RECEPTION`), l'anneau TX (`ANNEAU_TX`).
///
/// C'etait `avec_domaine_reseau`, la frontiere ou le gros verrou etait pris
/// (C8) puis seulement attribue (lot B7). Le verrou n'existe plus
/// (BOUCHAUD_BKL_SUPPRIME_V1) ; reste le contrat, et un seul endroit pour le
/// lire.
#[inline]
fn section_reseau<R>(operation: impl FnOnce() -> R) -> R {
    operation()
}

/// `recvfrom` / `recv` / `read` sur un socket.
pub fn sys_recvfrom(fd: i32, buffer: u64, len: usize, flags: u32, addr: u64, addr_len: u64) -> i64 {
    let lus = recoit_octets(fd, buffer, len, flags, addr, addr_len);
    if flags & MSG_PEEK != 0 {
        return lus; // rien n'a ete retire : aucun front a annoncer
    }
    // Ce qui arrivera apres cette lecture est un front (EPOLLET).
    if let Ok(state) = socket_of(fd) {
        crate::kernel::fd::note_activite(crate::kernel::fd::cle_de(&state));
    }
    lus
}

/// `MSG_PEEK` sur une paire : copie sans retirer, et laisse en place les
/// descripteurs attaches. Meme attente et meme plafond que `lit_octets`.
fn regarde_paire(fd: i32, buffer: u64, len: usize, non_bloquant: bool) -> i64 {
    let process = task::current_process();
    let entrant = match process.files.lock().get(fd).map(|d| d.kind.clone()) {
        Some(FdKind::SocketPair(entrant, _)) => entrant,
        _ => return -errno::EBADF,
    };
    let echeance = crate::kernel::timer::monotonic_ns().saturating_add(2_000_000_000);
    let data: Vec<u8> = loop {
        let ticket = crate::kernel::fd::readiness_ticket();
        {
            let canal = entrant.lock();
            if !canal.octets.is_empty() {
                break canal.octets.iter().take(len).copied().collect();
            }
            if canal.ecrivains == 0 {
                return 0;
            }
        }
        if non_bloquant || crate::kernel::timer::monotonic_ns() >= echeance {
            return -errno::EAGAIN;
        }
        crate::kernel::fd::wait_readiness(ticket, Some(echeance));
    };
    if user_write(buffer, &data) { data.len() as i64 } else { -errno::EFAULT }
}

fn recoit_octets(fd: i32, buffer: u64, len: usize, flags: u32, addr: u64, addr_len: u64) -> i64 {
    if len == 0 {
        return 0;
    }
    let apercu = flags & MSG_PEEK != 0;
    // Symetrique de `sys_sendto` : lire sur une paire, c'est `read`. Aucune
    // adresse d'expediteur n'est ecrite — une paire est anonyme des deux
    // cotes, et Linux ne remplit rien non plus.
    if est_paire(fd) {
        // `MSG_DONTWAIT` est local a cet appel. Il ne faut surtout pas poser
        // `O_NONBLOCK` temporairement sur le descripteur : les autres fils
        // verraient alors un etat qui ne leur appartient pas.
        //
        // L'INTENTION EST DONC PORTEE, ET NON PLUS DEVINEE.
        //
        // Ce chemin TESTAIT le tampon avant d'entrer dans `sys_read`, et ce
        // test devait etre atomique vis-a-vis des autres taches : sans cela, un
        // autre coeur vidant le tampon entre le test et l'entree faisait
        // bloquer deux secondes une lecture declaree non bloquante. C'est le
        // gros verrou qui donnait cette atomicite -- et c'etait la derniere
        // raison pour laquelle `RECVFROM` restait hors de `SANS_BKL` alors que
        // `READ`, qu'il appelle, y est depuis le lot c1.
        //
        // `lit_octets` prend l'intention en parametre. Il n'y a plus de fenetre
        // entre deux decisions, parce qu'il n'y a plus qu'une decision -- et
        // donc plus rien a serialiser.
        let non_bloquant = fd_non_bloquant(fd) || flags & MSG_DONTWAIT != 0;
        let lu = if apercu {
            regarde_paire(fd, buffer, len, non_bloquant)
        } else {
            crate::kernel::abi::file::lit_octets(fd, buffer, len, non_bloquant)
        };
        if lu >= 0 && addr_len != 0 {
            user_write(addr_len, &0u32.to_le_bytes());
        }
        let _ = addr;
        return lu;
    }
    let state = match socket_of(fd) {
        Ok(state) => state,
        Err(code) => return code,
    };
    let (kind, nonblocking) = {
        let borrowed = state.lock();
        (
            borrowed.kind,
            fd_non_bloquant(fd) || flags & MSG_DONTWAIT != 0,
        )
    };

    match kind {
        SocketKind::Tcp => {
            // Attente bloquante : sur le temps, et en rendant le processeur.
            //
            // `conn.fill(1)` faisait cela SOUS le verrou du socket et sans
            // jamais ceder : jusqu'a trois secondes de gros verrou tenu, la
            // meme panne de vivacite que l'attente ARP corrigee dans ce lot.
            // Un verrou tournant interdit de dormir ; on adopte donc la forme
            // que la branche UDP emploie deja juste en dessous -- pomper sous
            // le verrou, attendre dehors.
            //
            // Une lecture bloquante attend jusqu'aux donnees, a la fermeture, a
            // un signal ou au delai demande par `SO_RCVTIMEO`. Elle rendait 0
            // apres trois secondes de silence : une fausse fin de connexion,
            // qui coupait un `git clone` pendant que le serveur preparait.
            if avance_poignee(&state) {
                if nonblocking { return -errno::EAGAIN; }
                let issue = attend_connexion(&state);
                if issue != 0 { return issue; }
            }
            let _signalable = task::AttenteSignalable::entre();
            let mut tours_vides = 0u32;
            let patience = state.lock().patience_lecture_ms;
            let debut = crate::kernel::timer::monotonic_ms();
            loop {
                let pret = section_reseau(|| {
                    let mut borrowed = state.lock();
                    let conn = match borrowed.conn.as_mut() {
                        Some(conn) => conn,
                        None => return Err(-errno::ENOTCONN),
                    };
                    // Pomper aussi quand il reste a lire : attendre le tampon
                    // vide laissait l'anneau deborder pendant la lecture.
                    if conn.rx().len() < crate::net::transport::reception::FENETRE / 4 && !conn.peer_fin && !conn.closed {
                        conn.pump(50_000);
                    }
                    if !conn.rx().is_empty() {
                        Ok(Some(if apercu { conn.rx()[..len.min(conn.rx().len())].to_vec() } else { conn.take(len) }))
                    } else if conn.abandonnee {
                        // BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : un pair qui n'a
                        // plus rien acquitte apres tous les renvois n'a pas
                        // FERME -- la connexion est perdue. Une fin de flux
                        // ferait croire a une reponse complete.
                        Err(-errno::ETIMEDOUT)
                    } else if conn.peer_fin || conn.closed {
                        Err(0)
                    } else {
                        Ok(None)
                    }
                });

                let pret = match pret {
                    Ok(pret) => pret,
                    Err(code) => return code,
                };

                if let Some(data) = pret {
                    let read = data.len();
                    if !apercu {
                        if let Some(suivi) = &state.lock().suivi { suivi.recu(read); }
                    }
                    return if user_write(buffer, &data) {
                        read as i64
                    } else {
                        -errno::EFAULT
                    };
                }
                if nonblocking {
                    return -errno::EAGAIN;
                }
                if patience != 0 && crate::kernel::timer::monotonic_ms().saturating_sub(debut) >= patience {
                    return -errno::EAGAIN;
                }
                if task::signal_interrompt_attente() {
                    return -errno::EINTR;
                }
                task::attends_io_adaptatif(&mut tours_vides);
            }
        }
        SocketKind::Udp => {
            if state.lock().datagrams.is_empty() {
                section_reseau(|| pump_udp(&state))
            }
            // Attente bloquante : sur le temps, et en rendant le processeur.
            //
            // La version precedente comptait des tours de boucle — trois
            // millions — ce qui revenait a attendre une duree que personne
            // n'avait choisie, en brulant un cœur pendant ce temps. Entre deux
            // sondages on laisse tourner les autres taches puis on dort jusqu'a
            // une interruption. Comme en TCP, l'attente n'a de fin que
            // `SO_RCVTIMEO` ou un signal : un serveur local attend des heures.
            if !nonblocking && state.lock().datagrams.is_empty() {
                let _signalable = task::AttenteSignalable::entre();
                let patience = state.lock().patience_lecture_ms;
                let debut = crate::kernel::timer::monotonic_ms();
                while state.lock().datagrams.is_empty() {
                    if state.lock().coupee { return 0; }
                    if patience != 0 && crate::kernel::timer::monotonic_ms().saturating_sub(debut) >= patience {
                        break;
                    }
                    if task::signal_interrompt_attente() {
                        return -errno::EINTR;
                    }
                    // Une autre tache a pu remplir l'anneau : re-sonder avant
                    // de dormir, sinon le reveil logiciel est perdu jusqu'a la
                    // prochaine interruption materielle. Meme raison que dans
                    // `sys_poll`.
                    task::attends_un_tick();
                    section_reseau(|| pump_udp(&state))
                }
            }
            // BOUCHAUD_UDP_DANS_L_ORDRE_V1 : le plus ancien d'abord. La file se
            // vidait par la fin, et une rafale QUIC arrivait a l'envers.
            let datagram = {
                let mut etat = state.lock();
                if apercu { etat.datagrams.front().cloned() } else { etat.datagrams.pop_front() }
            };
            let attend_dns = state.lock().interroge_dns;
            match datagram {
                // Fin du flux, comme en TCP.
                None if state.lock().coupee => 0,
                None => {
                    if attend_dns {
                        crate::net::sonde_dns::note(
                            crate::net::sonde_dns::Barreau::RecvVide,
                        );
                    }
                    -errno::EAGAIN
                }
                Some((source, port, data)) => {
                    if attend_dns || port == 53 {
                        crate::net::sonde_dns::note(
                            crate::net::sonde_dns::Barreau::RecvSucces,
                        );
                    }
                    let size = core::cmp::min(len, data.len());
                    if !user_write(buffer, &data[..size]) {
                        return -errno::EFAULT;
                    }
                    write_sockaddr(addr, addr_len, source, port);
                    size as i64
                }
            }
        }
    }
}

/// Champs de `struct msghdr`, en octets.
const MSG_NAME: u64 = 0;
const MSG_NAMELEN: u64 = 8;
const MSG_IOV: u64 = 16;
const MSG_IOVLEN: u64 = 24;
const MSG_CONTROL: u64 = 32;
const MSG_CONTROLLEN: u64 = 40;
/// `MSG_CTRUNC` : des descripteurs ont ete perdus, faute de place.
const MSG_CTRUNC: u32 = 8;
const MSG_FLAGS: u64 = 48;

const SOL_SOCKET: u32 = 1;
const SCM_RIGHTS: u32 = 1;

/// En-tete d'un message de controle : `{ len: u64, level: i32, type: i32 }`.
const CMSG_ENTETE: usize = 16;

/// Lit les descripteurs qu'un `sendmsg` veut faire passer.
///
/// `SCM_RIGHTS` est la seule facon pour deux processus de se partager autre
/// chose que des octets : un tampon anonyme, une extremite de socket, un
/// fichier deja ouvert. L'architecture multi-processus d'un moteur web repose
/// entierement la-dessus — sans elle, chaque processus devrait tout recopier.
fn lit_descripteurs_envoyes(msghdr: u64) -> Vec<i32> {
    let mut fds = Vec::new();
    let controle = match crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_CONTROL)) {
        Some(adresse) if adresse != 0 => adresse,
        _ => return fds,
    };
    let longueur = crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_CONTROLLEN))
        .unwrap_or(0).min(65536) as usize; // Linux refuse aussi un controle demesure
    if longueur < CMSG_ENTETE {
        return fds;
    }

    let mut position = 0usize;
    while position + CMSG_ENTETE <= longueur {
        let base = controle.wrapping_add(position as u64);
        let taille = match crate::kernel::abi::user_read_u64(base) {
            Some(valeur) => valeur as usize,
            None => break,
        };
        if taille < CMSG_ENTETE || taille > longueur - position {
            break;
        }
        let niveau = crate::kernel::abi::user_read(base.wrapping_add(8), 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .unwrap_or(0);
        let genre = crate::kernel::abi::user_read(base.wrapping_add(12), 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .unwrap_or(0);

        if niveau == SOL_SOCKET && genre == SCM_RIGHTS {
            let mut decalage = CMSG_ENTETE;
            while decalage + 4 <= taille {
                if let Some(brut) = crate::kernel::abi::user_read(
                    base.wrapping_add(decalage as u64), 4) {
                    fds.push(i32::from_le_bytes([brut[0], brut[1], brut[2], brut[3]]));
                }
                decalage += 4;
            }
        }
        // Alignement sur huit octets, comme le veut `CMSG_NXTHDR`.
        position += (taille + 7) & !7;
    }
    fds
}

// P17_SCM_RIGHTS_BOUNDED_RECEIVE
fn capacite_descripteurs_recus(msghdr: u64) -> usize {
    let controle = match crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_CONTROL)) {
        Some(adresse) if adresse != 0 => adresse,
        _ => return 0,
    };
    let _ = controle;
    let disponible = crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_CONTROLLEN))
        .unwrap_or(0) as usize;
    if disponible < CMSG_ENTETE + 4 {
        0
    } else {
        (disponible - CMSG_ENTETE) / 4
    }
}

/// Ecrit dans le `msghdr` les descripteurs recus. Rend le nombre ecrit.
fn ecrit_descripteurs_recus(msghdr: u64, fds: &[i32]) -> usize {
    if fds.is_empty() {
        let _ = user_write(msghdr.wrapping_add(MSG_CONTROLLEN), &0u64.to_le_bytes());
        return 0;
    }
    let controle = match crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_CONTROL)) {
        Some(adresse) if adresse != 0 => adresse,
        _ => return 0,
    };
    let disponible = crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_CONTROLLEN))
        .unwrap_or(0) as usize;

    // On n'ecrit que ce qui tient : l'appelant a dimensionne son tampon, et
    // deborder ecraserait sa pile.
    let tiennent = if disponible < CMSG_ENTETE + 4 {
        0
    } else {
        core::cmp::min(fds.len(), (disponible - CMSG_ENTETE) / 4)
    };
    if tiennent == 0 {
        let _ = user_write(msghdr.wrapping_add(MSG_CONTROLLEN), &0u64.to_le_bytes());
        // `MSG_CTRUNC` : le recepteur doit savoir qu'il a perdu des
        // descripteurs, sinon il attendrait indefiniment ce qui n'arrivera pas.
        let _ = user_write(msghdr.wrapping_add(MSG_FLAGS), &8u32.to_le_bytes());
        return 0;
    }

    let taille = CMSG_ENTETE + tiennent * 4;
    let _ = user_write(controle, &(taille as u64).to_le_bytes());
    let _ = user_write(controle.wrapping_add(8), &SOL_SOCKET.to_le_bytes());
    let _ = user_write(controle.wrapping_add(12), &SCM_RIGHTS.to_le_bytes());
    for (index, fd) in fds.iter().take(tiennent).enumerate() {
        let _ = user_write(controle.wrapping_add(CMSG_ENTETE as u64).wrapping_add((index * 4) as u64),
                           &fd.to_le_bytes());
    }
    let _ = user_write(msghdr.wrapping_add(MSG_CONTROLLEN), &(taille as u64).to_le_bytes());
    if tiennent < fds.len() {
        let _ = user_write(msghdr.wrapping_add(MSG_FLAGS), &8u32.to_le_bytes());
    }
    tiennent
}

/// Lit les `iovec` d'un `msghdr` : (adresse, longueur) pour chacun.
fn read_iovecs(msghdr: u64) -> Option<Vec<(u64, usize)>> {
    let iov = crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_IOV))?;
    let count = crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_IOVLEN))? as usize;
    let mut out = Vec::new();
    for index in 0..count.min(super::file::IOV_MAX) {
        let base = crate::kernel::abi::user_read_u64(iov.wrapping_add((index * 16) as u64))?;
        let len = crate::kernel::abi::user_read_u64(iov.wrapping_add((index * 16) as u64).wrapping_add(8))? as usize;
        out.push((base, len));
    }
    Some(out)
}

/// `sendmsg` : rassemble les `iovec` puis emet en une fois.
///
/// C'est la forme qu'emploie le resolveur de musl ; ne pas la fournir suffit a
/// faire echouer toute resolution de nom, alors meme que `sendto` fonctionne.
pub fn sys_sendmsg(fd: i32, msghdr: u64, flags: u32) -> i64 {
    let iovecs = match read_iovecs(msghdr) {
        Some(list) => list,
        None => return -errno::EFAULT,
    };
    let name = crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_NAME)).unwrap_or(0);
    let namelen = crate::kernel::abi::user_read(msghdr.wrapping_add(MSG_NAMELEN), 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .unwrap_or(0);

    let mut payload = Vec::new();
    for (base, len) in iovecs {
        if len == 0 {
            continue;
        }
        match user_read(base, len) {
            Some(chunk) => {
                // La taille totale vient du programme : refusable.
                if payload.try_reserve(chunk.len()).is_err() {
                    return -errno::ENOMEM;
                }
                payload.extend_from_slice(&chunk);
            }
            None => return -errno::EFAULT,
        }
    }
    // P17_SCM_RIGHTS_ATOMIC_SEND
    //
    // Les droits et les octets d'un meme sendmsg sont publies sous le meme
    // verrou. La version precedente pouvait rendre visibles les FileDesc avant
    // leur corps, ce qui desynchronisait LibIPC.
    let a_passer = lit_descripteurs_envoyes(msghdr);
    let process = task::current_process();
    let sortant = match process.files.lock().get(fd).map(|d| d.kind.clone()) {
        Some(FdKind::SocketPair(_, sortant)) => Some(sortant),
        _ => None,
    };

    if !a_passer.is_empty() && sortant.is_none() {
        return -errno::EINVAL;
    }

    let mut droits_a_passer: Vec<FileDesc> = Vec::new();
    for fd_source in &a_passer {
        let copie = process.files.lock().get(*fd_source).cloned();
        match copie {
            Some(desc) => droits_a_passer.push(desc),
            None => return -errno::EBADF,
        }
    }

    if let Some(canal) = sortant {
        if payload.is_empty() {
            return if droits_a_passer.is_empty() { 0 } else { -errno::EINVAL };
        }

        let non_bloquant = fd_non_bloquant(fd) || flags & MSG_DONTWAIT != 0;
        let echeance = crate::kernel::timer::monotonic_ns()
            .saturating_add(5_000_000_000);

        loop {
            let ticket = crate::kernel::fd::readiness_ticket();
            {
                let mut ch = canal.lock();
                if ch.lecteurs == 0 {
                    return -errno::EPIPE;
                }
                let place = ch.place();
                if place != 0 {
                    let ecrits = core::cmp::min(place, payload.len());
                    ch.depose(&payload[..ecrits], core::mem::take(&mut droits_a_passer));
                    drop(ch);
                    crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&canal));
                    return ecrits as i64;
                }
            }

            if non_bloquant {
                return -errno::EAGAIN;
            }
            if crate::kernel::timer::monotonic_ns() >= echeance {
                return -errno::EAGAIN;
            }
            crate::kernel::fd::wait_readiness(ticket, Some(echeance));
        }
    }

    if payload.is_empty() {
        return 0;
    }
    if payload.is_empty() {
        return 0;
    }

    // On repasse par `sendto`, qui connait deja les deux protocoles. Le tampon
    // rassemble est ecrit dans une zone temporaire de l'espace utilisateur ?
    // Non : `sendto` relit depuis l'utilisateur. On appelle donc directement la
    // couche d'emission avec les octets deja en main.
    send_bytes(fd, &payload, name, namelen, flags)
}

/// Emission d'un tampon deja copie depuis l'espace utilisateur.
fn send_bytes(fd: i32, data: &[u8], addr: u64, addr_len: usize, _flags: u32) -> i64 {
    let state = match socket_of(fd) {
        Ok(state) => state,
        Err(code) => return code,
    };
    let kind = state.lock().kind;
    match kind {
        SocketKind::Tcp => ecrit_tcp(fd, &state, data, _flags),
        SocketKind::Udp => {
            let target = match read_sockaddr(addr, addr_len) {
                Some(value) => Some(value),
                None => state.lock().peer,
            };
            let (ip, port) = match target {
                Some(value) => value,
                None => return -errno::EDESTADDRREQ,
            };
            let source_port = {
                let mut borrowed = state.lock();
                if borrowed.local_port == 0 {
                    borrowed.local_port = ephemeral_port();
                }
                // CE SOCKET ATTEND UNE REPONSE DNS.
                //
                // C'est lui, et lui seul, dont les sondages a vide et les
                // reveils de `poll` valent la peine d'etre comptes : compter
                // sur tous les sockets UDP noierait les quelques evenements
                // qui comptent sous chaque sondage de chaque boucle.
                //
                // Les DEUX chemins d'emission le posent -- `sendto` et
                // `sendmsg` : le navigateur peut prendre l'un ou l'autre, et
                // une sonde qui ne couvre qu'une moitie ne mesure rien.
                if port == 53 {
                    borrowed.interroge_dns = true;
                }
                borrowed.local_port
            };
            if port == 53 && filtre_ladybird(&state, ip, data) {
                return data.len() as i64;
            }
            let mut packet = alloc::vec![0u8; data.len() + 8];
            let size = match crate::net::transport::udp::build(&mut packet, source_port, port, data) {
                Some(size) => size,
                None => return -errno::EMSGSIZE,
            };
            if crate::net::send_ip(ip, crate::net::internet::ipv4::PROTO_UDP, &packet[..size]) {
                note_emis_udp(&state, ip, port, data.len());
                data.len() as i64
            } else {
                -errno::ENETUNREACH
            }
        }
    }
}

/// Patience d'une ecriture BLOQUANTE sans aucun acquittement du pair.
const ECRITURE_TCP_PATIENCE_MS: u64 = 30_000;

/// Ecrit sur une socket TCP (`sendto`, `sendmsg`, `write`).
///
/// BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : `TcpConn::ecrit` met chaque segment en
/// file AVANT de l'emettre, pour pouvoir le renvoyer. La file est bornee
/// (64 segments) : quand elle est pleine, une socket non bloquante rend une
/// ecriture partielle ou `EAGAIN` -- comme Linux --, et une socket bloquante
/// attend un acquittement en rendant le processeur, verrou de la socket
/// relache. L'ancien chemin ne pouvait jamais etre plein : il n'enregistrait
/// rien, et c'est pour cela qu'il perdait.
fn ecrit_tcp(fd: i32, state: &Arc<SpinLock<SocketState>>, data: &[u8], flags: u32) -> i64 {
    let non_bloquant =
        flags & MSG_DONTWAIT != 0 || fd_non_bloquant(fd);
    if avance_poignee(state) {
        if non_bloquant { return -errno::EAGAIN; }
        let issue = attend_connexion(state);
        if issue != 0 { return issue; }
    }
    let mut total = 0usize;
    let mut progres_ms = crate::kernel::timer::monotonic_ms();
    loop {
        let (n, ferme, abandonnee) = {
            let mut borrowed = state.lock();
            match borrowed.conn.as_mut() {
                Some(conn) => {
                    let n = conn.ecrit(&data[total..]);
                    let etat = (n, conn.closed, conn.abandonnee);
                    if let Some(suivi) = &borrowed.suivi { suivi.emis(n); }
                    etat
                }
                None => return -errno::ENOTCONN,
            }
        };
        total += n;
        if total >= data.len() {
            return total as i64;
        }
        if ferme {
            let erreur = if abandonnee { -errno::ETIMEDOUT } else { -errno::EPIPE };
            return if total > 0 { total as i64 } else { erreur };
        }
        if non_bloquant {
            crate::kernel::fd::note_activite(cle_sortie(state));
            return if total > 0 { total as i64 } else { -errno::EAGAIN };
        }
        let maintenant = crate::kernel::timer::monotonic_ms();
        if n != 0 {
            progres_ms = maintenant;
        } else if maintenant.saturating_sub(progres_ms) >= ECRITURE_TCP_PATIENCE_MS {
            return if total > 0 { total as i64 } else { -errno::ETIMEDOUT };
        }
        crate::net::attente_cedante();
    }
}

/// Une socket TCP accepte-t-elle une ecriture maintenant ? (`POLLOUT`)
pub fn socket_inscriptible(state: &Arc<SpinLock<SocketState>>) -> bool {
    if avance_poignee(state) {
        return false;
    }
    let mut borrowed = state.lock();
    match borrowed.conn.as_mut() {
        Some(conn) => {
            if !conn.peut_ecrire() {
                // Un passage de pompe : les ACK arrives liberent la file.
                conn.pump(20_000);
            }
            conn.peut_ecrire()
        }
        // UDP, ou TCP pas encore connecte : rien ne retient l'ecriture.
        None => true,
    }
}

/// `recvmsg` : recoit dans le premier `iovec` assez grand.
pub fn sys_recvmsg(fd: i32, msghdr: u64, flags: u32) -> i64 {
    let iovecs = match read_iovecs(msghdr) {
        Some(list) => list,
        None => return -errno::EFAULT,
    };
    let (base, len) = match iovecs.iter().find(|(_, len)| *len > 0) {
        Some(value) => *value,
        None => return 0,
    };
    let name = crate::kernel::abi::user_read_u64(msghdr.wrapping_add(MSG_NAME)).unwrap_or(0);

    // BOUCHAUD_SCM_RECEPTION_ATOMIQUE_V1
    // Un sendmsg publie ses droits et ses octets ensemble. Le recvmsg doit
    // aussi les retirer ensemble : si un envoi arrive entre le retrait des
    // droits et sys_recvfrom, celui-ci prend les octets SANS les droits.
    // L'appel suivant trouvait alors des droits seuls et rendait 0, un faux
    // EOF pour LibIPC alors que le pair vivait encore.
    let process = task::current_process();
    let entrant = match process.files.lock().get(fd).map(|d| d.kind.clone()) {
        Some(FdKind::SocketPair(entrant, _)) => Some(entrant),
        _ => None,
    };
    if let Some(canal) = &entrant {
        // Meme attente que pour les octets : le pair n'a peut-etre pas encore
        // eu la main. Sans elle, le premier `recvmsg` bloquant d'un dialogue
        // echoue. `MSG_DONTWAIT`, lui, interdit explicitement cette attente et
        // doit conduire a `EAGAIN` immediatement si le canal est vide.
        let bloquant = !fd_non_bloquant(fd)
            && flags & MSG_DONTWAIT == 0;
        if bloquant && canal.lock().octets.is_empty() {
            let echeance = crate::kernel::timer::ticks()
                + crate::kernel::timer::ms_to_ticks(2000);
            while canal.lock().octets.is_empty()
                && crate::kernel::timer::ticks() < echeance
            {
                task::attends_un_tick();
            }
        }
    }
    if entrant.is_some() && flags & MSG_PEEK != 0 {
        ecrit_descripteurs_recus(msghdr, &[]);
        let non_bloquant = fd_non_bloquant(fd) || flags & MSG_DONTWAIT != 0;
        return regarde_paire(fd, base, len, non_bloquant);
    }
    if let Some(canal) = entrant {
        let non_bloquant = fd_non_bloquant(fd) || flags & MSG_DONTWAIT != 0;
        let capacite = capacite_descripteurs_recus(msghdr);
        // Meme attente et meme plafond que lit_octets, appele auparavant
        // par sys_recvfrom. La disponibilite et les deux retraits sont
        // maintenant decides sous le MEME verrou du canal.
        let echeance = crate::kernel::timer::monotonic_ns().saturating_add(2_000_000_000);
        let (data, recus): (Vec<u8>, Vec<FileDesc>) = loop {
            let ticket = crate::kernel::fd::readiness_ticket();
            {
                let mut ch = canal.lock();
                if !ch.octets.is_empty() {
                    break ch.retire(len);
                }
            }
            if non_bloquant || crate::kernel::timer::monotonic_ns() >= echeance {
                return -errno::EAGAIN;
            }
            crate::kernel::fd::wait_readiness(ticket, Some(echeance));
        };
        crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&canal));
        if !user_write(base, &data) {
            // Les droits recus meurent ici : peut-etre la derniere extremite
            // d'un tube (BOUCHAUD_EOF_HORS_CLOSE_V1).
            crate::kernel::fd::ferme_hors_verrou(recus);
            return -errno::EFAULT;
        }
        // P17_SCM_RIGHTS_BOUNDED_DRAIN : ne pas installer plus de droits que le
        // tampon de controle peut en rendre. Le reste se ferme, et `MSG_CTRUNC`
        // le dit, comme sous Linux.
        let mut recus = recus;
        let perdus = recus.split_off(core::cmp::min(capacite, recus.len()));
        let tronque = !perdus.is_empty();
        crate::kernel::fd::ferme_hors_verrou(perdus);
        let attendus = recus.len();
        let mut installes: Vec<i32> = Vec::new();
        for mut desc in recus {
            desc.cloexec = flags & MSG_CMSG_CLOEXEC != 0;
            let numero = process.files.installe(desc);
            if numero >= 0 {
                installes.push(numero);
            }
        }
        ecrit_descripteurs_recus(msghdr, &installes);
        let drapeaux = if tronque || installes.len() < attendus { MSG_CTRUNC } else { 0 };
        let _ = user_write(msghdr.wrapping_add(MSG_FLAGS), &drapeaux.to_le_bytes());
        if name != 0 {
            user_write(msghdr.wrapping_add(MSG_NAMELEN), &16u32.to_le_bytes());
        }
        return data.len() as i64;
    }
    ecrit_descripteurs_recus(msghdr, &[]);

    let received = sys_recvfrom(fd, base, len, flags, name, 0);
    if received >= 0 && name != 0 {
        // `msg_namelen` doit refleter la taille reellement ecrite.
        user_write(msghdr.wrapping_add(MSG_NAMELEN), &16u32.to_le_bytes());
    }
    received
}

/// `shutdown` : ferme la connexion sans liberer le descripteur.
pub fn sys_shutdown(fd: i32, _how: u32) -> i64 {
    let state = match socket_of(fd) {
        Ok(state) => state,
        Err(code) => return code,
    };
    let mut borrowed = state.lock();
    if let Some(conn) = borrowed.conn.as_mut() {
        conn.close();
    }
    borrowed.eof = true;
    0
}

/// Linux rend la longueur complete meme quand le tampon est trop court.
/// Seul un chemin est termine par NUL. Un nom abstrait est binaire.
fn ecrit_nom_unix(addr: u64, len_addr: u64, nom: &[u8]) -> i64 {
    let Some(taille) = user_read(len_addr, 4) else { return -errno::EFAULT };
    let capacite = i32::from_ne_bytes([taille[0], taille[1], taille[2], taille[3]]);
    if capacite < 0 || nom.len() > 108 {
        return -errno::EINVAL;
    }
    // Un chemin occupant tout sun_path peut exiger un octet de plus au retour.
    let mut buf = [0u8; 2 + 108 + 1];
    buf[..2].copy_from_slice(&(AF_UNIX as u16).to_ne_bytes());
    buf[2..2 + nom.len()].copy_from_slice(nom);
    let n = 2 + nom.len() + usize::from(!nom.is_empty() && nom[0] != 0);
    let copie = n.min(capacite as usize);
    if !user_write(len_addr, &(n as u32).to_ne_bytes())
        || (copie != 0 && !user_write(addr, &buf[..copie]))
    {
        return -errno::EFAULT;
    }
    0
}

/// `getsockname` / `getpeername`.
pub fn sys_getsockname(fd: i32, addr: u64, len_addr: u64, peer: bool) -> i64 {
    // Une paire est anonyme : Linux rend une `sockaddr_un` reduite a sa
    // famille, longueur deux. Rendre `ENOTSOCK` ferait croire a l'appelant
    // qu'il ne tient pas un socket, ce qui est faux et le fait renoncer.
    let paire = {
        let process = task::current_process();
        let table = process.files.lock();
        match table.get(fd).map(|d| &d.kind) {
            Some(FdKind::SocketPair(_, sortie)) => Some(sortie.clone()),
            _ => None,
        }
    };
    if let Some(sortie) = paire {
        let ports = sortie.lock().ports_boucle;
        if let Some((local, distant)) = ports {
            return if write_sockaddr(addr, len_addr, BOUCLE, if peer { distant } else { local }) {
                0
            } else { -errno::EFAULT };
        }
        return ecrit_nom_unix(addr, len_addr, &[]);
    }
    let state = match socket_of(fd) {
        Ok(state) => state,
        Err(code) => return code,
    };
    let borrowed = state.lock();
    if borrowed.unix {
        if peer {
            return -errno::ENOTCONN;
        }
        let nom = borrowed.unix_nom.clone().unwrap_or_default();
        drop(borrowed);
        return ecrit_nom_unix(addr, len_addr, &nom);
    }
    let (ip, port) = if peer {
        match borrowed.peer {
            Some(value) => value,
            None => return -errno::ENOTCONN,
        }
    } else {
        (if borrowed.boucle { BOUCLE } else { crate::net::our_ip() }, borrowed.local_port)
    };
    if write_sockaddr(addr, len_addr, ip, port) { 0 } else { -errno::EFAULT }
}

/// `setsockopt` : accepte et ignore, sauf le mode non bloquant.
pub fn sys_setsockopt(fd: i32, level: u32, option: u32, value: u64, len: usize) -> i64 {
    // Le seul reglage dont l'absence changerait ce que lit le programme.
    const SO_RCVTIMEO: u32 = 20;
    if level == SOL_SOCKET && option == SO_RCVTIMEO && len >= 16 {
        let (Some(s), Some(us)) = (crate::kernel::abi::user_read_u64(value), crate::kernel::abi::user_read_u64(value.wrapping_add(8))) else {
            return -errno::EFAULT;
        };
        if let Ok(state) = socket_of(fd) {
            state.lock().patience_lecture_ms = s.saturating_mul(1000).saturating_add(us.div_ceil(1000));
        }
    }
    // Les options usuelles (SO_REUSEADDR, TCP_NODELAY, SO_RCVBUF...) n'ont pas
    // d'equivalent ici. Renvoyer une erreur ferait echouer des bibliotheques
    // qui les posent par principe ; les accepter sans effet est sans risque.
    0
}

/// `getsockopt`.
pub fn sys_getsockopt(fd: i32, niveau: u32, option: u32, value: u64, len_addr: u64) -> i64 {
    const SO_ERROR: u32 = 4;
    const SO_TYPE: u32 = 3;
    const SOL_SOCKET: u32 = 1;
    const SO_PEERCRED: u32 = 17;
    // BOUCHAUD_SO_PEERCRED_V1 : qui est au bout d'une socket locale. Le serveur
    // X n'accepte la memoire partagee d'un client qu'apres cette question.
    if niveau == SOL_SOCKET && option == SO_PEERCRED {
        let pair = task::current_process().files.lock().get(fd).and_then(|d| match &d.kind {
            FdKind::SocketPair(entrant, _) => {
                let canal = entrant.lock();
                canal.auteur.filter(|_| canal.ports_boucle.is_none())
            }
            _ => None,
        });
        // Aucun pair local : la reponse de Linux.
        let (pid, uid, gid) = pair.unwrap_or((0, u32::MAX, u32::MAX));
        let place = match user_read(len_addr, 4) {
            Some(o) => (u32::from_le_bytes([o[0], o[1], o[2], o[3]]) as usize).min(12),
            None => return -errno::EFAULT,
        };
        let mut octets = [0u8; 12];
        for (i, v) in [pid, uid, gid].into_iter().enumerate() {
            octets[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        if !user_write(value, &octets[..place]) || !user_write(len_addr, &(place as u32).to_le_bytes()) {
            return -errno::EFAULT;
        }
        return 0;
    }
    // `SO_TYPE` sur une paire : c'est **cette** question que pose CPython pour
    // valider un descripteur qu'on lui donne, et y repondre `ENOTSOCK` suffit
    // a rendre `socketpair` inutilisable depuis Python. Voir `est_paire`.
    let result: u32 = if est_paire(fd) {
        match option {
            SO_TYPE => SOCK_STREAM,   // `sys_socketpair` n'en cree pas d'autre
            _ => 0,
        }
    } else {
        let state = match socket_of(fd) {
            Ok(state) => state,
            Err(code) => return code,
        };
        match option {
            // L'issue d'un `connect` non bloquant ; la lire l'efface.
            SO_ERROR => {
                avance_poignee(&state);
                core::mem::take(&mut state.lock().erreur) as u32
            }
            SO_TYPE => match state.lock().kind {
                SocketKind::Tcp => SOCK_STREAM,
                SocketKind::Udp => SOCK_DGRAM,
            },
            _ => 0,
        }
    };
    if value != 0 && !user_write(value, &result.to_le_bytes()) {
        return -errno::EFAULT;
    }
    if len_addr != 0 {
        user_write(len_addr, &4u32.to_le_bytes());
    }
    0
}

/// `socketpair` : deux extremites reliees, implementees par deux tubes croises.
pub fn sys_socketpair(_domain: u32, kind: u32, _protocol: u32, out: u64) -> i64 {
    let cloexec = kind & SOCK_CLOEXEC != 0;
    // P17_SOCKETPAIR_NONBLOCK
    let non_bloquant = kind & SOCK_NONBLOCK != 0;
    // Un socket est bidirectionnel : il faut donc deux tampons, chacun lu d'un
    // cote et ecrit de l'autre.
    let a_to_b = crate::kernel::fd::Canal::neuf();
    let b_to_a = crate::kernel::fd::Canal::neuf();
    a_to_b.lock().auteur = Some(identite_courante());
    b_to_a.lock().auteur = Some(identite_courante());

    let process = task::current_process();
    let (first, second) = {
        let mut end_a = FileDesc::new(FdKind::SocketPair(b_to_a.clone(), a_to_b.clone()));
        let mut end_b = FileDesc::new(FdKind::SocketPair(a_to_b, b_to_a));
        end_a.cloexec = cloexec;
        end_b.cloexec = cloexec;
        if non_bloquant {
            end_a.flags |= O_NONBLOCK;
            end_b.flags |= O_NONBLOCK;
        }
        match process.files.installe_paire(end_a, end_b) {
            Ok(paire) => paire,
            Err(code) => return code,
        }
    };
    if !user_write(out, &first.to_le_bytes()) || !user_write(out.wrapping_add(4), &second.to_le_bytes()) {
        return -errno::EFAULT;
    }
    0
}

/// Chaque reservation compte dans le backlog, sans prendre le verrou
/// de la table des descripteurs sous celui de l'ecouteur.
fn connecte_local(fd: i32, state: &Arc<SpinLock<SocketState>>, nom: AdresseLocale) -> i64 {
    let Some(ecoute) = ecouteur_vivant(&nom) else { return -errno::ECONNREFUSED };
    if ecoute.lock().secrets && sans_secrets() {
        let (pid, uid, _) = identite_courante();
        crate::kernel::security::audit::deny(pid, uid, "connect-secrets", ecoute.lock().auteur.0 as u64);
        return -errno::EACCES;
    }
    {
        let mut e = ecoute.lock();
        if e.attente.len() + e.reservations >= e.capacite { return -errno::ECONNREFUSED; }
        e.reservations += 1;
    }
    let a_vers_b = crate::kernel::fd::Canal::neuf();
    let b_vers_a = crate::kernel::fd::Canal::neuf();
    a_vers_b.lock().auteur = Some(identite_courante());
    b_vers_a.lock().auteur = Some(ecoute.lock().auteur);
    if let AdresseLocale::Boucle(port) = nom {
        let local = state.lock().local_port;
        let local = if local == 0 { ephemeral_port() } else { local };
        a_vers_b.lock().ports_boucle = Some((local, port));
        b_vers_a.lock().ports_boucle = Some((port, local));
    }
    let serveur = FileDesc::new(FdKind::SocketPair(a_vers_b.clone(), b_vers_a.clone()));
    let mut client = FileDesc::new(FdKind::SocketPair(b_vers_a, a_vers_b));
    let process = task::current_process();
    let ancien = {
        let mut table = process.files.lock();
        table.get_mut(fd).and_then(|d| {
            if !matches!(&d.kind, FdKind::Socket(s) if Arc::ptr_eq(s, state)) {
                return None;
            }
            client.prolonge(d);
            client.cloexec = d.cloexec;
            client.flags = d.flags;
            Some(core::mem::replace(d, client))
        })
    };
    let Some(ancien) = ancien else {
        ecoute.lock().reservations -= 1;
        return -errno::EBADF;
    };
    crate::kernel::fd::ferme_hors_verrou([ancien]);
    let cle = {
        let mut e = ecoute.lock();
        e.reservations -= 1;
        e.attente.push_back(serveur);
        e.cle
    };
    crate::kernel::fd::notifie_cle(cle);
    crate::kernel::fd::notify_readiness();
    0
}

/// `listen` : publie le nom pose par `bind`.
pub fn sys_listen(fd: i32, backlog: i32) -> i64 {
    let state = match socket_of(fd) {
        Ok(s) => s,
        Err(code) => return code,
    };
    use core::sync::atomic::{AtomicU64, Ordering};
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    let mut socket = state.lock();
    if socket.ecoute_locale.is_some() {
        return 0;
    }
    let nom = if let Some(n) = socket.unix_nom.clone() {
        if socket.prise != 0 { AdresseLocale::Prise(socket.prise) } else { AdresseLocale::Unix(n) }
    } else if socket.boucle && socket.kind == SocketKind::Tcp && socket.local_port != 0 {
        AdresseLocale::Boucle(socket.local_port)
    } else {
        return -errno::ENOTSUP;
    };
    let ecoute = Arc::new(SpinLock::new(EcouteLocale {
        capacite: if socket.unix { usize::MAX } else { backlog.clamp(1, 128) as usize },
        reservations: 0,
        generation: GENERATION.fetch_add(1, Ordering::Relaxed),
        attente: alloc::collections::VecDeque::new(),
        cle: crate::kernel::fd::cle_de(&state),
        auteur: identite_courante(),
        secrets: crate::kernel::security::policy::current().capabilities
            .contains(crate::kernel::security::capability::Capabilities::SECRETS),
    }));
    {
        let mut registre = ECOUTEURS_LOCAUX.lock();
        registre.retain(|(_, e)| e.strong_count() != 0);
        if registre.iter().any(|(n, _)| *n == nom) {
            return -errno::EADDRINUSE;
        }
        registre.push((nom, Arc::downgrade(&ecoute)));
    }
    socket.ecoute_locale = Some(ecoute);
    0
}

/// `accept` / `accept4` sur un socket `AF_UNIX` en ecoute.
pub fn sys_accept(fd: i32, addr: u64, len_addr: u64, flags: u32) -> i64 {
    // Un exit_group peut abandonner la pile du fil endormi. Aucune
    // référence forte au socket ne doit traverser cette attente. Refuser
    // aussi un autre écouteur qui aurait repris le même numéro de fd.
    let mut generation = None;
    loop {
        let ticket = crate::kernel::fd::readiness_ticket();
        let state = match socket_of(fd) {
            Ok(s) => s,
            Err(code) => return code,
        };
        let ecoute = match state.lock().ecoute_locale.clone() {
            Some(e) => e,
            None => return -errno::EINVAL,
        };
        let pris = {
            let mut e = ecoute.lock();
            if *generation.get_or_insert(e.generation) != e.generation {
                return -errno::EBADF;
            }
            e.attente.pop_front()
        };
        crate::kernel::fd::note_activite(crate::kernel::fd::cle_de(&state));
        if let Some(mut desc) = pris {
            desc.cloexec = flags & SOCK_CLOEXEC != 0;
            if flags & SOCK_NONBLOCK != 0 {
                desc.flags |= O_NONBLOCK;
            }
            if addr != 0 {
                let ports = match &desc.kind {
                    FdKind::SocketPair(entree, _) => entree.lock().ports_boucle,
                    _ => None,
                };
                if let Some((source, _)) = ports {
                    if len_addr == 0 || !write_sockaddr(addr, len_addr, BOUCLE, source) {
                        return -errno::EFAULT;
                    }
                } else if ecrit_nom_unix(addr, len_addr, &[]) != 0 {
                    return -errno::EFAULT;
                }
            }
            return task::current_process().files.installe(desc) as i64;
        }
        if fd_non_bloquant(fd) {
            return -errno::EAGAIN;
        }
        drop(ecoute);
        drop(state);
        let echeance = crate::kernel::timer::monotonic_ns().saturating_add(20_000_000);
        crate::kernel::fd::wait_readiness(ticket, Some(echeance));
    }
}

/// Un socket a-t-il des donnees a lire ? (pour `poll`/`select`)
pub fn socket_readable(state: &Arc<SpinLock<SocketState>>) -> bool {
    if avance_poignee(state) {
        return false;
    }
    let kind = state.lock().kind;
    match kind {
        SocketKind::Tcp => {
            let mut borrowed = state.lock();
            if borrowed.erreur != 0 {
                return true;
            }
            if let Some(ecoute) = borrowed.ecoute_locale.as_ref() {
                return !ecoute.lock().attente.is_empty();
            }
            match borrowed.conn.as_mut() {
                Some(conn) => {
                    if conn.rx().is_empty() && !conn.peer_fin && !conn.closed {
                        // Un coup de pompe court : `poll` doit constater
                        // l'arrivee de donnees sans bloquer.
                        conn.pump(20_000);
                    }
                    !conn.rx().is_empty() || conn.peer_fin || conn.closed
                }
                None => false,
            }
        }
        SocketKind::Udp => {
            // `poll` demande un etat, pas une attente : un seul passage sur
            // l'anneau. C'est l'appelant qui decide s'il patiente, et c'est
            // `sys_poll` qui sait dormir entre deux tours.
            if state.lock().datagrams.is_empty() {
                pump_udp(state);
            }
            let pret = !state.lock().datagrams.is_empty();
            // LE BARREAU `poll` : livre, mais la boucle d'evenements le
            // voit-elle ? C'est ce qui distingue « le reseau est casse » de
            // « le reseau marche et RequestServer ne se reveille pas ».
            // Seuls les sockets qui ont interroge un resolveur comptent.
            if pret && state.lock().interroge_dns {
                crate::net::sonde_dns::note(crate::net::sonde_dns::Barreau::PollPret);
            }
            pret
        }
    }
}

/// Cle du sens ECRITURE d'une prise : une adresse interieure a son etat.
fn cle_sortie(state: &Arc<SpinLock<SocketState>>) -> usize {
    crate::kernel::fd::cle_de(state) + 16
}

/// BOUCHAUD_EPOLL_FRONT_V1 : en entree, l'octet attendu et la fin du flux
/// (TCP), la file (UDP, ecoute) et chaque lecture faite ; en sortie, chaque
/// ecriture refusee ou partielle -- la place qui revient est alors un front,
/// meme si aucun `epoll_wait` n'a vu la file pleine.
pub fn socket_empreinte(state: &Arc<SpinLock<SocketState>>) -> crate::kernel::fd::epoll_core::Empreinte {
    use crate::kernel::fd::{cle_de, epoll_core::Empreinte, generation};
    let recu = {
        let etat = state.lock();
        if let Some(ecoute) = etat.ecoute_locale.as_ref() {
            ecoute.lock().attente.len() as u64
        } else if let Some(conn) = etat.conn.as_ref() {
            conn.prochain_recu() as u64 | (conn.peer_fin as u64) << 32 | (conn.closed as u64) << 33
        } else {
            etat.datagrams.len() as u64
        }
    };
    Empreinte {
        entree: (generation(cle_de(state)) << 34).wrapping_add(recu),
        sortie: generation(cle_sortie(state)),
    }
}

/// Le pair a ferme son sens d'ecriture, ou la connexion est coupee.
pub fn socket_flux_termine(state: &Arc<SpinLock<SocketState>>) -> bool {
    state.lock().conn.as_ref().is_some_and(|conn| conn.peer_fin || conn.closed)
}

/// Octets immediatement lisibles sur une prise, pour `ioctl(FIONREAD)`.
///
/// Linux ne rend pas la meme chose selon la famille, et la difference compte :
/// sur un flux il rend le contenu du tampon de reception, sur un datagramme il
/// rend la taille du **prochain** datagramme — jamais leur somme. Un lecteur
/// qui dimensionne son tampon sur cette valeur doit pouvoir en deduire qu'un
/// seul `recv` suffira ; annoncer le total le ferait tronquer tout ce qui suit,
/// puisqu'un `recv` sur une prise a datagrammes en consomme exactement un.
///
/// `LibCore` de Ladybird interroge cette valeur avant **chaque** lecture UDP,
/// dans `UDPSocket::read_some`, precisement pour refuser de tronquer :
///
/// ```cpp
/// auto pending_bytes = TRY(this->pending_bytes());
/// if (pending_bytes > buffer.size())
///     return Error::from_errno(EMSGSIZE);
/// ```
///
/// Le noyau rendait jusqu'ici 0 pour toute prise inet : le test ne se
/// declenchait donc jamais, et un datagramme plus grand que le tampon aurait
/// ete tronque en silence au lieu d'etre signale. C'est une primitive POSIX
/// fausse, independamment de qui l'appelle.
///
/// Comme `socket_readable`, un seul passage de pompe si rien n'est en attente :
/// la valeur doit decrire l'etat courant, pas celui du dernier appel.
pub fn octets_lisibles(state: &Arc<SpinLock<SocketState>>) -> usize {
    let kind = state.lock().kind;
    match kind {
        SocketKind::Tcp => {
            let mut borrowed = state.lock();
            match borrowed.conn.as_mut() {
                Some(conn) => {
                    if conn.rx().is_empty() && !conn.peer_fin && !conn.closed {
                        conn.pump(20_000);
                    }
                    conn.rx().len()
                }
                None => 0,
            }
        }
        SocketKind::Udp => {
            if state.lock().datagrams.is_empty() {
                pump_udp(state);
            }
            state
                .lock()
                .datagrams
                .front()
                .map(|(_, _, donnees)| donnees.len())
                .unwrap_or(0)
        }
    }
}

/// Taille de `struct mmsghdr` : un `msghdr` (56 octets) suivi de `msg_len`
/// (4 octets) puis d'un remplissage d'alignement.
const MMSGHDR_TAILLE: u64 = 64;
/// Position de `msg_len` dans `struct mmsghdr`.
const MMSG_LEN: u64 = 56;

/// Messages traites par appel, comme Linux : au-dela, le reste est ignore.
/// `vlen` seul laissait un programme boucler des heures en noyau.
const MMSG_MAX: u32 = super::file::IOV_MAX as u32;

/// `sendmmsg(fd, msgvec, vlen, flags)` : plusieurs messages en un appel.
///
/// La glibc s'en sert dans son resolveur de noms — elle interroge tous les
/// serveurs DNS d'un coup. Sans cet appel, `getaddrinfo` echoue avec
/// « Temporary failure in name resolution » et rien ne se charge. C'est
/// exactement le genre de manque qu'une sonde ecrite a la main ne trouve pas :
/// musl, lui, envoie ses requetes une par une.
pub fn sys_sendmmsg(fd: i32, msgvec: u64, vlen: u32, flags: u32) -> i64 {
    if msgvec == 0 {
        return -errno::EFAULT;
    }
    let mut envoyes = 0i64;
    for index in 0..vlen.min(MMSG_MAX) as u64 {
        let entree = msgvec.wrapping_add(index * MMSGHDR_TAILLE);
        let resultat = sys_sendmsg(fd, entree, flags);
        if resultat < 0 {
            // Linux ne signale l'erreur que si aucun message n'est parti.
            return if envoyes > 0 { envoyes } else { resultat };
        }
        if !crate::kernel::abi::user_write(entree.wrapping_add(MMSG_LEN), &(resultat as u32).to_le_bytes()) {
            return if envoyes > 0 { envoyes } else { -errno::EFAULT };
        }
        envoyes += 1;
    }
    envoyes
}

/// `recvmmsg(fd, msgvec, vlen, flags, timeout)`.
///
/// Le delai est ignore : chaque `recvmsg` sous-jacent est deja non bloquant, et
/// l'appelant reessaie. On s'arrete des qu'un message manque, ce qui est le
/// comportement attendu — `recvmmsg` rend ce qu'il a pu lire.
pub fn sys_recvmmsg(fd: i32, msgvec: u64, vlen: u32, flags: u32, _timeout: u64) -> i64 {
    if msgvec == 0 {
        return -errno::EFAULT;
    }
    let mut recus = 0i64;
    for index in 0..vlen.min(MMSG_MAX) as u64 {
        let entree = msgvec.wrapping_add(index * MMSGHDR_TAILLE);
        let resultat = sys_recvmsg(fd, entree, flags);
        if resultat < 0 {
            return if recus > 0 { recus } else { resultat };
        }
        if !crate::kernel::abi::user_write(entree.wrapping_add(MMSG_LEN), &(resultat as u32).to_le_bytes()) {
            return if recus > 0 { recus } else { -errno::EFAULT };
        }
        recus += 1;

        // C8/V2 : une rafale recvmmsg peut etre longue. Ce point est hors
        // SocketState, hors domaine Reseau et, apres cette tranche, hors BKL.
        let _ = crate::kernel::scheduler::preempt::safe_point();
    }
    recus
}
