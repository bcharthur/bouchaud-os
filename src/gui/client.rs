//! Session GUI entre le gestionnaire de fenêtres et un client ring 3.
//!
//! Ce module conserve le contrat historique (surface + deux canaux) et ajoute
//! deux propriétés de performance :
//! - coalescence des Wheel consécutifs non lus, sans perdre la distance totale ;
//! - corrélation input -> FrameReady via `kernel::perf`.

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::Cell;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::gui::jauge::Jauge;
use crate::gui::protocole::{self as proto, Genre, Lecture, Rect};
use crate::gui::silence::VerdictProtocole;
use crate::gui::surface::Surface;
use crate::gui::surface_tampons::{self as tampons, Issue, Tampons};
use crate::kernel::fd::{Canal, FdKind, FileDesc, CAPACITE_CANAL};
use crate::kernel::sync::SpinLock;
use crate::kernel::task::{self, EcranVirtuel, Priorite};

/// Variable que la fenetre de connexion ajoute au lancement du navigateur : console
/// coupee (l'URL porte des parametres de connexion) et URL propre a cette page.
pub const ENV_CONNEXION: &str = "BO_CONNEXION=1";
pub const CHEMIN_NAVIGATEUR: &str = "/bo-navigateur";

// BOUCHAUD_GUI_SURFACE_DEUX_TAMPONS_V1 (P10+.3c) -- le contrat a deux tampons
// est OFFERT au lancement d'un client seulement sous cette politique (OFF par
// defaut : elle double la memoire de la surface, et ne change de defaut
// qu'avec un A/B KVM CONVAINCANT). Il n'est RETENU que si le client annonce la
// capacite dans `Hello` ; sinon le contrat V1 reste entier. Basculee par la
// commande `gui-surface` seule.
static SURFACE_DOUBLE_OFFERTE: AtomicBool = AtomicBool::new(false);
// Instrument du banc de dechirure (`gui-surface mesure on`) : chaque lecture
// de la surface par le compositeur verifie que la trame lue est uniforme --
// la sonde du banc peint des trames d'une seule couleur. OFF : coute une
// lecture par pixel lu.
static MESURE_DECHIRURE: AtomicBool = AtomicBool::new(false);

/// `gui-surface simple|double` ; rend l'etat precedent.
pub fn offre_surface_double(oui: bool) -> bool {
    SURFACE_DOUBLE_OFFERTE.swap(oui, Ordering::Relaxed)
}

/// `gui-surface mesure on|off` ; rend l'etat precedent.
pub fn mesure_dechirure(oui: bool) -> bool {
    MESURE_DECHIRURE.swap(oui, Ordering::Relaxed)
}

