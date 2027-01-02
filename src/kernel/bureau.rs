// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_BUREAU_RING3_V1 -- `/bin/bureau`, vu du noyau.
//!
//! Le fil « desktop » le lance, le sert et le relance. Un appel du bureau est une ligne
//! de `userland/services/commun/bureau_table.rs` et rien d'autre. Ce qui ne fait que
//! dessiner, lire une horloge ou parler a une fenetre s'execute dans l'appel ; ce qui
//! lance, demande ou ecrit s'execute sur le fil « desktop », avec son identite et non
//! celle du programme.
//!
//! Le noyau garde les applications ouvertes : si le bureau tombe, elles restent.

use alloc::{collections::BTreeMap, format, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

use super::security::{natif::Manifeste, policy};
use super::sync::{SleepMutex, SpinLock, WaitQueue};
use super::{exec, task, timer};
use crate::gui::client::{Client, Etat};
use crate::kernel::abi::errno;

#[macro_use]
#[path = "../../userland/services/commun/paquet.rs"]
mod paquet;
use paquet::{Lu, Paquet};
include!("../../userland/services/commun/bureau_types.rs");

pub const PROGRAMME: &str = "/bin/bureau";
/// Une image de fond, et la meme floutee, d'un ecran 4K.
const ENTREE_MAX: usize = 80 << 20;
/// `appel.rs` : reprendre une reponse qui ne tenait pas.
const REPRENDS: u16 = u16::MAX;
/// Du noyau a lui-meme : redessiner le panneau scelle (`question::scelle`).
const SCELLE: u16 = u16::MAX - 1;
/// Il tombe plus souvent : les applications se ferment et les essais s'espacent.
const CHUTES: usize = 4;
const EN_MS: u64 = 60_000;
/// Il appelle le noyau plusieurs fois par seconde, meme au repos : muet, il est bloque.
const MUET_MS: u64 = 20_000;
/// Son dernier appel.
static VU_A: AtomicU64 = AtomicU64::new(0);

static PID: AtomicU32 = AtomicU32::new(0);
/// Le fil qui a fait le premier appel : le seul qui en fasse.
static FIL: AtomicUsize = AtomicUsize::new(0);
static PRET: AtomicBool = AtomicBool::new(false);
static QUITTE: AtomicBool = AtomicBool::new(false);
static CAUSE: SpinLock<String> = SpinLock::new(String::new());
static TROP_LONGUE: SpinLock<Vec<u8>> = SpinLock::new(Vec::new());

/// Le bureau est un programme, et il tourne.
pub fn actif() -> bool { PID.load(Acquire) != 0 }

// --- L'appel -------------------------------------------------------------------------

/// Un appel confie au fil « desktop », et sa reponse.
static CONFIE: SpinLock<Option<(u16, Vec<u8>)>> = SpinLock::new(None);
static RENDU: SpinLock<Option<Option<Vec<u8>>>> = SpinLock::new(None);
static DEMANDE: WaitQueue = WaitQueue::new();
static REPONSE: WaitQueue = WaitQueue::new();

/// `BUREAU(numero, entree, longueur, sortie, place)` -> octets de la reponse, ou moins
/// sa longueur quand elle ne tient pas.
pub fn appel(args: [u64; 6]) -> i64 {
    let pid = task::current_process_local().map_or(0, |p| p.pid);
    // Un seul programme, et son premier fil seul : aucun autre ne guette ce que la
    // personne tape pendant qu'elle repond a une question.
    let fil = task::try_current().map_or(0, |t| t as *const _ as usize);
    if pid == 0 || pid != PID.load(Acquire) || FIL.compare_exchange(0, fil, AcqRel, Acquire).is_err_and(|f| f != fil) { return -errno::EPERM; }
    // La sante du systeme se juge sur le bureau, pas sur le fil qui le sert.
    task::note_wm_heartbeat();
    VU_A.store(timer::monotonic_ms(), Release);
    let (numero, longueur, place) = (args[0] as u16, args[2] as usize, args[4] as usize);
    if args[0] > REPRENDS as u64 || numero == SCELLE || longueur > ENTREE_MAX { return -errno::EINVAL; }
    let reponse = if numero == REPRENDS {
        core::mem::take(&mut *TROP_LONGUE.lock())
    } else {
        let entree = if longueur == 0 { Vec::new() } else {
            match super::abi::user_read(args[1], longueur) { Some(e) => e, None => return -errno::EFAULT }
        };
        let faite = if direct(numero) { execute(numero, &entree) } else { confie(numero, entree) };
        // La question a change : elle est a l'ecran avant que le bureau reprenne la main.
        if crate::gui::question::a_sceller() { let _ = confie(SCELLE, Vec::new()); }
        match faite {
            Some(r) => r,
            None => {
                crate::serial_println!("BOUCHAUD_BUREAU_RING3 appel={} octets={} illisible", numero, longueur);
                return -errno::EINVAL;
            }
        }
    };
    if reponse.len() > place {
        let n = reponse.len() as i64;
        *TROP_LONGUE.lock() = reponse;
        return -n.max(4097);
    }
    if !reponse.is_empty() && !super::abi::user_write(args[3], &reponse) { return -errno::EFAULT; }
    reponse.len() as i64
}

fn confie(numero: u16, entree: Vec<u8>) -> Option<Vec<u8>> {
    let billet = REPONSE.ticket();
    *RENDU.lock() = None;
    *CONFIE.lock() = Some((numero, entree));
    DEMANDE.wake_all();
    let mut billet = billet;
    loop {
        if let Some(r) = RENDU.lock().take() { return r; }
        REPONSE.wait_noyau(billet);
        billet = REPONSE.ticket();
    }
}

macro_rules! appels {
    ($($nom:ident($($a:ident: $t:ty),* $(,)?) -> $r:ty = $e:expr;)*) => {
        #[allow(non_camel_case_types, clippy::enum_variant_names)]
        #[derive(Clone, Copy)]
        #[repr(u16)]
        enum Numero { $($nom),* }
        const NOMBRE: usize = [$(stringify!($nom)),*].len();

        #[allow(unreachable_code, unused_variables, clippy::let_unit_value)]
        fn execute(numero: u16, entree: &[u8]) -> Option<Vec<u8>> {
            let mut l = Lu::neuf(entree);
            let mut s = Vec::new();
            $(if numero == Numero::$nom as u16 {
                $(let $a: $t = Paquet::lit(&mut l)?;)*
                let r: $r = $e;
                r.met(&mut s);
                return Some(s);
            })*
            None
        }
    };
}
include!("../../userland/services/commun/bureau_table.rs");

fn prend_l_ecran(n: u16) -> bool {
    use Numero::*;
    [verrouille, protege, veille_dort, arret_cede, arret_commence, arret_bureau_peint, eteint, redemarre].iter().any(|d| *d as u16 == n)
}

/// Ce qui s'execute dans l'appel : ni lancement, ni question, ni ecriture durable.
fn direct(n: u16) -> bool {
    use Numero::*;
    const DIRECTS: &[Numero] = &[ecran, ecran_present, ecran_present_rect, ecran_debut_trame, ecran_fin_trame, ecran_fin_trame_gpu, ecran_etat,
        ecran_mesures, curseur_pose, loupe_vise, curseur_cache, composition_virgl, composition_compteurs, surface_oubliee, sdma_en_service,
        amd_ouvert, fond_etat, fond_pret, fond_suspend, fond_depose, fond_prepare, fond_calque, moteur_graphique_attendu, cadence_amorce,
        cadence_oublie, cadence_compteur, cadence_front, cadence_front_recent, cadence_mhz, cadence_mesure, mode_echeance, mode_max_mhz,
        souris, souris_molette, souris_mouvement, souris_injecte, touche, billet, dort, reveils, signale, usb_etat, client_etat,
        client_pompe, client_configure, client_pointeur, client_molette, client_touche, client_retaille, client_silence, client_lu,
        choisit_actif, question_vue, question_avance, bulles_vue, bulles_avance, arret_ecran, veille_demandee, son, radio_etat, reseau,
        batterie, horloge, mesures, direct_actif, direct_trame, direct_presente, direct_observation, trame_mesuree, fenetres, bureau_vu, ressenti,
        demandes, ecrit_journal];
    DIRECTS.iter().any(|d| *d as u16 == n)
}

// --- Le fil « desktop » ----------------------------------------------------------------

/// Tient le bureau dans son programme, jusqu'a ce que la personne le quitte. Il n'y en a
/// pas d'autre : un secours dans le noyau y ramenerait la meme faute.
pub fn tient() {
    // Le programme et le noyau partagent le tampon arriere : il en faut un.
    crate::drivers::gfx::partage_le_tampon(true);
    crate::gui::framebuffer::enter();
    if crate::platform::pc::stage2::legacy_ps2_souris() { crate::drivers::mouse::init(); }
    let _ = super::abi::realtime_ns();
    let _ = crate::fs::dossiers::prepare_session();
    crate::gui::reprise::admis();
    let mut chutes: Vec<u64> = Vec::new();
    while let Err(cause) = vie() {
        let t = timer::monotonic_ms();
        chutes.retain(|c| t.saturating_sub(*c) < EN_MS);
        chutes.push(t);
        crate::serial_println!("BOUCHAUD_BUREAU_RING3 tombe cause=\"{}\" chutes={} applications={}", cause, chutes.len(), clients::nombre());
        if chutes.len() >= CHUTES {
            // Une application le fait peut-etre tomber : il repart sans elles, et sans se presser.
            clients::ferme_tout();
            annonce("Le bureau ne démarre pas. Nouvel essai dans quelques secondes.");
            task::sleep_ticks(timer::ms_to_ticks(5_000));
        }
        *CAUSE.lock() = cause;
    }
    clients::ferme_tout();
}

fn annonce(texte: &str) {
    use crate::drivers::gfx;
    gfx::clear(0);
    let l = gfx::text_width(texte, 20.0, false);
    gfx::draw_text_prop(gfx::width().saturating_sub(l) / 2, gfx::height() / 2, texte, 0xE6EDF3, 20.0, false);
    gfx::present();
}

/// Le fil « desktop » a panique : son programme part avant que rien d'autre ne lise le
/// clavier, l'ecran de mot de passe d'abord.
pub fn congedie() {
    let pid = PID.swap(0, AcqRel);
    if pid == 0 { return; }
    task::tue_processus(pid, 137);
    let fin = timer::monotonic_ms() + 2_000;
    while task::code_de_sortie(pid).is_none() && timer::monotonic_ms() < fin { task::sleep_ticks(1); }
    task::collect_child(pid);
}

/// Le fil « desktop » a panique : combien de fenetres restent. `None` : le bureau
/// n'etait pas dans son programme.
pub fn releve(garde: bool, cause: &str) -> Option<usize> {
    if !actif() { return None; }
    let n = clients::fenetres();
    *CAUSE.lock() = String::from(cause);
    if !garde { clients::ferme_tout(); }
    Some(n)
}

/// Une vie du programme. `Err` : ce qui l'a fait tomber.
fn vie() -> Result<(), String> {
    VU_A.store(timer::monotonic_ms(), Release);
    QUITTE.store(false, Release);
    FIL.store(0, Release);
    (*CONFIE.lock(), *RENDU.lock()) = (None, None);
    let mut prepare = |p: &task::Process| {
        let anciens = {
            let mut t = p.files.lock();
            [0, 1, 2].map(|n| t.set(n, super::fd::FileDesc::new(super::fd::FdKind::Null)))
        };
        super::fd::ferme_hors_verrou(anciens.into_iter().flatten());
        policy::confine_natif(p, Manifeste {
            nom: String::from("Bureau"), version: String::from("1"), api: (1, 0), reseau: Vec::new(), documents: false,
            cles: false, ecoute: None, recoit: Vec::new(), maj: None,
        });
        // Avant son premier appel.
        PID.store(p.pid, Release);
        Vec::new()
    };
    let pid = exec::lance_detache(PROGRAMME, &[String::from(PROGRAMME)], &[], 0, &mut prepare)
        .map_err(|e| { PID.store(0, Release); format!("lancement : {e}") })?;
    crate::serial_println!("BOUCHAUD_BUREAU_RING3 programme={} pid={} confine=1 appels={}", PROGRAMME, pid, NOMBRE);
    let mut menage = 0;
    let code = loop {
        let billet = DEMANDE.ticket();
        let confie = CONFIE.lock().take();
        if let Some((numero, entree)) = confie {
            // Le verrou, la veille et l'arret prennent tout l'ecran.
            if prend_l_ecran(numero) { crate::drivers::gfx::sceau::leve(); }
            let r = if numero == SCELLE { crate::gui::question::scelle(); Some(Vec::new()) } else { execute(numero, &entree) };
            VU_A.store(timer::monotonic_ms(), Release);
            *RENDU.lock() = Some(r);
            REPONSE.wake_all();
            continue;
        }
        if let Some(code) = task::code_de_sortie(pid) { break code; }
        let t = timer::monotonic_ms();
        if t.saturating_sub(VU_A.load(Acquire)) > MUET_MS {
            crate::serial_println!("BOUCHAUD_BUREAU_RING3 muet_ms={}", MUET_MS);
            task::tue_processus(pid, 137);
            VU_A.store(t, Release);
        }
        if t >= menage {
            tour(t);
            menage = t + 20;
        }
        DEMANDE.wait_until_noyau(billet, timer::monotonic_ns() + 20_000_000);
    };
    PID.store(0, Release);
    crate::drivers::gfx::sceau::leve();
    task::collect_child(pid);
    if QUITTE.load(Acquire) && code == 0 { return Ok(()); }
    Err(match code { 3 => String::from("l'écran lui est refusé"), 4 => String::from("un appel refusé"), c => format!("code {c}") })
}

/// Ce que le noyau faisait entre deux images.
fn tour(t: u64) {
    super::panique_voulue::execute();
    super::releve::essai("bureau");
    if super::releve::essai_pris("bureau-programme") { task::tue_processus(PID.load(Acquire), 137); }
    if !crate::drivers::xhci_active::fil_hid_actif() { crate::drivers::xhci_active::poll(); }
    for c in crate::drivers::xhci_active::prends_changements() { crate::gui::notifications::annonce_usb(&c); }
    super::blackbox::filet_de_securite(crate::gui::window_manager::SILENCE_ENREGISTREUR_NS);
    super::historique::tour(t);
    super::pourquoi::tour(t);
    let _ = crate::fs::cle_usb::tour();
    task::nettoie_zombies();
    static RELEVE: AtomicU64 = AtomicU64::new(0);
    let periode = t - RELEVE.load(Relaxed);
    if periode >= crate::gui::politique::PERIODE_RELEVE_MS {
        RELEVE.store(t, Relaxed);
        crate::gui::charge::releve();
        crate::drivers::virtio_gpu::releve_commandes();
        clients::releve_au_journal(periode);
    }
}

fn bureau_pret(ouvert: bool) {
    if !ouvert { QUITTE.store(true, Release); }
    if ouvert && !PRET.swap(true, AcqRel) { crate::serial_println!("BOUCHAUD_BUREAU_RING3 pret=1"); }
    super::security::autorisations::bureau_ouvert(ouvert);
}

fn dort(billet: (u64, u64), echeance: u64) -> u8 {
    use super::sync::reveil::{Billet, Fin, INTERFACE};
    let fin = timer::monotonic_ns().saturating_add(1_000_000_000).min(echeance);
    match INTERFACE.attends(Billet::de_brut(billet), fin) { Fin::DejaSignale => 0, Fin::Signale => 1, Fin::Echeance => 2 }
}

fn reveils() -> ((u64, u64, u64, u64), (u64, u64, u64, bool), Vec<u64>) {
    use super::sync::reveil::{Source, INTERFACE as I};
    (I.statistiques(), I.irq_statistiques(),
        [Source::Clavier, Source::Souris, Source::Client, Source::Fenetre, Source::Explicite].map(|s| I.invalidations(s)).to_vec())
}

/// Son journal, sans rien qui puisse passer pour une autre source.
fn journal(texte: &str) {
    for l in texte.lines().take(8) {
        let l: String = l.chars().take(1024).map(|c| if c.is_control() { ' ' } else { c }).collect();
        crate::serial_println!("{}", l);
    }
}

fn demandes() -> Demandes {
    use crate::gui::{apps, bibliotheque, reglage_demande, recherche};
    Demandes {
        application: bibliotheque::prend_demande(),
        par_nom: recherche::prends_rang(),
        fermeture: recherche::prends_fermeture(),
        dossier: crate::fs::cle_usb::prends_ouverture(),
        notes: apps::prends_demande_notes(),
        native: apps::prends_demande_native(),
        document: super::native::partage::a_ouvrir(),
        reglages: reglage_demande::prends_reglages().into_iter().map(|(r, ou)| (r, ou == super::historique::ANNULATION)).collect(),
        #[cfg(volume_rr_rust)]
        connexion: crate::gui::connexion::prend().map(|(n, u)| (String::from(n), u)),
        #[cfg(not(volume_rr_rust))]
        connexion: None,
    }
}

// --- Ce que la barre montre --------------------------------------------------------------

fn reseau() -> Reseau {
    use crate::{drivers::e1000, net};
    use net::Demarrage as D;
    let q = net::qualite_lien();
    Reseau {
        etape: match net::etat_demarrage() { D::SansCarte => 0, D::CarteRefusee => 1, D::LienBas => 2, D::SansBail => 3, D::SansConfiguration => 4, D::Pret => 5 },
        carte: net::carte_presente(), connecte: net::connecte(), bail: net::bail_obtenu(), ipv4: net::ipv4_ready(),
        par_wifi: e1000::wifi_porte_le_trafic(), lien: e1000::link_up(), pilote: String::from(e1000::nom_pilote()),
        nom: net::nom_reseau(), adresse: net::our_ip(), qualite: (q.vitesse_mbps as u32, q.duplex_complet, q.trames_perdues as u32),
    }
}

fn mesures() -> Mesures {
    let m = super::system_metrics::current().unwrap_or_default();
    Mesures { cpu: m.cpu_busy_pct.map(|c| c as u8), ram_utilisee: m.ram_used_bytes, ram_totale: m.ram_total_bytes, charge: timer::cpu_load_pct() as u8 }
}

fn machine() -> (usize, u64, bool, bool, usize, bool) {
    use crate::platform::pc::{hardware_facts as h, installation};
    (h::reported_cpus() as usize, h::usable_ram_bytes(), h::xhci_active(), h::xhci_present(), h::xhci_connected_ports() as usize, installation::montage_en_cours())
}

fn disque_etat() -> (u8, bool, bool, bool) { (0, crate::fs::atelier::pret(), crate::fs::atelier::connu(), crate::fs::atelier::ferme()) }

fn bibliotheque() -> Vec<Installee> {
    use crate::gui::bibliotheque as b;
    b::rafraichit();
    b::liste().iter().map(|a| Installee { id: a.id.clone(), nom: a.nom.clone(), exec: a.exec.clone(), icone: a.icone.clone(), image: a.image.clone() }).collect()
}

fn dossiers() -> (String, String, Vec<String>, String) {
    let durables = {
        let fs = crate::fs::ramfs::fs();
        [crate::fs::persistance::RACINE, crate::fs::atelier::RACINE].into_iter()
            .filter(|r| fs.resolve(r, 0).is_some_and(|n| fs.racine_durable(n).is_some())).map(String::from).collect()
    };
    (crate::fs::dossiers::dossier_personnel(), crate::users::session().home(), durables,
        super::native::stockage::dossier_applications().unwrap_or_default())
}

mod fichiers {
    //! Des noms, comme la recherche en montre ; le contenu de ce que le bureau dessine,
    //! et de rien d'autre.
    use super::*;
    use crate::fs::ramfs::{fs, NodeKind};

    const LISIBLES: [&str; 3] = ["/etc/bouchaud/", "/usr/share/", "/home/atelier/Applications/.maison/.local/share/frame-rust/"];

    fn genre(k: NodeKind) -> u8 { match k { NodeKind::File => 0, NodeKind::Dir => 1, NodeKind::Lien => 2, _ => 3 } }

    pub fn nature(chemin: &str) -> Option<u8> {
        let fs = fs();
        fs.resolve_checked(chemin, 0).ok().map(|n| genre(fs.nodes[n].kind))
    }

    pub fn enfants(chemin: &str) -> Vec<(String, u8)> {
        let fs = fs();
        let Some(dossier) = fs.resolve_checked(chemin, 0).ok() else { return Vec::new() };
        fs.enfants_lisibles(dossier).map(|e| e.into_iter().map(|n| (String::from(fs.nodes[n].name_str()), genre(fs.nodes[n].kind))).collect()).unwrap_or_default()
    }

    pub fn contenu(chemin: &str, debut: usize, taille: usize) -> Option<Vec<u8>> {
        if !LISIBLES.iter().any(|r| chemin.starts_with(r)) || chemin.split('/').any(|m| m == "..") { return None; }
        let n = {
            let fs = fs();
            let n = fs.resolve_checked(chemin, 0).ok()?;
            (fs.nodes[n].kind == NodeKind::File).then_some(n)?
        };
        if debut == 0 && taille == usize::MAX { return crate::fs::backing::contenu(n); }
        let mut v = alloc::vec![0u8; taille.min(16 << 20)];
        let lus = crate::fs::backing::read_at(n, debut, &mut v);
        v.truncate(lus);
        Some(v)
    }
}

// --- L'ecran -----------------------------------------------------------------------------

mod ecran {
    use super::*;
    use crate::drivers::{amd, gfx, virtio_gpu::CoucheGpu};

    /// Projette le tampon que le noyau montre : aucune copie de plus.
    pub fn projette() -> Result<(u64, u32, u32), String> {
        let (objet, decalage) = gfx::tampon_partage().ok_or_else(|| String::from("aucun tampon à partager"))?;
        let super::super::native::object::Object::SharedRegion(region) = objet.as_ref() else { return Err(String::from("tampon")) };
        let (phys, longueur) = region.projection().ok_or_else(|| String::from("tampon hors de la mémoire physique"))?;
        let ou = super::super::projection::projette_region(phys, longueur, true, Arc::clone(&objet)).map_err(|_| String::from("projection refusée"))?;
        Ok((ou + decalage as u64, gfx::width() as u32, gfx::height() as u32))
    }

    pub fn fin_trame_gpu(couches: &[Couche]) -> bool {
        let tenus: Vec<_> = couches.iter().filter_map(|c| clients::de(c.pid)).collect();
        if tenus.len() != couches.len() { return false; }
        let gardes: Vec<_> = tenus.iter().map(|c| c.lock()).collect();
        let liste: Vec<CoucheGpu> = couches.iter().zip(&gardes).map(|(c, client)| CoucheGpu { face: c.face.min(client.surface.tampons as u32 - 1), ..client.couche(c.sale, c.origine, &c.visibles) }).collect();
        gfx::fin_trame_gpu(&liste)
    }

    pub fn fond_etat() -> (bool, bool, R, [R; amd::bureau::ZONES_MAX], usize) {
        let (zones, n) = amd::bureau::zones();
        (amd::bureau::image_voulue(), amd::bureau::en_service(), amd::bureau::vitre(), zones, n)
    }

    pub fn pose_curseur(x: usize, y: usize) -> bool {
        gfx::sceau::place_le_curseur(x, y, |x, y| crate::drivers::virtio_gpu::curseur_materiel_pose(x, y) || crate::drivers::dcn_curseur::pose(x, y))
    }

    /// Le bureau ne detourne pas la loupe pendant une question.
    pub fn vise(x: usize, y: usize) {
        let (x, y) = if gfx::sceau::actif() { crate::drivers::mouse::pos() } else { (x, y) };
        crate::gui::atelier::loupe::vise(x, y);
    }

    /// Le noyau dessine ses propres panneaux, dans la decoupe du bureau.
    pub fn avec_clip(c: Clip, dessine: impl FnOnce()) {
        let (l, h) = (gfx::width(), gfx::height());
        let (x1, y1) = (c.x1.min(l), c.y1.min(h));
        gfx::set_clip(c.x0.min(x1), c.y0.min(y1), x1.saturating_sub(c.x0), y1.saturating_sub(c.y0));
        dessine();
        gfx::reset_clip();
    }
}

// --- Les entrees -------------------------------------------------------------------------

mod gestes {
    //! Une reponse a une question doit venir de la personne : d'un appui de la souris, ou
    //! de la touche que le noyau vient de donner au bureau. Le programme ne peut que la
    //! transmettre.
    use super::*;

    static TOUCHE: SpinLock<Option<Touche>> = SpinLock::new(None);
    static APPUIS: AtomicU64 = AtomicU64::new(0);
    /// Le pointeur au clavier : une souris a lui, quel que soit le numero que dit le bureau.
    static SOURCE: AtomicUsize = AtomicUsize::new(0);

    pub fn touche() -> Option<Touche> {
        let t = crate::drivers::keyboard::try_key_event().map(Touche::de);
        *TOUCHE.lock() = t.clone();
        t
    }

    pub fn est_la_derniere(t: &Touche) -> bool { TOUCHE.lock().take().is_some_and(|d| d == *t) }

    /// Un appui de la personne depuis la derniere reponse : ou, et QUAND il a eu lieu.
    /// Anterieur a la question, ou trop proche, il tombe dans son delai de garde ;
    /// transmis en retard, il vaut toujours a l'endroit ou elle a appuye.
    pub fn appui() -> Option<crate::drivers::mouse::Appui> {
        let a = crate::drivers::mouse::appui_de_la_personne();
        (APPUIS.swap(a.numero, AcqRel) != a.numero).then_some(a)
    }

    pub fn change(oui: bool) -> bool {
        if oui { crate::gui::question::note_change(); }
        oui
    }

    /// Le pointeur au clavier. Pendant une question il ne bouge ni ne clique : le
    /// bureau l'amenerait sous le doigt de la personne.
    pub fn injecte(boutons: u8, dx: i32, dy: i32, molette: i32) {
        if SOURCE.load(Acquire) == 0 { SOURCE.store(crate::drivers::mouse::reserve_source_souris(), Release); }
        let source = SOURCE.load(Acquire);
        if crate::gui::question::visible() { return crate::drivers::mouse::relache_source(source); }
        crate::drivers::mouse::inject_du_bureau(source, boutons, dx as i8, dy as i8, molette as i8);
    }
}

/// L'environnement de developpement, sur son volume.
mod ide {
    #[cfg(volume_rr)]
    pub use crate::fs::volume_rr::{demande, etat, ouverture};
    #[cfg(not(volume_rr))]
    pub fn demande() {}
    #[cfg(not(volume_rr))]
    pub fn ouverture() -> bool { false }
    #[cfg(not(volume_rr))]
    pub fn etat(_ouvert: bool) -> [u32; 3] { [0; 3] }
}

// --- Les applications ----------------------------------------------------------------------

mod clients {
    use super::*;

    struct Tenu { client: SleepMutex<Client>, place: SpinLock<Option<Place>> }
    impl core::ops::Deref for Tenu { type Target = SleepMutex<Client>; fn deref(&self) -> &Self::Target { &self.client } }

    static TABLE: SpinLock<BTreeMap<u32, Arc<Tenu>>> = SpinLock::new(BTreeMap::new());

    pub fn nombre() -> usize { TABLE.lock().len() }
    pub fn fenetres() -> usize { TABLE.lock().values().filter(|t| t.place.lock().is_some()).count() }
    pub fn de(pid: u32) -> Option<Arc<impl core::ops::Deref<Target = SleepMutex<Client>>>> { TABLE.lock().get(&pid).cloned() }
    pub fn avec<R: Default>(pid: u32, f: impl FnOnce(&mut Client) -> R) -> R {
        let Some(c) = de(pid) else { return R::default() };
        let mut c = c.lock();
        f(&mut c)
    }

    pub fn lance(chemin: &str, titre: &str, zone: (usize, usize), place: (usize, usize), env: &[String]) -> Result<Fiche, String> {
        // Une surface d'ecran, un peu plus pour le fond : jamais davantage.
        let max = (crate::drivers::gfx::width(), crate::drivers::gfx::height() * 9 / 8);
        if [zone, place].iter().any(|z| z.0 == 0 || z.1 == 0 || z.0 > max.0 || z.1 > max.1) { return Err(String::from("taille refusée")); }
        #[cfg(volume_rr)]
        let ide = crate::gui::window_manager::env_rustrover();
        #[cfg(not(volume_rr))]
        let ide = Vec::new();
        if let Err(raison) = crate::kernel::security::lancements::permis(chemin, env, &ide, ouvrable) {
            crate::serial_println!("BOUCHAUD_BUREAU_LANCEMENT_REFUSE chemin={} raison={}", chemin.escape_debug(), raison);
            return Err(String::from(raison));
        }
        crate::gui::atlas_police::installe();
        let cwd = crate::fs::ramfs::fs().resolve(&crate::users::session().home(), 0).unwrap_or(0);
        let mut client = Client::lance_avec(chemin, titre, cwd, zone, place, env)?;
        // Sa taille l'attend deja : sans elle, sa premiere image prendrait toute la surface.
        client.envoie_configuration(false);
        let fiche = fiche(&client)?;
        TABLE.lock().insert(client.pid, Arc::new(Tenu { client: SleepMutex::new(client), place: SpinLock::new(None) }));
        Ok(fiche)
    }

    /// Sa surface va au bureau en lecture seule.
    fn fiche(c: &Client) -> Result<Fiche, String> {
        let bureau = task::process_by_pid(PID.load(Acquire)).ok_or_else(|| String::from("bureau parti"))?;
        let s = &c.surface;
        Ok(Fiche { pid: c.pid, noeud: s.node, prise: s.descripteur_lecture(&bureau), largeur: s.largeur, hauteur: s.hauteur, pas: s.pas, tampons: s.tampons, mesure: c.mesure() })
    }

    /// Une application installee, ou, sur un banc, celle que l'autorun a nommee.
    fn ouvrable(chemin: &str) -> bool {
        use crate::gui::bibliotheque as b;
        #[cfg(not(feature = "reference-desktop"))]
        if crate::shell::exported().iter().any(|e| e.strip_prefix("BO_AUTOSTART_APP=") == Some(chemin)) { return true; }
        #[cfg(feature = "banc-gpu-perte-scanout")]
        if chemin == "/mire-gpu" { return true; }
        let connue = || b::liste().iter().any(|a| a.exec == chemin);
        // Les programmes ajoutes a la main passent par Logiciels, jamais d'ici.
        b::programme(chemin).is_none() && (connue() || { b::rafraichit(); connue() })
    }

    /// Le seul programme sans fenetre que le bureau demarre. Son environnement est celui du noyau.
    pub fn lance_fonds() -> Result<u32, String> {
        let chemin = crate::gui::window_manager::CHEMIN_FONDS;
        exec::lance_detache(chemin, &[String::from(chemin)], &crate::gui::window_manager::env_fonds(), 0, &mut |_| Vec::new())
    }

    pub fn ouverts() -> (Vec<Gardee>, String) {
        let cause = core::mem::take(&mut *CAUSE.lock());
        let tous: Vec<_> = TABLE.lock().values().cloned().collect();
        let gardees = tous.iter().filter_map(|t| {
            let c = t.client.lock();
            Some(Gardee { fiche: fiche(&c).ok()?, chemin: c.image.clone(), place: t.place.lock().clone() })
        }).collect();
        (gardees, cause)
    }

    pub fn places(places: Vec<(u32, Place)>) {
        for (pid, p) in places {
            let t = TABLE.lock().get(&pid).cloned();
            if let Some(t) = t { *t.place.lock() = Some(p); }
        }
    }

    fn releve(c: &mut Client) -> EtatClient {
        let sorti = !c.vivant();
        EtatClient {
            etat: match c.etat { Etat::Demarrage => 0, Etat::Actif => 1, Etat::Termine => 2 },
            sorti,
            titre: (!c.titre.is_empty()).then(|| core::mem::take(&mut c.titre)),
            taille_demandee: c.taille_demandee.take(),
            plein_ecran_demande: c.plein_ecran_demande.take(),
            avis: core::mem::take(&mut c.avis),
            ilots: c.ilots.take(),
            degat: c.prend_degat(),
            degat_gpu: core::mem::take(&mut c.degat_gpu),
            fermeture_demandee: c.fermeture_demandee,
            trames: c.trames,
            evenements_perdus: c.evenements_perdus,
            face: c.face(),
            drapeaux: (c.tampons_rendus(), c.protocole_actif(), c.recompose_a_l_aveugle()),
            composable: c.composable(),
            jauge: c.jauge.releve(),
        }
    }
    pub fn etat(pid: u32) -> Option<EtatClient> { de(pid).map(|c| releve(&mut c.lock())) }
    pub fn pompe(pid: u32) -> Option<(bool, EtatClient)> {
        de(pid).map(|c| { let mut c = c.lock(); (c.pompe(), releve(&mut c)) })
    }
    pub fn ide(_pid: u32, _etat: [u32; 3]) {
        #[cfg(volume_rr)]
        avec(_pid, |c| c.etat_rustrover(_etat));
    }
    pub fn termine(pid: u32) { avec(pid, |c| c.termine()) }
    pub fn oublie(pid: u32) {
        let parti = TABLE.lock().remove(&pid);
        drop(parti);
    }
    pub fn releve_au_journal(periode: u64) {
        let tous: Vec<_> = TABLE.lock().values().cloned().collect();
        for c in tous { c.lock().releve_au_journal(periode); }
    }
    pub fn ferme_tout() {
        let tous = core::mem::take(&mut *TABLE.lock());
        drop(tous);
    }
}