/// `(offre double, mesure)`.
pub fn politique_surface() -> (bool, bool) {
    (SURFACE_DOUBLE_OFFERTE.load(Ordering::Relaxed), MESURE_DECHIRURE.load(Ordering::Relaxed))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Etat {
    Demarrage,
    Actif,
    Termine,
}

pub struct Client {
    pub pid: u32,
    pub etat: Etat,
    pub titre: String,
    /// La zone utile que le client propose, pas encore examinee.
    pub taille_demandee: Option<(u32, u32)>,
    /// La derniere zone accordee : si la fenetre ne l'a plus, la personne a choisi.
    pub taille_accordee: Option<(u32, u32)>,
    /// Le client demande (vrai) ou rend (faux) l'ecran entier.
    pub plein_ecran_demande: Option<bool>,
    /// Ce que l'application veut dire a la personne (`Genre::Previent`).
    pub avis: Vec<String>,
    cadence_avis: crate::gui::atelier::notification::Cadence,
    /// Ou la barre a pose ses ilots, brut : seul `gui::smooth` le lit.
    pub ilots: Option<Vec<u8>>,
    /// Le programme lance, tel que le bureau l'a demande : c'est lui, pas le
    /// titre (que le client choisit), qui designe l'icone d'une application
    /// d'Atelier (BOUCHAUD_ICONE_PAR_IMAGE_V1).
    pub image: String,
    pub surface: Surface,
    /// Les trois tailles de la surface : allouee, logique, peinte.
    ///
    /// BOUCHAUD_C14_SURFACE_ALLOUEE_AU_MAXIMUM_V1 : `surface` est allouee une
    /// fois pour toutes a la plus grande zone utile que le bureau puisse
    /// donner. Ce n'est donc plus elle qui dit la taille de la fenetre -- c'est
    /// `geometrie`, et elle seule.
    geometrie: proto::Geometrie,
    vers_client: Arc<SpinLock<Canal>>,
    vers_wm: Arc<SpinLock<Canal>>,
    tampon: Vec<u8>,
    touches_attente: crate::gui::key_queue::KeyQueue,
    pointeur: crate::gui::politique::FilPointeur,
    degat: Rect,
    /// BOUCHAUD_GPU_COMPOSITION_V2 : ce que le client a peint et que la
    /// texture GPU de sa fenetre n'a pas encore recu (coordonnees surface).
    pub degat_gpu: Rect,
    serie: u32,
    verdict: VerdictProtocole,
    pub fermeture_demandee: bool,
    fermeture_volontaire: bool,
    /// Lance avec un environnement a lui : le relancer sans, ce serait un autre.
    environnement: bool,
    /// Sorti sans qu'on l'ait ferme : avec quel code (BOUCHAUD_INCIDENT_V1).
    sorti_seul: Option<i32>,
    pub trames: u64,
    pub octets_recus: u64,
    pub evenements_envoyes: u64,
    pub evenements_perdus: u64,
    #[cfg(volume_rr)]
    dernier_rr: Option<[u32; 3]>,
    pub derniere_trame: u64,
    debut: u64,
    /// Lancement du client, sur l'horloge monotone.
    naissance_ms: u64,
    /// Chronometre de chargement affiche dans la fenetre. Voir `gui::jauge`.
    ///
    /// BOUCHAUD_C13_JAUGE_DE_CHARGEMENT_V1
    pub jauge: Jauge,
    /// Ce client a le foyer du clavier.
    ///
    /// Note a chaque tour de composition, et lue par le seul chemin qui en
    /// depende : le presse-papiers. Un client sans foyer ne peut ni l'ecrire
    /// ni le recevoir -- voir `gui::presse_papiers` pour ce que cette regle
    /// ferme.
    a_le_focus: bool,
    /// Derniere frequence d'ecran annoncee par `Configure` (millihertz).
    frequence_annoncee: u32,
    demande_copie: Option<crate::gui::presse_papiers::DemandeCopie>,
    /// La generation du presse-papiers que ce client possede deja.
    generation_presse_papiers: u64,
    /// Ce client a annonce `CAPACITE_ONGLETS`.
    onglets: bool,
    /// Le contrat de tampons retenu (V1 tant que `Hello` n'a pas annonce
    /// mieux). Voir `gui::surface_tampons`.
    tampons: Tampons,
    /// Les comptes du contrat de surface, publies par `GUI_SURFACE_BILAN`.
    pub bilan: BilanSurface,
    /// Instrument du banc de dechirure, pour le tour de composition en cours :
    /// (surface lue, couleur de reference, trame mixte). `Cell` : la
    /// composition ne tient le client qu'en lecture.
    dechirure: Cell<(bool, u32, bool)>,
    mesure: bool,
}

/// Ce que le contrat de surface a vu pendant la vie d'un client.
#[derive(Clone, Copy, Debug, Default)]
pub struct BilanSurface {
    pub trames: u64,
    pub liberations: u64,
    pub liberations_retardees: u64,
    pub hors_bornes: u64,
    pub ecritures_sur_face: u64,
    pub ecritures_sans_liberation: u64,
    pub compositions_lues: u64,
    pub compositions_mixtes: u64,
}

/// Processus racines des fenetres ouvertes, et s'ils ont le focus : ce que le
/// repartiteur graphique (ring 3) prend pour racines des familles a servir.
static RACINES: SpinLock<Vec<(u32, bool)>> = SpinLock::new(Vec::new());

fn note_racine(pid: u32, focus: bool) {
    let mut racines = RACINES.lock();
    match racines.iter_mut().find(|r| r.0 == pid) {
        Some(r) => r.1 = focus,
        None => racines.push((pid, focus)),
    }
}

pub fn racines() -> Vec<(u32, bool)> {
    RACINES.lock().clone()
}

/// Frequence de l'ecran en millihertz, 0 tant qu'elle n'est pas mesuree.
fn frequence_ecran() -> u32 {
    crate::drivers::dcn_cadence::frequence_mhz_mesuree().unwrap_or(0) as u32
}

impl Client {
    /// `zone` est la zone utile de DEPART ; `allocation` est la plus grande
    /// que le bureau puisse jamais demander.
    ///
    /// Les deux sont distinctes depuis que la fenetre du navigateur peut etre
    /// maximisee : la surface est allouee a `allocation` et n'est plus jamais
    /// reallouee, ce qui rend le redimensionnement gratuit du cote memoire. Le
    /// client projette `allocation` et n'en peint que `zone`.
    pub fn lance(
        chemin: &str,
        titre: &str,
        cwd: usize,
        zone: (usize, usize),
        allocation: (usize, usize),
    ) -> Result<Client, String> {
        Client::lance_avec(chemin, titre, cwd, zone, allocation, &[])
    }

    /// `lance`, avec des variables d'environnement en plus de celles du shell
    /// (BOUCHAUD_BUREAU_RING3_2A : client lance au demarrage pour le
    /// compositeur ring 3, avant que le shell n'ait rien exporte).
    pub fn lance_avec(
        chemin: &str,
        titre: &str,
        cwd: usize,
        zone: (usize, usize),
        allocation: (usize, usize),
        env_sup: &[String],
    ) -> Result<Client, String> {
        let (largeur, hauteur) = (allocation.0.max(zone.0), allocation.1.max(zone.1));
        if crate::fs::ramfs::fs().resolve_checked(chemin, cwd).is_err() {
            return Err(alloc::format!(
                "{} absent — voir tools/userland/build-navigateur.sh",
                chemin
            ));
        }

        let (offre_double, mesure) = politique_surface();
        // DOOM repeint toute sa surface a chaque rafraichissement : avec un
        // seul tampon, le bureau lirait des images a moitie reecrites.
        // Le navigateur aussi quand le moteur AMD pose les fenetres : il ne lit
        // que des tampons rendus (BOUCHAUD_COMPOSITION_DIRECTE_V1).
        let offre_double = offre_double || chemin == "/doom"
            || chemin == crate::gui::atelier::fond_frame::PROGRAMME
            || chemin == CHEMIN_NAVIGATEUR && crate::drivers::amd::sdma::directe();
        let surface = Surface::nouvelle_tampons(largeur, hauteur, if offre_double { 2 } else { 1 })
            .ok_or_else(|| "surface partagee impossible (memoire)".to_string())?;
        let tampons_offerts = surface.tampons;
        let vers_client = Canal::neuf();
        let vers_wm = Canal::neuf();
        vers_wm.lock().reveille_compositeur = true;

        let ecran = EcranVirtuel {
            node: surface.node,
            largeur: surface.largeur as u32,
            hauteur: surface.hauteur as u32,
            pas: surface.pas as u32,
        };

        // BOUCHAUD_DOOM_ATELIER_V2: le WAD vit sur le disque userland
        // alongside /doom. Le navigateur conserve ses propres arguments.
        let argv = if chemin == "/doom" {
            alloc::vec![chemin.to_string(), "-iwad".to_string(),
                "/freedoom1.wad".to_string(), "-nosound".to_string()]
        } else {
            alloc::vec![chemin.to_string()]
        };
        // NE PRESENTER COMME BAIL QUE CE QUI EST UN BAIL.
        //
        // `dns_server()` et `gateway()` rendent les constantes compilees tant
        // qu'aucun bail n'est arrive. Les passer telles quelles faisait choisir
        // `source=bail-dhcp` sur une machine qui n'avait recu aucun bail, et
        // le repli sur la passerelle ne pouvait jamais se declencher.
        let bail = crate::net::bail_obtenu();
        let (resolveur_choisi, resolveur_source) = crate::net::resolveur::choisis(
            if bail { crate::net::dns_server() } else { [0, 0, 0, 0] },
            if bail { crate::net::gateway() } else { [0, 0, 0, 0] },
            // ZERO SUR UNE CARTE REELLE : le resolveur compile est celui du
            // NAT de QEMU, et le remettre au navigateur sur la machine de
            // reference lui fait attendre un delai d'attente par page.
            crate::net::resolveur_compile(),
        );
        // BOUCHAUD_C22_PURGE_PRODUIT_V1 : profil mimalloc applique au vrai
        // navigateur et a ses services enfants, avant l initialisation de
        // l allocateur dans leurs executables. A/B KVM 41059155818 : 6/6
        // pour 0/1 ; la correction native seule restait a 5/6.
        // Ne pas limiter cette politique au banc C22.
        // Le temoin historique est INTACT : son export desactive la purge.
        // Les valeurs exportees explicitement conservent la priorite.
        let mut base = crate::kernel::exec::shell_environment();
        #[cfg(volume_rr_rust)]
        applique_atelier(&mut base, env_sup);
        // Une page de connexion est DEMANDEE explicitement (`ENV_CONNEXION`). Deduire le
        // mode de la seule presence de `BOUCHAUD_M9_URL` y rangeait aussi tout navigateur
        // lance avec une URL (le scenario `bureau ring 3` de la CI) : sa console etait
        // coupee et son URL retiree, il restait muet.
        let connexion = chemin == CHEMIN_NAVIGATEUR && env_sup.iter().any(|e| e == ENV_CONNEXION);
        if connexion {
            base.retain(|e| !e.starts_with("BOUCHAUD_M9_URL="));
        }
        base.extend(env_sup.iter().cloned());
        if chemin == CHEMIN_NAVIGATEUR && !connexion {
            applique_url_distante(&mut base);
            applique_profil_durable(&mut base);
        }
        if chemin == CHEMIN_NAVIGATEUR
            && !base.iter().any(|entry| entry == "BOUCHAUD_LB_C22_TEMOIN_HISTORIQUE=1")
        {
            if !base.iter().any(|entry| entry.starts_with("MIMALLOC_PURGE_DELAY=")) {
                base.push("MIMALLOC_PURGE_DELAY=0".to_string());
            }
            if !base.iter().any(|entry| entry.starts_with("MIMALLOC_PURGE_DECOMMITS=")) {
                base.push("MIMALLOC_PURGE_DECOMMITS=1".to_string());
            }
        }

        let surface_node = surface.node;
        let (largeur_px, hauteur_px, pas) =
            (surface.largeur, surface.hauteur, surface.pas);
        let canal_client = vers_client.clone();
        let canal_wm = vers_wm.clone();

        let mut prepare = move |processus: &task::Process| -> Vec<String> {
            processus.metadata.lock().ecran = Some(ecran);
            let surface = FileDesc::fichier_partage_inscriptible(surface_node);
            let gui = FileDesc::new(FdKind::SocketPair(canal_client.clone(), canal_wm.clone()));
            {
                let mut files = processus.files.lock();
                // Le binaire Ladybird de référence imprime les URL complètes.
                // Éviter la fuite des paramètres de connexion sur COM1.
                if connexion {
                    for fd in [1, 2] {
                        if let Some(d) = files.get_mut(fd) {
                            *d = FileDesc::new(FdKind::Null);
                        }
                    }
                }
            }
            let fd_surface = processus.files.installe(surface);
            let fd_gui = processus.files.installe(gui);
            alloc::vec![
                alloc::format!("BO_SURFACE_FD={}", fd_surface),
                alloc::format!("BO_SURFACE_WIDTH={}", largeur_px),
                alloc::format!("BO_SURFACE_HEIGHT={}", hauteur_px),
                alloc::format!("BO_SURFACE_STRIDE={}", pas),
                // Le tampon `t` commence a l'octet `t * pas * hauteur`. Un
                // client V1 ignore la variable et n'ecrit que le premier.
                alloc::format!("BO_SURFACE_TAMPONS={}", tampons_offerts),
                alloc::format!("BO_GUI_FD={}", fd_gui),
                alloc::format!(
                    "QT_QPA_PLATFORM_PLUGIN_ARGS=fb=/dev/fb0:size={}x{}",
                    largeur_px, hauteur_px
                ),
                "QT_QPA_FB_DISABLE_INPUT=1".to_string(),
                // BOUCHAUD_NAVIGATEUR_RESOLVEUR_REEL_V1
                //
                // LE NAVIGATEUR INTERROGEAIT UN RESOLVEUR QUI N'EXISTE PAS
                //
                // Son hote a une valeur de repli ecrite en dur -- `10.0.2.3`,
                // le resolveur du NAT de QEMU --, et personne ne lui disait
                // jamais autre chose. Le releve physique le montre a chaque
                // session : « Setting DNS server to 10.0.2.3:53 », sur une
                // machine ou cette adresse ne mene nulle part, suivi de
                // « Unable to resolve host » pour toutes les pages.
                //
                // La variable est lue AU LANCEMENT : elle porte donc le
                // resolveur que le bail DHCP a rendu, s'il y en a eu un, et la
                // valeur compilee sinon -- c'est-a-dire exactement ce que le
                // repli aurait donne. On ne peut rien perdre a la poser.
                // LE BAIL, PUIS LA PASSERELLE, PUIS SEULEMENT LA VALEUR
                // COMPILEE. Celle-ci vaut `10.0.2.3` -- le resolveur du NAT
                // de QEMU --, juste sous QEMU et fausse partout ailleurs. La
                // passerelle, elle, existe reellement sur ce reseau-ci et
                // resout sur a peu pres toutes les box. Voir `net::resolveur`.
                alloc::format!(
                    "BOUCHAUD_DNS_SERVER={}",
                    crate::net::ipv4::format_addr(&resolveur_choisi),
                ),
            ]
        };

        // Les fautes de page de l'IDE decompressent des blocs de 8 Mio.
        // Laisser le coeur du bureau libre sur les machines multicœurs.
        let affinite = if cfg!(volume_rr) && chemin == super::window_manager::CHEMIN_XBRIDGE
            && crate::arch::x86_64::smp::schedulable_cpus() > 2
        {
            !1u64
        } else { 0 };
        let pid = crate::kernel::exec::lance_detache_avec_affinite(
            chemin, &argv, &base, cwd, &mut prepare, affinite,
        )?;
        task::pose_priorite_de(pid, Priorite::Interactive);
        note_racine(pid, false);
        crate::kernel::perf::browser_client_start(pid);

        crate::kernel::dmesg::log_fmt(format_args!(
            "gui: client {} pid={} surface {}x{} (ecran virtuel, /dev/fb0 redirige)",
            chemin, pid, largeur_px, hauteur_px
        ));
        // LE RESOLVEUR EST LU UNE FOIS, A L'EXEC. QU'IL SOIT BON OU NON.
        //
        // Le releve du 13 septembre montre les deux instants :
        //
        //   23:59:42  navigateur lance, dns=10.0.2.3, verdict=sans-configuration
        //   00:00:05  eth0 192.168.1.97 ... dns 192.168.1.254 -- pret
        //
        // Vingt-trois secondes trop tot. Le navigateur a garde 10.0.2.3 -- le
        // resolveur du NAT de QEMU, qui ne mene nulle part ici -- pour toute
        // sa vie, et a repondu « Unable to resolve host » sur une machine dont
        // le reseau marchait.
        //
        // La cadence de reprise DHCP a ete resserree pour que ce creneau se
        // referme (voir `PERIODE_DHCP_MS`). Cette ligne reste pour le cas ou
        // il s'ouvrirait quand meme : elle DIT que le navigateur part avec un
        // resolveur non configure, au lieu de laisser chercher la panne dans
        // le navigateur.
        let pret = matches!(
            crate::net::etat_demarrage(),
            crate::net::Demarrage::Pret,
        );
        crate::serial_println!(
            "BOUCHAUD_NAVIGATEUR_RESEAU pid={} dns={} verdict={} lien={} resolveur={}",
            pid,
            crate::net::ipv4::format_addr(&resolveur_choisi),
            crate::net::nom_verdict(),
            crate::net::connecte() as u8,
            if pret { "configure" } else { "NON-CONFIGURE" },
        );
        // D'OU vient l'adresse, et pas seulement laquelle. « dns=10.0.2.3 »
        // ne disait pas si le bail l'avait donnee ou si c'etait le repli
        // compile -- or c'est toute la difference entre un reseau qui repond
        // et un reseau qu'on n'a pas attendu.
        crate::serial_println!(
            "BOUCHAUD_NAVIGATEUR_RESOLVEUR pid={} adresse={} source={} bail={} passerelle={}",
            pid,
            crate::net::ipv4::format_addr(&resolveur_choisi),
            resolveur_source.nom(),
            crate::net::ipv4::format_addr(&crate::net::dns_server()),
            crate::net::ipv4::format_addr(&crate::net::gateway()),
        );
        // `bail=` sans `bail_obtenu=` ne voulait rien dire : les deux valeurs
        // sont identiques avec et sans DHCP.
        crate::serial_println!(
            "BOUCHAUD_NAVIGATEUR_BAIL obtenu={} etat={}",
            bail as u8,
            crate::net::nom_verdict(),
        );

        // Une seule lecture d'horloge : le journal et la jauge doivent dater le
        // lancement du MEME instant, sinon les deux durees de demarrage
        // publiees ne coincident pas.
        let naissance = crate::kernel::timer::monotonic_ms();
        let geometrie = proto::Geometrie::neuve(
            (surface.largeur as u32, surface.hauteur as u32),
            (zone.0 as u32, zone.1 as u32),
        );
        let mut client = Client {
            pid,
            etat: Etat::Demarrage,
            // BOUCHAUD_GUI_CLIENT_GENERIQUE_V1 : le titre est celui de
            // l'application lancee. Un client n'est pas « Ladybird » par
            // defaut : DOOM affichait l'ecran d'attente du navigateur.
            titre: titre.to_string(),
            image: chemin.to_string(),
            surface,
            geometrie,
            vers_client,
            vers_wm,
            tampon: Vec::new(),
            touches_attente: crate::gui::key_queue::KeyQueue::new(),
            pointeur: Default::default(),
            degat: Rect::default(),
            degat_gpu: Rect::default(),
            serie: 0,
            verdict: VerdictProtocole::neuf(),
            fermeture_demandee: false,
            fermeture_volontaire: false,
            environnement: !env_sup.is_empty(),
            sorti_seul: None,
            trames: 0,
            octets_recus: 0,
            evenements_envoyes: 0,
            evenements_perdus: 0,
            #[cfg(volume_rr)]
            dernier_rr: None,
            derniere_trame: 0,
            naissance_ms: naissance,
            jauge: Jauge::neuve(naissance),
            debut: crate::kernel::timer::ticks(),
            a_le_focus: false,
            frequence_annoncee: 0,
            demande_copie: None,
            generation_presse_papiers: 0,
            taille_demandee: None,
            plein_ecran_demande: None,
            avis: Vec::new(),
            cadence_avis: Default::default(),
            ilots: None,
            taille_accordee: None,
            onglets: false,
            tampons: Tampons::simple(),
            bilan: BilanSurface::default(),
            dechirure: Cell::new((false, 0, false)),
            mesure,
        };
        client.annonce_surface();
        Ok(client)
    }

    /// L'etat du bureau, pour sa barre. Faux : le canal est plein, a redire.
    /// Ce qu'une autre application lui envoie, une fois qu'elle ecoute.
    pub fn recoit_partages(&mut self) {
        if !self.protocole_actif() || !self.image.ends_with(crate::gui::bibliotheque::NATIVE) { return; }
        let (pid, image) = (self.pid, self.image.clone());
        crate::kernel::native::partage::livre(pid, &image, |charge| self.envoie(Genre::Partage, charge));
    }

    /// Ce qu'est devenu le geste que l'Assistant a transmis.
    pub fn recoit_gestes(&mut self) {
        if self.image != crate::gui::window_manager::CHEMIN_ASSISTANT { return; }
        crate::gui::geste::livre(self.pid, |charge| self.envoie(Genre::ReponseGeste, charge));
    }

    pub fn envoie_etat_bureau(&mut self, texte: &str) -> bool { self.envoie(Genre::EtatBureau, texte.as_bytes()) }

    fn envoie(&mut self, genre: Genre, charge: &[u8]) -> bool {
        self.serie = self.serie.wrapping_add(1);
        let message = proto::message(genre, self.serie, charge);
        let mut canal = self.vers_client.lock();
        if canal.lecteurs == 0 || canal.place() < message.len() {
            drop(canal);
            self.evenements_perdus += 1;
            return false;
        }
        canal.octets.extend_from_slice(&message);
        drop(canal);
        // BOUCHAUD_REVEIL_CIBLE_V1 : le client de CE canal seulement (entrees,
        // trame presentee) -- pas toutes les boucles d'evenements du systeme.
        crate::kernel::fd::notifie_cle(crate::kernel::fd::cle_de(&self.vers_client));
        self.evenements_envoyes += 1;
        if matches!(genre, Genre::Key | Genre::Pointer | Genre::Wheel) {
            // Ce qui distingue un chargement d'un defilement. Voir `gui::jauge`.
            self.jauge.note_entree(crate::kernel::timer::monotonic_ms());
        }
        true
    }

    fn annonce_surface(&mut self) {
        let charge = proto::Surface {
            fenetre: proto::FENETRE_PRINCIPALE,
            tampon: 0,
            largeur: self.surface.largeur as u32,
            hauteur: self.surface.hauteur as u32,
            pas: self.surface.pas as u32,
            format: 0,
            // Le compositeur noyau presente encore un pixel logique pour un
            // pixel physique. Annoncer l'echelle EXPLICITEMENT plutot que de
            // laisser le champ a zero est ce qui rend la valeur lisible : un
            // client ne peut pas distinguer « pas d'echelle » de « echelle
            // absente » si le compositeur ne dit rien.
            echelle: crate::gui::echelle_affichage(),
            reserve: 0,
        }
        .encode();
        self.envoie(Genre::Surface, &charge);
    }

    #[cfg(volume_rr)]
    pub fn etat_rustrover(&mut self, etat: [u32; 3]) {
        if self.dernier_rr == Some(etat) {
            return;
        }
        let mut charge = [0; 12];
        for (c, n) in charge.chunks_exact_mut(4).zip(etat) {
            c.copy_from_slice(&n.to_le_bytes());
        }
        if self.envoie(Genre::EtatRustRover, &charge) {
            self.dernier_rr = Some(etat);
        }
    }

    pub fn envoie_configuration(&mut self, focus: bool) {
        note_racine(self.pid, focus);
        // Sans repartiteur ring 3, la regle d'avant : seul le premier plan.
        if !crate::kernel::native::graphismes::repartiteur_present() {
            task::pose_priorite_de(self.pid, if focus { Priorite::Interactive } else { Priorite::Normale });
        }
        // La taille LOGIQUE, et non l'allocation : c'est la zone utile
        // courante que le client doit mettre en page. L'allocation, elle, a
        // ete annoncee une fois par `Surface` -- avec le pas, qui ne bouge
        // jamais, et qui est ce dont le mappage depend.
        let (largeur, hauteur) = self.geometrie.logique();
        let frequence_mhz = frequence_ecran();
        let charge = proto::Configure {
            fenetre: proto::FENETRE_PRINCIPALE,
            largeur,
            hauteur,
            focus: focus as u32,
            echelle: crate::gui::echelle_affichage(),
            frequence_mhz,
        }
        .encode();
        if self.envoie(Genre::Configure, &charge) {
            self.frequence_annoncee = frequence_mhz;
        }
    }

    pub fn envoie_pointeur(&mut self, x: i32, y: i32, boutons: u32) {
        let charge = proto::Pointeur {
            fenetre: proto::FENETRE_PRINCIPALE,
            x,
            y,
            boutons,
        }
        .encode();
        if self.pointeur.remplacable(boutons) && self.remplace_dernier(Genre::Pointer, &charge) {
            return;
        }
        if self.envoie(Genre::Pointer, &charge) { self.pointeur.note(boutons); }
    }

    fn remplace_dernier(&mut self, genre: Genre, charge: &[u8]) -> bool {
        let mut canal = self.vers_client.lock();
        let taille = proto::TAILLE_ENTETE + charge.len();
        if canal.octets.len() < taille {
            return false;
        }
        let debut = canal.octets.len() - taille;
        let entete = match proto::Entete::decode(&canal.octets[debut..]) {
            Some(entete) => entete,
            None => return false,
        };
        if !entete.valide()
            || entete.genre != genre as u16
            || entete.taille_charge as usize != charge.len()
        {
            return false;
        }
        let position = debut + proto::TAILLE_ENTETE;
        canal.octets[position..position + charge.len()].copy_from_slice(charge);
        true
    }

    /// Fusionne uniquement si LE DERNIER message non lu est déjà un Wheel.
    ///
    /// Les deltas s'additionnent : 3 crans restent 3 crans. On évite seulement
    /// que WebContent doive vider une file d'inputs périmés avant de repeindre.
    fn fusionne_derniere_molette(&mut self, delta: i32, x: i32, y: i32) -> bool {
        const CHARGE: usize = 16;
        let total = proto::TAILLE_ENTETE + CHARGE;
        let mut canal = self.vers_client.lock();

        if canal.octets.len() < total {
            return false;
        }

        let debut = canal.octets.len() - total;
        let entete = match proto::Entete::decode(&canal.octets[debut..]) {
            Some(v) => v,
            None => return false,
        };
        if !entete.valide()
            || entete.genre != Genre::Wheel as u16
            || entete.taille_charge as usize != CHARGE
        {
            return false;
        }

        let position = debut + proto::TAILLE_ENTETE;
        let ancienne = match proto::Molette::decode(&canal.octets[position..position + CHARGE]) {
            Some(v) => v,
            None => return false,
        };
        let nouvelle = proto::Molette {
            fenetre: proto::FENETRE_PRINCIPALE,
            delta: ancienne.delta.saturating_add(delta),
            x,
            y,
        }
        .encode();
        canal.octets[position..position + CHARGE].copy_from_slice(&nouvelle);
        true
    }

    pub fn envoie_molette(&mut self, delta: i32, x: i32, y: i32) -> bool {
        let fusionnee = self.fusionne_derniere_molette(delta, x, y);
        let ok = if fusionnee {
            true
        } else {
            let charge = proto::Molette {
                fenetre: proto::FENETRE_PRINCIPALE,
                delta,
                x,
                y,
            }
            .encode();
            self.envoie(Genre::Wheel, &charge)
        };
        crate::kernel::perf::browser_input(self.pid, ok, fusionnee);
        ok
    }

    pub fn envoie_touche(
        &mut self,
        code: u32,
        unicode: u32,
        modificateurs: u32,
        appui: bool,
    ) {
        const CTRL: u32 = 2; // `window_manager::modificateur::CTRL`
        if appui && modificateurs & CTRL != 0
            && char::from_u32(unicode).is_some_and(|c| matches!(c.to_ascii_lowercase(), 'c' | 'x'))
        {
            self.demande_copie = Some(crate::gui::presse_papiers::DemandeCopie {
                ms: crate::kernel::timer::monotonic_ms(),
                generation: crate::gui::presse_papiers::generation(),
            });
        }
        let charge = proto::Touche {
            fenetre: proto::FENETRE_PRINCIPALE,
            code,
            modificateurs,
            unicode,
            appui: appui as u32,
        }
        .encode();
        // Preserve press/release order under temporary IPC backpressure.
        self.vide_touches();
        if !self.touches_attente.push(charge) {
            self.evenements_perdus += 1;
            crate::serial_println!("BOUCHAUD_KEY_QUEUE_FULL pid={}", self.pid);
            // A lost release would leave the page with a stuck key. Close the
            // unhealthy session rather than silently continue with corrupt input.
            self.fermeture_demandee = true;
            return;
        }
        self.vide_touches();
    }

    pub fn demande_fermeture(&mut self) {
        let charge = proto::FENETRE_PRINCIPALE.to_le_bytes();
        self.fermeture_volontaire |= self.envoie(Genre::CloseRequest, &charge);
        self.fermeture_demandee = true;
    }

    fn vide_touches(&mut self) {
        while let Some(charge) = self.touches_attente.front() {
            // Do not count backpressure retries as dropped input.
            let room = { let c = self.vers_client.lock(); c.lecteurs != 0 && c.place() >= proto::message(Genre::Key, 0, &charge).len() };
            if !room || !self.envoie(Genre::Key, &charge) { break; }
            // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
            crate::kernel::perf::browser_input(self.pid, true, false);
            self.touches_attente.delivered();
        }
    }

    pub fn pompe(&mut self) -> bool {
        self.clot_composition();
        self.vide_touches();
        {
            let mut canal = self.vers_wm.lock();
            if !canal.octets.is_empty() {
                self.octets_recus += canal.octets.len() as u64;
                self.tampon.append(&mut canal.octets);
            }
            if self.tampon.len() > CAPACITE_CANAL {
                self.tampon.clear();
                self.verdict.retire_le_protocole();
            }
        }

        let mut trame_prete = false;
        loop {
            match proto::examine(&self.tampon) {
                Lecture::Incomplet => break,
                Lecture::Invalide => {
                    crate::kernel::dmesg::log("gui: flux client invalide, canal ignore");
                    self.tampon.clear();
                    self.verdict.retire_le_protocole();
                    break;
                }
                Lecture::Message {
                    genre,
                    debut,
                    taille,
                    total,
                } => {
                    let charge: Vec<u8> =
                        self.tampon[debut..debut + taille].to_vec();
                    self.tampon.drain(..total);
                    if self.traite(genre, &charge) {
                        trame_prete = true;
                    }
                }
            }
        }
        self.envoie_liberations();
        trame_prete
    }

    /// Envoie les `Liberation` dues. Une liberation qui ne part pas (canal
    /// plein) reste due et repart au tour suivant : un client qui attend un
    /// tampon ne doit jamais attendre une liberation perdue.
    fn envoie_liberations(&mut self) {
        while let Some(t) = self.tampons.a_liberer() {
            // Le moteur de copie lit peut-etre encore ce tampon.
            if !crate::drivers::amd::sdma::repos() {
                break;
            }
            let charge = proto::Liberation { fenetre: proto::FENETRE_PRINCIPALE, tampon: t }.encode();
            if !self.envoie(Genre::Liberation, &charge) {
                self.bilan.liberations_retardees += 1;
                break;
            }
            self.tampons.liberation_envoyee(t);
            self.bilan.liberations += 1;
        }
    }

    /// Le client attend une `Liberation` avant de reecrire un tampon : le GPU
    /// peut donc le lire apres la trame, sans dechirure.
    pub fn tampons_rendus(&self) -> bool {
        self.tampons.nombre() >= 2
    }

    /// Ce que la carte graphique compose de cette fenetre.
    pub fn couche<'a>(&'a self, sale: crate::drivers::composition_gpu::R, origine: (i32, i32),
        visibles: &'a [crate::drivers::composition_gpu::R]) -> crate::drivers::virtio_gpu::CoucheGpu<'a> {
        let s = &self.surface;
        crate::drivers::virtio_gpu::CoucheGpu {
            noeud: s.node, frames: s.frames(), largeur: s.largeur as u32, hauteur: s.hauteur as u32, pas: s.pas as u32,
            octets: s.octets() as u32, tampons: s.tampons as u32, face: self.face() as u32, sale, origine, visibles,
        }
    }

    /// Le tampon que le compositeur lit.
    pub fn face(&self) -> usize {
        self.tampons.face()
    }

    /// Instrument du banc : la composition vient de lire `pixels` de la face.
    pub fn note_lecture(&self, pixels: &[u32]) {
        if !self.mesure || pixels.is_empty() {
            return;
        }
        let (mut vu, mut reference, mut mixte) = self.dechirure.get();
        if !vu {
            vu = true;
            reference = pixels[0];
        }
        if !mixte {
            let mut i = 0;
            while i < pixels.len() {
                if pixels[i] != reference {
                    mixte = true;
                    break;
                }
                i += 4;
            }
            if pixels[pixels.len() - 1] != reference {
                mixte = true;
            }
        }
        self.dechirure.set((vu, reference, mixte));
    }

    fn clot_composition(&mut self) {
        let (vu, _, mixte) = self.dechirure.replace((false, 0, false));
        if vu {
            self.bilan.compositions_lues += 1;
            if mixte {
                self.bilan.compositions_mixtes += 1;
            }
        }
    }

    pub fn protocole_actif(&self) -> bool {
        self.verdict.protocole_actif()
    }

    pub fn recompose_a_l_aveugle(&self) -> bool {
        self.verdict.recompose_a_l_aveugle()
    }

    fn marque_protocole_actif(&mut self) {
        if self.verdict.marque_protocole_actif() {
            crate::kernel::dmesg::log_fmt(format_args!(
                "gui: client pid={} parle finalement le protocole — fin de la recomposition au rythme fixe",
                self.pid
            ));
        }
    }

    fn traite(&mut self, genre: Genre, charge: &[u8]) -> bool {
        match genre {
            Genre::Hello => {
                self.marque_protocole_actif();
                // La poignee de main fixe le contrat de tampons, une fois.
                let capacites = tampons::capacites_hello(charge);
                self.tampons = Tampons::negocie(self.surface.tampons, capacites);
                self.onglets = capacites & tampons::CAPACITE_ONGLETS != 0;
                crate::serial_println!(
                    "GUI_SURFACE_CONTRAT pid={} offerts={} capacites={:#x} tampons={}",
                    self.pid, self.surface.tampons, capacites, self.tampons.nombre()
                );
                crate::kernel::dmesg::log_fmt(format_args!(
                    "gui: client pid={} parle le protocole v{}",
                    self.pid,
                    proto::PROTOCOL_VERSION
                ));
                self.annonce_surface();
                false
            }
            Genre::CreateWindow => {
                self.marque_protocole_actif();
                false
            }
            Genre::SetTitle => {
                if let Ok(titre) = core::str::from_utf8(charge) {
                    let nouveau: String = titre.chars().take(96).collect();
                    // Un titre REPETE n'est pas une navigation. Ladybird
                    // reannonce le sien a chaque changement d'onglet interne ;
                    // sans ce test, chacun aurait remis le chronometre a zero.
                    if nouveau != self.titre {
                        self.titre = nouveau;
                        self.jauge.note_titre(crate::kernel::timer::monotonic_ms());
                    }
                }
                false
            }
            Genre::Damage | Genre::FrameReady => {
                let degat = if genre == Genre::FrameReady {
                    let trame = proto::Trame::decode(charge);
                    if let Some(trame) = trame {
                        // Le tampon annonce devient la face -- ou la trame est
                        // refusee s'il n'existe pas.
                        self.bilan.trames += 1;
                        match self.tampons.trame_prete(trame.tampon) {
                            Issue::Acceptee => {}
                            Issue::HorsBornes => {
                                self.bilan.hors_bornes += 1;
                                return false;
                            }
                            Issue::EcritureSurFace => self.bilan.ecritures_sur_face += 1,
                            Issue::EcritureSansLiberation => self.bilan.ecritures_sans_liberation += 1,
                        }
                    }
                    trame.map(|trame| trame.degat)
                } else if charge.len() >= 20 {
                    Rect::decode(&charge[4..20])
                } else {
                    None
                };
                let degat = match degat {
                    Some(v) => proto::rogne_degat(
                        v,
                        self.surface.largeur as u32,
                        self.surface.hauteur as u32,
                    ),
                    None => return false,
                };
                if degat.vide() {
                    return false;
                }

                self.degat = self.degat.union(&degat);
                // Ce que le client vient de peindre devient composable. Sans
                // cela, une fenetre qu'on agrandit garderait indefiniment le
                // fond de la bande exposee.
                self.geometrie.note_degat(&degat);
                self.marque_protocole_actif();
                if self.derniere_trame == 0 {
                    // La duree de demarrage, chiffree, dans le journal. « Lent
                    // a demarrer » est une phrase ; ceci est une mesure, et
                    // c'est elle qu'une optimisation future devra deplacer.
                    let demarrage = crate::kernel::timer::monotonic_ms()
                        .saturating_sub(self.naissance_ms);
                    crate::kernel::dmesg::log_fmt(format_args!(
                        "gui: premiere trame du client pid={} ({}x{}) apres {} ms",
                        self.pid, degat.largeur, degat.hauteur, demarrage
                    ));
                }
                if self.trames == 0 {
                    crate::kernel::perf::first_paint();
                }

                crate::kernel::perf::browser_frame(
                    self.pid,
                    (degat.largeur as u64).saturating_mul(degat.hauteur as u64),
                );

                self.etat = Etat::Actif;
                self.trames += 1;
                // BOUCHAUD_LIVRAISON_V1 : la PREMIERE trame qu'une application
                // ring 3 livre a l'Atelier -- la preuve qu'elle affiche, pas
                // seulement qu'elle est lancee.
                if self.trames == 1 {
                    crate::serial_println!("BOUCHAUD_ATELIER_CLIENT_PREMIERE_TRAME pid={} titre={} {}x{}",
                        self.pid, self.titre, degat.largeur, degat.hauteur);
                }
                self.derniere_trame = crate::kernel::timer::ticks();
                // La jauge lit l'horloge MONOTONE, pas le tick PIT. Sous TCG,
                // IRQ0 est retardee precisement quand un vCPU sature le
                // traducteur -- c'est-a-dire quand la page charge le plus mal.
                // Un chronometre sur le tick sous-estimerait donc la lenteur au
                // moment exact ou l'utilisateur la constate.
                self.jauge.note_trame(crate::kernel::timer::monotonic_ms());
                true
            }
            Genre::LanceApplication => {
                if self.a_le_focus && self.image == crate::gui::bibliotheque::CHEMIN_BIBLIOTHEQUE {
                    if let Ok(id) = core::str::from_utf8(charge) {
                        crate::gui::bibliotheque::demande(id);
                    }
                } else {
                    crate::kernel::dmesg::log_fmt(format_args!(
                        "gui: demande de lancement refusee au client pid={} ({})", self.pid, self.image));
                }
                false
            }
            Genre::DemandeTaille => {
                let lit = |i: usize| charge.get(i..i + 4).map(|o| u32::from_le_bytes([o[0], o[1], o[2], o[3]]));
                if let (Some(l), Some(h)) = (lit(4), lit(8)) {
                    self.taille_demandee = Some((l, h));
                }
                false
            }
            Genre::PleinEcran => {
                if let Some(o) = charge.get(4..8) {
                    let actif = u32::from_le_bytes([o[0], o[1], o[2], o[3]]) != 0;
                    // Un programme d'arriere-plan ne prend pas l'ecran ; il peut le rendre.
                    if !actif || self.a_le_focus { self.plein_ecran_demande = Some(actif); }
                }
                false
            }
            Genre::IlotsBureau => {
                self.ilots = Some(charge.to_vec());
                false
            }
            Genre::ActionUsb => {
                let acceptee = self.a_le_focus && self.image == crate::gui::window_manager::CHEMIN_USB
                    && crate::fs::cle_usb::demande(charge);
                crate::serial_println!("BOUCHAUD_USB_ACTION demande={} acceptee={}",
                    charge.first().copied().unwrap_or(0), acceptee as u8);
                false
            }
            Genre::ActionPermission => {
                let acceptee = self.a_le_focus && self.image == crate::gui::window_manager::CHEMIN_PERMISSIONS
                    && crate::kernel::security::autorisations::action(charge);
                crate::serial_println!("BOUCHAUD_PERMISSION_ACTION acceptee={}", acceptee as u8);
                false
            }
            Genre::OuvreApplication => {
                use crate::gui::window_manager::{CHEMIN_ASSISTANT, CHEMIN_FICHIERS, CHEMIN_REGLAGES};
                let nom = core::str::from_utf8(charge).unwrap_or_default();
                // Fichiers n'ouvre que Logiciels, pour un programme telecharge.
                let permis = self.image == CHEMIN_ASSISTANT || (self.image == CHEMIN_FICHIERS && nom == "Logiciels")
                    // Ce qui regle un constat (`agent-core`, `diagnostic::remede`).
                    || (self.image == CHEMIN_REGLAGES && ["Tâches", "Stockage", "Permissions"].contains(&nom));
                let acceptee = self.a_le_focus && permis && crate::gui::recherche::demande_application(nom);
                crate::serial_println!("BOUCHAUD_ASSISTANT_OUVRE acceptee={}", acceptee as u8);
                false
            }
            Genre::DemandeGeste => {
                if self.image == crate::gui::window_manager::CHEMIN_ASSISTANT { crate::gui::geste::demande(self.pid, charge, self.a_le_focus); }
                false
            }
            Genre::Navigateur => {
                use crate::gui::services::{demande, ARRETER, DEMARRER};
                let action = match charge { b"demarre" => DEMARRER, b"arrete" => ARRETER, _ => 0 };
                let acceptee = action != 0 && self.a_le_focus && self.image == crate::gui::window_manager::CHEMIN_INSIGHTS;
                if acceptee { demande(action); }
                crate::serial_println!("BOUCHAUD_NAVIGATEUR_DEMANDE action={} acceptee={}", action, acceptee as u8);
                false
            }
            Genre::Catalogue => {
                use crate::gui::{bibliotheque as b, window_manager::CHEMIN_CATALOGUE};
                let demande = core::str::from_utf8(charge).unwrap_or("?");
                if self.image != CHEMIN_CATALOGUE {
                    crate::serial_println!("BOUCHAUD_CATALOGUE acceptee=0 image={}", self.image);
                } else if demande.is_empty() {
                    let mut t = String::new();
                    for (n, chemin) in b::programmes_natifs() {
                        let Ok(Some(m)) = crate::kernel::exec::manifeste(n) else { continue };
                        let ligne = alloc::format!("{}\t{}\n", b::nom_natif(&chemin), m.version);
                        if t.len() + ligne.len() > proto::CHARGE_MAX as usize { break; }
                        t.push_str(&ligne);
                    }
                    self.envoie_etat_bureau(&t);
                } else {
                    let chemin = match demande.split_once('\t').filter(|_| self.a_le_focus) {
                        Some(("installe", f)) if f.ends_with(b::NATIVE) => crate::kernel::native::stockage::fichier_du_catalogue(f),
                        Some(("ouvre", nom)) => b::programmes_natifs().into_iter().map(|p| p.1).find(|c| b::nom_natif(c) == nom),
                        _ => None,
                    };
                    crate::serial_println!("BOUCHAUD_CATALOGUE acceptee={}", chemin.is_some() as u8);
                    // `ouvre_native` examine le fichier, puis pose la question.
                    if let Some(c) = chemin { crate::gui::apps::demande_native(c); }
                }
                false
            }
            Genre::Commande => {
                // Le premier echange precede le foyer ; il ne demande rien a executer.
                let permis = self.a_le_focus || charge.is_empty() || charge.last() == Some(&0);
                let acceptee = self.image == crate::gui::window_manager::CHEMIN_COMMANDE
                    && crate::gui::apps::terminal_exec::demande(self.pid, charge, permis);
                if !acceptee { crate::serial_println!("BOUCHAUD_COMMANDE_REFUS pid={} image={}", self.pid, self.image); }
                false
            }
            Genre::OuvreDocument => {
                let chemin = core::str::from_utf8(charge).ok()
                    .filter(|_| self.a_le_focus && [crate::gui::window_manager::CHEMIN_FICHIERS, crate::gui::window_manager::CHEMIN_COMMANDE].contains(&self.image.as_str()))
                    .and_then(|c| crate::fs::vfs_chemins::normalise_absolu(c).ok());
                crate::serial_println!("BOUCHAUD_FICHIERS_OUVRE acceptee={}", chemin.is_some() as u8);
                match chemin {
                    Some(c) if c.ends_with(crate::gui::bibliotheque::NATIVE) => crate::gui::apps::demande_native(crate::fs::dossiers::suit(c)),
                    Some(c) => crate::gui::apps::demande_notes(c),
                    None => {}
                }
                false
            }
            Genre::Previent => {
                use crate::gui::{atelier::notification::phrase, bibliotheque::NATIVE};
                // Une application POSIX choisit son titre : elle signerait ce qu'elle veut.
                let signee = self.image.ends_with(NATIVE) || self.image.starts_with("/bin/");
                let texte = phrase(charge);
                let suite = if !signee { "sans_nom" } else if texte.is_none() { "vide" } else if self.a_le_focus { "devant" }
                    else if self.image.ends_with(NATIVE) && crate::kernel::security::autorisations::muette(&self.image) { "muette" }
                    else if !self.cadence_avis.accepte(crate::kernel::timer::monotonic_ms()) { "trop" } else { "ok" };
                crate::serial_println!("BOUCHAUD_AVIS pid={} suite={}", self.pid, suite);
                if suite == "ok" { self.avis.extend(texte); }
                false
            }
            Genre::Telecharge => {
                use crate::gui::{bibliotheque::NATIVE, notifications::{pose, Cible, Icone}};
                let chemin = core::str::from_utf8(charge).ok().filter(|_| self.image == CHEMIN_NAVIGATEUR)
                    .and_then(|c| crate::fs::vfs_chemins::normalise_absolu(c).ok()).map(crate::fs::dossiers::suit)
                    .filter(|c| crate::fs::ramfs::fs().resolve(c, 0).is_some());
                crate::serial_println!("BOUCHAUD_TELECHARGE accepte={}", chemin.is_some() as u8);
                if let Some(c) = chemin {
                    let (dossier, nom) = c.rsplit_once('/').unwrap_or(("", &c));
                    let (dit, cible) = if c.ends_with(NATIVE) { ("Téléchargé. Cliquez pour l'installer.", Cible::Installation(c.clone())) }
                        else { ("Téléchargé. Cliquez pour ouvrir son dossier.", Cible::Dossier(dossier.into())) };
                    pose(Icone::Fichier, nom, dit, cible);
                }
                false
            }
            Genre::ReglageRadio => {
                let acceptee = self.a_le_focus && self.image == crate::gui::window_manager::CHEMIN_REGLAGES
                    && crate::drivers::radio_pilotage::demande(charge);
                // Ni le nom du reseau ni, surtout, le mot de passe.
                crate::serial_println!("BOUCHAUD_VISUELS_REGLAGE radio demande={} acceptee={}",
                    charge.first().copied().unwrap_or(0), acceptee as u8);
                false
            }
            Genre::EffaceDonnees => {
                let permis = self.a_le_focus && self.image == crate::gui::window_manager::CHEMIN_REGLAGES && charge == b"TOUT";
                if permis && crate::fs::persistance::demande_effacement() {
                    crate::gui::power_screen::begin();
                    crate::kernel::power::reboot();
                }
                crate::serial_println!("BOUCHAUD_EFFACEMENT refuse={}", if permis { "disque" } else { "client" });
                false
            }
            Genre::PressePapiersEcrit => {
                // Seul le client qui a le FOYER peut ecrire. Un client
                // d'arriere-plan qui le pourrait remplacerait silencieusement
                // ce que l'utilisateur vient de copier -- l'adresse d'un
                // virement, par exemple, par une autre --, et rien a l'ecran
                // ne le montrerait. C'est la moitie ecriture de la regle que
                // `gui::presse_papiers` explique ; la moitie lecture n'a pas
                // de code, parce qu'il n'existe aucun message de lecture.
                let demande = self.demande_copie.take();
                if self.a_le_focus || crate::gui::presse_papiers::livraison_tardive(
                    demande, crate::kernel::timer::monotonic_ms(), crate::gui::presse_papiers::generation(),
                ) {
                    self.generation_presse_papiers =
                        crate::gui::presse_papiers::ecrit(charge);
                } else {
                    crate::kernel::dmesg::log_fmt(format_args!(
                        "gui: presse-papiers refuse au client pid={} sans foyer ({} octets)",
                        self.pid,
                        charge.len()
                    ));
                }
                false
            }
            Genre::Close => {
                if crate::gui::services::racine() == self.pid {
                    // Le navigateur a fini son arrêt. Lire son vrai statut avant
                    // de récolter la session, même si le message Close est arrivé.
                    self.fermeture_volontaire |= charge == proto::FENETRE_PRINCIPALE.to_le_bytes();
                } else {
                    self.fermeture_demandee = true;
                }
                false
            }
            _ => false,
        }
    }

    /// Fait avancer le chronometre de chargement.
    ///
    /// Rend vrai si la jauge doit etre redessinee. La FIN d'une rafale de
    /// trames est un non-evenement : personne ne l'annonce, il faut donc venir
    /// la constater.
    pub fn tic_jauge(&mut self, maintenant_ms: u64) -> bool {
        let visible_avant = self.jauge.visible();
        self.jauge.tic(maintenant_ms);
        // Un chronometre qui tourne change a chaque trame ; une jauge qui
        // s'allume ou s'eteint change une fois.
        self.jauge.en_cours() || self.jauge.visible() != visible_avant
    }

    /// Delai avant de conclure qu'un client ne parle pas le protocole.
    ///
    /// # Ce que ce delai coute a l'utilisateur
    ///
    /// Tant qu'il court, le compositeur ne recopie PAS la surface du client :
    /// il attend d'y etre invite. Une fenetre dont le client ne parlera jamais
    /// reste donc vide pendant toute cette duree.
    ///
    /// Il valait six secondes, et le releve physique du 12 septembre 2026 les
    /// montre une par une : la fenetre du navigateur s'ouvre a 14:52:46, et il
    /// faut attendre 14:52:52 et la ligne « muet apres 6 s » pour que le
    /// premier pixel du navigateur atteigne l'ecran. Six secondes de fenetre
    /// vide a chaque lancement, alors que `BROWSER_HOST_INITIALIZED` tombe
    /// dans la SECONDE qui suit l'`execve` sur cette machine.
    ///
    /// # Pourquoi le raccourcir ne casse rien
    ///
    /// Le verdict de silence est REVISABLE, et c'est tout le propos de
    /// `VerdictProtocole` : un client qui se met a parler apres coup fait
    /// gagner `actif`, `muet` retombe, et la recomposition au rythme fixe
    /// s'arrete -- avec une ligne de journal pour le dire. Le seul cout d'un
    /// verdict rendu trop tot est donc quelques recopies de surface avant la
    /// revision, et une recopie coute desormais moins d'une milliseconde
    /// depuis que le framebuffer est ecrit en combine.
    ///
    /// Une seconde et demie laisse a un client bavard largement le temps de
    /// dire bonjour -- c'est son premier message, envoye des la connexion --
    /// et rend quatre secondes et demie a chaque ouverture de fenetre.
    const PATIENCE_MS: u64 = 1500;

    pub fn verifie_silence(&mut self) -> bool {
        if self.verdict.protocole_actif()
            || self.verdict.recompose_a_l_aveugle()
            || self.etat == Etat::Termine
        {
            return false;
        }
        let age = crate::kernel::timer::ticks().saturating_sub(self.debut);
        if age < crate::kernel::timer::ms_to_ticks(Self::PATIENCE_MS) {
            return false;
        }
        crate::kernel::dmesg::log_fmt(format_args!(
            "gui: client pid={} muet apres {} ms — composition au rythme fixe",
            self.pid,
            Self::PATIENCE_MS
        ));
        self.verdict.declare_muet();
        self.jauge.abandonne_demarrage();
        self.etat = Etat::Actif;
        self.abime_tout();
        true
    }

    pub fn etat_journal(&self, periode_ms: u64) -> String {
        let par_seconde = if periode_ms > 0 {
            self.trames * 1000 / periode_ms.max(1)
        } else {
            0
        };
        let silence = crate::kernel::timer::ticks().saturating_sub(self.derniere_trame);
        let silence_ms = if self.derniere_trame == 0 { 0 } else { silence };

        crate::kernel::perf::browser_report(self.pid, silence_ms);

        alloc::format!(
            "pid={} {} {} trames ({}/s, silence {} ms) recu {} o, envoye {} ev ({} perdus)",
            self.pid,
            match self.etat {
                Etat::Demarrage => "demarrage",
                Etat::Actif => "actif",
                Etat::Termine => "termine",
            },
            self.trames,
            par_seconde,
            silence_ms,
            self.octets_recus,
            self.evenements_envoyes,
            self.evenements_perdus,
        )
    }

    /// Une ligne par periode, puis les compteurs repartent.
    pub fn releve_au_journal(&mut self, periode_ms: u64) {
        crate::serial_println!("[gui] client {}", self.etat_journal(periode_ms));
        self.remet_compteurs();
    }

    pub fn remet_compteurs(&mut self) {
        self.trames = 0;
        self.octets_recus = 0;
        self.evenements_envoyes = 0;
        self.evenements_perdus = 0;
    }

    pub fn prend_degat(&mut self) -> Rect {
        core::mem::replace(&mut self.degat, Rect::default())
    }

    pub fn abime_tout(&mut self) {
        self.degat = self.surface_entiere();
    }

    /// Toute la zone logique du client, en coordonnees surface : ce qu'il faut
    /// remonter en texture quand on ne sait pas ce qu'il a peint.
    pub fn surface_entiere(&self) -> Rect {
        let (largeur, hauteur) = self.geometrie.logique();
        Rect::neuf(0, 0, largeur, hauteur)
    }

    /// Ce que le compositeur a le droit de recopier de la surface.
    ///
    /// BOUCHAUD_C14_SURFACE_ALLOUEE_AU_MAXIMUM_V1 : ni la zone utile, ni
    /// l'allocation. Juste apres un agrandissement, la fenetre est plus grande
    /// que ce que le client a peint, et la difference n'est pas de la matiere.
    pub fn composable(&self) -> (usize, usize) {
        let (largeur, hauteur) = self.geometrie.composable();
        (largeur as usize, hauteur as usize)
    }

    /// Annonce une nouvelle zone utile au client. Rend `true` si elle a change.
    ///
    /// Le `Configure` part ICI et nulle part ailleurs : c'est ce qui garantit
    /// qu'un client n'apprend jamais une taille que le compositeur n'a pas
    /// enregistree, et donc que les deux ne peuvent pas diverger.
    pub fn redimensionne(&mut self, largeur: usize, hauteur: usize, focus: bool) -> bool {
        if !self.geometrie.redimensionne(largeur as u32, hauteur as u32) {
            return false;
        }
        self.envoie_configuration(focus);
        true
    }

    /// Note le foyer et pousse le presse-papiers si ce client l'a manque.
    ///
    /// Appelee a chaque tour de composition, avant `pompe()`. Elle ne copie le
    /// contenu que lorsqu'il a REELLEMENT change pour ce client-la : comparer
    /// deux entiers soixante fois par seconde et par client est gratuit,
    /// recopier quatre kibioctets ne l'est pas.
    ///
    /// Rien n'est pousse a un client sans foyer. C'est la moitie lecture de la
    /// regle expliquee dans `gui::presse_papiers` : un programme en
    /// arriere-plan ne voit jamais passer ce que l'utilisateur copie ailleurs.
    pub fn synchronise_presse_papiers(&mut self, focus: bool) {
        if self.a_le_focus != focus || self.frequence_annoncee != frequence_ecran() {
            self.envoie_configuration(focus);
        }
        self.a_le_focus = focus;
        if !focus {
            return;
        }
        if crate::gui::presse_papiers::generation() == self.generation_presse_papiers {
            return;
        }
        let (octets, generation) = crate::gui::presse_papiers::lit();
        if self.envoie(Genre::PressePapiers, &octets) {
            // La generation ne s'enregistre QUE si le message est parti : un
            // canal plein le perdrait, et le client collerait alors un contenu
            // perime sans que rien ne le rattrape.
            self.generation_presse_papiers = generation;
        }
    }

    /// Demande un onglet sur `url`. Faux si ce navigateur ne sait pas le faire
    /// ou si la demande n'est pas partie : l'appelant ouvre alors une fenetre.
    pub fn ouvre_onglet(&mut self, url: &str) -> bool {
        self.onglets && url.len() <= proto::CHARGE_MAX as usize
            && self.envoie(Genre::OuvreOnglet, url.as_bytes())
    }

    /// BOUCHAUD_BUREAU_RING3_2A : le canal client -> compositeur, pour qu'un
    /// compositeur ring 3 sache, sans prendre le client, s'il a a lire. Une
    /// ecriture du client y publie l'activite native (`reveille_natif`).
    pub fn canal_entrant_natif(&self) -> Arc<SpinLock<Canal>> {
        self.vers_wm.lock().reveille_natif = true;
        self.vers_wm.clone()
    }

    /// La zone utile courante (ce que le dernier `Configure` a annonce).
    pub fn zone_utile(&self) -> (u32, u32) {
        self.geometrie.logique()
    }

    /// Trames livrees (`FrameReady`) depuis le lancement ou la derniere remise.
    pub fn trames_livrees(&self) -> u64 {
        self.trames
    }

    /// Le processus client est-il sorti ? Lecture seule : ne recolte rien,
    /// ne relance rien (c'est le role de `vivant`).
    pub fn sorti(&self) -> bool {
        self.etat == Etat::Termine || task::code_de_sortie(self.pid).is_some()
    }

    pub fn vivant(&mut self) -> bool {
        if self.etat == Etat::Termine {
            return false;
        }
        if let Some(code) = task::code_de_sortie(self.pid) {
            crate::kernel::perf::browser_process_exit(self.pid, code);
            crate::kernel::dmesg::log_fmt(format_args!(
                "gui: client pid={} termine (code {})",
                self.pid, code
            ));
            crate::gui::services::sortie_courtier(self.pid, code, self.fermeture_volontaire);
            self.etat = Etat::Termine;
            self.sorti_seul = (!self.fermeture_volontaire && !self.fermeture_demandee).then_some(code);
            let arbre = task::arbre_de(self.pid);
            // BOUCHAUD_BUREAU_RING3_MORT_ISOLEE_V1 : la mort d'UN client
            // n'arrete que SON arbre. Avant, `services::arrete()` tuait ici,
            // sans condition, l'arbre du navigateur enregistre -- quel que
            // soit le client mort : la mire qui faute emportait Ladybird
            // (banc ladybird / bureau ring 3, run 43088438133). Le navigateur
            // n'est arrete que si c'est LUI qui vient de sortir.
            crate::gui::services::oublie_racine(self.pid);
            for pid in &arbre {
                task::tue_processus(*pid, 0);
            }
            task::nettoie_zombies();
            for pid in arbre { task::collect_child(pid); }
            return false;
        }
        true
    }

    /// BOUCHAUD_INCIDENT_V1 : si sa fenetre s'en va sans que personne ne l'ait
    /// fermee, le systeme le dit. `titre` : celui de la fenetre.
    pub fn explique_sa_fin(&mut self, titre: &str) {
        use crate::gui::{bibliotheque, notifications::Cible};
        let Some(code) = self.sorti_seul.take() else { return };
        let native = self.image.ends_with(bibliotheque::NATIVE);
        // Le titre est a l'application ; le nom d'une native est a son fichier.
        let nom = if native { bibliotheque::nom_natif(&self.image) } else { titre };
        let (l, h) = self.zone_utile();
        let rouvre = if self.environnement { Cible::Aucune }
            else { Cible::Application { chemin: self.image.clone(), titre: String::from(nom), zone: (l as i32, h as i32) } };
        let ouverte = crate::kernel::timer::monotonic_ms().saturating_sub(self.naissance_ms);
        let incident = crate::kernel::incidents::constate(self.pid, code, nom, native, ouverte, rouvre);
        if native && self.protocole_actif() && (!incident || ouverte >= crate::gui::epreuve::ESSAI_MS) {
            crate::gui::epreuve::reussie(&self.image);
        }
    }

    pub fn termine(&mut self) {
        // BOUCHAUD_P0_REMOTE_CONTROL_V1_2_IDEMPOTENT_TERMINE
        // `wins.retain` detruit le Client et son Drop rappelle termine(). Le
        // second passage ne doit ni recalculer l'arbre ni recolter une seconde
        // fois des PID deja detaches.
        if self.etat == Etat::Termine {
            return;
        }
        self.etat = Etat::Termine;
        // La personne la ferme, et elle s'etait ouverte (BOUCHAUD_EPREUVE_V1).
        if self.image.ends_with(crate::gui::bibliotheque::NATIVE) && self.protocole_actif() { crate::gui::epreuve::reussie(&self.image); }
        RACINES.lock().retain(|r| r.0 != self.pid);
        // Le navigateur a une seule instance et son propre arret : immediat.
        if crate::gui::services::racine() == self.pid {
            crate::gui::services::enregistre(0);
            crate::kernel::fermeture::arrete_arbre(self.pid);
        } else {
            crate::kernel::fermeture::client(self.pid);
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.clot_composition();
        // Ce qu'on lui envoyait et qu'elle n'a pas pris rend sa place.
        if self.image.ends_with(crate::gui::bibliotheque::NATIVE) { crate::kernel::native::partage::renonce(&self.image); }
        crate::gui::geste::oublie(self.pid);
        crate::gui::apps::terminal_exec::oublie(self.pid);
        if self.mesure || self.surface.tampons > 1 {
            let b = self.bilan;
            crate::serial_println!(
                "GUI_SURFACE_BILAN pid={} offerts={} tampons={} trames={} liberations={} liberations_retardees={} \
                 hors_bornes={} ecritures_sur_face={} ecritures_sans_liberation={} compositions_lues={} compositions_mixtes={}",
                self.pid, self.surface.tampons, self.tampons.nombre(), b.trames, b.liberations,
                b.liberations_retardees, b.hors_bornes, b.ecritures_sur_face, b.ecritures_sans_liberation,
                b.compositions_lues, b.compositions_mixtes
            );
        }
        self.termine();
    }
}

/// BOUCHAUD_ATELIER_DURABLE_V1 : l'IDE trouve Cargo, et les reglages et
/// sessions des outils vivent avec les projets, sur STATE.
/// BOUCHAUD_PROFIL_DURABLE_V1 -- cookies, historique et reglages du navigateur
/// survivent au redemarrage des que le disque est monte.
///
/// Le bureau demande un profil en memoire parce qu'il arrive AVANT le disque
/// (`stage2.rs`). Le montage fini, plus rien ne reecrira `/persist` sous une
/// base ouverte. Les telechargements vont sur le grand volume : dans la zone
/// `/persist` (64 Mio), un seul gros fichier empecherait de garder le reste.
fn applique_profil_durable(base: &mut Vec<String>) {
    use crate::fs::persistance::{etat_montage, EtatMontage};
    const EPHEMERE: &str = "BOUCHAUD_LADYBIRD_EPHEMERAL=1";
    if !base.iter().any(|e| e == EPHEMERE) {
        return;
    }
    let durable = matches!(etat_montage(), EtatMontage::Neuf | EtatMontage::Restaure)
        && !crate::platform::pc::installation::montage_en_cours()
        && crate::fs::atelier::pret();
    crate::serial_println!("BOUCHAUD_PROFIL_NAVIGATEUR durable={}", durable as u8);
    if durable {
        base.retain(|e| e != EPHEMERE);
        base.push(alloc::format!("BOUCHAUD_TELECHARGEMENTS={}/{}", crate::fs::atelier::RACINE,
            crate::fs::dossiers::TELECHARGEMENTS_DU_NAVIGATEUR));
    }
}

#[cfg(volume_rr_rust)]
fn applique_atelier(base: &mut Vec<String>, env_sup: &[String]) {
    if !env_sup.iter().any(|e| e == "CARGO_HOME=/usr/lib/rust/cargo-home") {
        return;
    }
    // getenv retient la premiere occurrence. Dans Xvfb, ne pas laisser
    // le pilote framebuffer du shell masquer le pilote SDL de l'IDE.
    if env_sup.iter().any(|e| e.starts_with("SDL_VIDEODRIVER=")) {
        base.retain(|e| !e.starts_with("SDL_VIDEODRIVER=") && !e.starts_with("SDL_FBDEV="));
    }
    if let Some(path) = base.iter_mut().find(|e| e.starts_with("PATH=")) {
        path.insert_str(5, "/usr/lib/rust/bin:");
    }
    if crate::fs::atelier::pret() {
        base.retain(|e| !e.starts_with("HOME="));
        base.push(alloc::format!("HOME={}", crate::fs::atelier::RACINE));
    }
}

/// BOUCHAUD_NAVIGATEUR_URL_DISTANTE_V1 : l'URL demandee par BRDP (commande
/// LAB) remplace la page d'accueil pour CETTE session. `getenv` rend la
/// premiere occurrence : l'ancienne valeur est retiree, pas masquee. Ne
/// touche QUE `BOUCHAUD_M9_URL` : le profil mimalloc C22 qui suit reste seul
/// juge de ses deux variables (voir `test_c22_purge_runtime.py`).
fn applique_url_distante(base: &mut Vec<String>) {
    if let Some(url) = crate::gui::services::prend_url() {
        base.retain(|e| !e.starts_with("BOUCHAUD_M9_URL="));
        crate::serial_println!("BOUCHAUD_NAVIGATEUR_URL_OUVERTE url={}", url);
        base.push(alloc::format!("BOUCHAUD_M9_URL={}", url));
    }
}
