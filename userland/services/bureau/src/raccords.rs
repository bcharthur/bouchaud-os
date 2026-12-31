// SPDX-License-Identifier: MIT OR Apache-2.0
//! Les noms que `src/gui` emploie, du cote du programme : chacun est un appel de la
//! table, un etat relu une fois par tour, ou l'equivalent d'un programme ordinaire (un
//! verrou, un fil, une horloge).

use alloc::string::String;
use alloc::vec::Vec;

use crate::appel;

/// Ce qui se relit au plus toutes les `MS` millisecondes : une trame le demande dix fois.
pub struct Relu<T> { valeur: std::sync::Mutex<Option<(u64, T)>> }
impl<T: Clone> Relu<T> {
    pub const fn neuf() -> Self { Relu { valeur: std::sync::Mutex::new(None) } }
    pub fn lit(&self, ms: u64, lis: impl FnOnce() -> T) -> T {
        let t = kernel::timer::monotonic_ms();
        let mut v = self.valeur.lock().unwrap_or_else(|e| e.into_inner());
        match &*v {
            Some((quand, r)) if t.saturating_sub(*quand) < ms => r.clone(),
            _ => { let r = lis(); *v = Some((t, r.clone())); r }
        }
    }
    pub fn oublie(&self) { *self.valeur.lock().unwrap_or_else(|e| e.into_inner()) = None; }
}

pub mod arch {
    pub mod x86_64 {
        pub mod pci { pub fn acces_config() -> u64 { 0 } }
        pub mod smp {
            pub const MAX_CPUS: usize = 64;
            pub fn schedulable_cpus() -> usize { std::thread::available_parallelism().map_or(1, |n| n.get()) }
            pub fn is_online(c: usize) -> bool { c < schedulable_cpus() }
            pub fn cpu_index() -> usize { 0 }
        }
        pub mod usermode { pub fn avx_actif() -> bool { std::is_x86_feature_detected!("avx2") } }
        pub mod rtc {
            #[derive(Clone, Copy)]
            pub struct DateTime { pub year: u16, pub month: u8, pub day: u8, pub hour: u8, pub minute: u8, pub second: u8 }
            static HEURE: super::super::super::Relu<DateTime> = super::super::super::Relu::neuf();
            pub fn maintenant_lisse() -> DateTime {
                HEURE.lit(100, || { let (year, month, day, hour, minute, second) = crate::appel::horloge(); DateTime { year, month, day, hour, minute, second } })
            }
            pub fn now_utc() -> DateTime { maintenant_lisse() }
            pub fn lectures_cmos() -> u64 { 0 }
        }
    }
}

pub mod drivers {
    use crate::appel;

    pub use crate::emprunts::{composition_gpu, hda_choix};
    pub mod keyboard {
        pub use crate::emprunts::clavier_decodeur::{Key, KeyEvent, Modificateurs};
        pub fn try_key_event() -> Option<KeyEvent> { crate::appel::touche().map(|t| t.vers()) }
    }

    pub use crate::gfx;

    pub mod mouse {
        use crate::appel;
        /// (x, y, boutons, appuis gauche, appuis droit, mouvements, dernier bouton)
        fn lit() -> (usize, usize, u8, u64, u64, u64, u64) { appel::souris() }
        pub fn init() {}
        pub fn ps2_presente() -> bool { true }
        pub fn pos() -> (usize, usize) { let s = lit(); (s.0, s.1) }
        pub fn buttons() -> u8 { lit().2 }
        pub fn left_down() -> bool { lit().2 & 1 != 0 }
        pub fn appuis_gauche() -> u64 { lit().3 }
        pub fn appuis_droit() -> u64 { lit().4 }
        pub fn mouvements() -> u64 { lit().5 }
        pub fn dernier_bouton_ns() -> u64 { lit().6 }
        pub fn take_wheel() -> i32 { appel::souris_molette() }
        pub fn prend_mouvement() -> Option<u64> { appel::souris_mouvement() }
        /// Le noyau lui en donne une, toujours la meme.
        pub fn reserve_source_souris() -> usize { 0 }
        pub fn inject_usb_report(_: usize, b: u8, dx: i8, dy: i8, m: i8) { appel::souris_injecte(b, dx as i32, dy as i32, m as i32) }
    }

    pub mod virtio_gpu {
        use super::composition_gpu::R;
        pub struct CoucheGpu<'a> { pub pid: u32, pub face: u32, pub sale: R, pub origine: (i32, i32), pub visibles: &'a [R] }
        pub fn curseur_materiel_pose(x: usize, y: usize) -> bool { crate::appel::curseur_pose(x, y) }
        pub fn composition_gpu_disponible() -> bool { crate::appel::composition_virgl() }
        pub fn compteurs_composition_gpu() -> (u64, u64, u64, u64, u64, u64, bool) { crate::appel::composition_compteurs() }
        pub fn oublie_surface(noeud: usize) { crate::appel::surface_oubliee(noeud) }
        pub fn releve_commandes() {}
    }

    pub mod dcn_curseur {
        /// Deja tente par `virtio_gpu::curseur_materiel_pose` : le noyau connait la carte.
        pub fn pose(_x: usize, _y: usize) -> bool { false }
        pub fn cache() { crate::appel::curseur_cache() }
    }
    pub mod dcn_couleur { pub fn applique(p: u8) -> bool { crate::appel::couleur_applique(p) } }
    pub mod dcn_edid { pub fn max_1080_mhz() -> u32 { crate::appel::mode_max_mhz() } }
    pub mod dcn_cadence {
        pub const MASQUE_COMPTEUR: u32 = 0x00ff_ffff;
        pub fn amorce() { crate::appel::cadence_amorce() }
        pub fn oublie() { crate::appel::cadence_oublie() }
        pub fn compteur() -> Option<u32> { crate::appel::cadence_compteur() }
        pub fn dernier_front_ns() -> u64 { crate::appel::cadence_front() }
        pub fn front_recent(p: u64) -> Option<u64> { crate::appel::cadence_front_recent(p) }
        pub fn frequence_mhz_mesuree() -> Option<u64> { crate::appel::cadence_mhz() }
        pub fn mesure_si_prete(t: u64) -> Option<u64> { crate::appel::cadence_mesure(t) }
    }
    pub mod dcn_mode {
        pub fn sert(t: u64) -> bool { crate::appel::mode_sert(t) }
        pub fn echeance_ns() -> Option<u64> { crate::appel::mode_echeance() }
        pub fn alterne() { crate::appel::mode_alterne() }
        pub fn a_confirmer() -> Option<u64> { crate::appel::mode_a_confirmer() }
    }

    pub mod amd {
        pub mod clients { pub fn ouvert() -> bool { crate::appel::amd_ouvert() } }
        pub mod sdma {
            pub const PLACES: usize = 7;
            pub fn en_service() -> bool { crate::appel::sdma_en_service() }
        }
        pub mod bureau {
            use crate::appel;
            use crate::drivers::composition_gpu::R;
            pub const CALQUE_MAX: (u32, u32) = (448, 768);
            pub const ZONES_MAX: usize = 24;
            pub fn image_voulue() -> bool { appel::fond_etat().0 }
            pub fn en_service() -> bool { appel::fond_etat().1 }
            pub fn vitre() -> R { appel::fond_etat().2 }
            pub fn zones() -> ([R; ZONES_MAX], usize) { let e = appel::fond_etat(); (e.3, e.4) }
            pub fn pret(e: u64) -> bool { appel::fond_pret(e) }
            pub fn suspend() { appel::fond_suspend() }
            pub fn depose(e: u64, [image, floutee]: [Vec<u32>; 2]) { appel::fond_depose(e, image, floutee) }
            pub fn prepare(zones: &[R], champ: Option<(u32, impl Iterator<Item = i32>)>) {
                appel::fond_prepare(zones.to_vec(), champ.map(|(n, t)| (n, t.collect())))
            }
            pub fn depose_calque<'a>(ou: R, ligne: impl Fn(usize) -> Option<(usize, &'a [u32], [(i32, i32); 3])>) {
                appel::fond_calque(ou, (0..ou.h.max(0) as usize).map(|y| ligne(y).map(|(x, c, f)| (x, c.to_vec(), f))).collect())
            }
            use alloc::vec::Vec;
        }
    }

    pub mod ac97 {
        use crate::appel;
        static SON: super::super::Relu<(bool, u8, bool, bool)> = super::super::Relu::neuf();
        fn lit() -> (bool, u8, bool, bool) { SON.lit(50, appel::son) }
        pub fn pret() -> bool { lit().0 }
        pub fn volume() -> u8 { lit().1 }
        pub fn muet() -> bool { lit().2 }
        pub fn vide() -> bool { lit().3 }
        pub fn regle_volume(v: u8) { appel::son_volume(v); SON.oublie() }
        pub fn regle_muet(m: bool) { appel::son_muet(m); SON.oublie() }
        pub fn init() -> bool { pret() }
    }
    pub mod hda {
        use super::hda_choix::Genre;
        #[derive(Default)]
        pub struct Sorties { pub actives: alloc::vec::Vec<(u8, Genre)>, pub courante: u8, pub manuelle: bool }
        pub fn sorties() -> Sorties {
            let (actives, courante, manuelle) = crate::appel::son_sorties();
            let genre = |g| match g { 1 => Genre::HautParleur, 2 => Genre::Casque, 3 => Genre::Numerique, _ => Genre::Ligne };
            Sorties { actives: actives.into_iter().map(|(n, g)| (n, genre(g))).collect(), courante, manuelle }
        }
        pub fn selection(p: Option<u8>) -> bool { crate::appel::son_sortie(p) }
    }
    pub mod son_test {
        pub fn clic() { crate::appel::son_essai() }
        pub fn pompe() -> bool { crate::appel::son_essai_pompe() }
    }
    pub mod bluetooth { pub mod pilote { pub fn etat_court() -> alloc::string::String { crate::drivers::radio_pilotage::etat().2 } } }
    pub mod radio_pilotage {
        type Radio = (bool, bool, alloc::string::String, u8, Option<alloc::string::String>);
        static RADIO: super::super::Relu<Radio> = super::super::Relu::neuf();
        pub fn en_cours() -> u8 { etat().3 }
        pub fn reseau() -> Option<alloc::string::String> { etat().4 }
        pub fn etat() -> Radio { RADIO.lit(100, crate::appel::radio_etat) }
        pub fn wifi_allume() -> bool { etat().0 }
        pub fn bluetooth_allume() -> bool { etat().1 }
        pub fn lance(n: u8) -> bool { RADIO.oublie(); crate::appel::radio_lance(n) }
    }
    pub mod e1000 {
        use super::super::net::reseau;
        pub fn is_ready() -> bool { reseau().carte }
        pub fn link_up() -> bool { reseau().lien }
        pub fn nom_pilote() -> alloc::string::String { reseau().pilote }
        pub fn vitesse_mbps() -> u32 { reseau().qualite.0 }
        pub fn wifi_porte_le_trafic() -> bool { reseau().par_wifi }
        pub fn tx_anneau_plein() -> u64 { 0 }
    }
    pub mod xhci_active {
        use crate::appel;
        static USB: super::super::Relu<(bool, bool, bool, usize, usize)> = super::super::Relu::neuf();
        fn lit() -> (bool, bool, bool, usize, usize) { USB.lit(200, appel::usb_etat) }
        pub fn fil_hid_actif() -> bool { lit().0 }
        pub fn hid_polling() -> bool { lit().1 }
        pub fn surveille_branchements() -> bool { lit().2 }
        pub fn hid_keyboards() -> usize { lit().3 }
        pub fn hid_mice() -> usize { lit().4 }
        /// Le noyau le fait avant chaque sommeil du bureau.
        pub fn poll() {}
        pub fn prends_changements() -> [(); 0] { [] }
    }
}

pub mod kernel {
    pub mod timer {
        pub const TICKS_PER_SECOND: u64 = 1000;
        #[repr(C)]
        struct Instant { s: i64, ns: i64 }
        extern "C" { fn clock_gettime(quoi: i32, t: *mut Instant) -> i32; }
        pub fn monotonic_ns() -> u64 {
            let mut t = Instant { s: 0, ns: 0 };
            // SAFETY : CLOCK_MONOTONIC, la meme origine que l'horloge du noyau.
            unsafe { clock_gettime(1, &mut t) };
            t.s as u64 * 1_000_000_000 + t.ns as u64
        }
        pub fn monotonic_ms() -> u64 { monotonic_ns() / 1_000_000 }
        pub fn ticks() -> u64 { monotonic_ms() }
        pub fn ms_to_ticks(ms: u64) -> u64 { ms }
        pub fn cpu_load_pct() -> u8 { super::mesures().charge }
        pub fn frame_start() {}
        pub fn mark_frame() {}
    }
    static MESURES: super::Relu<crate::appel::Mesures> = super::Relu::neuf();
    pub fn mesures() -> crate::appel::Mesures { MESURES.lit(250, crate::appel::mesures) }

    pub mod sync {
        pub struct SpinLock<T: ?Sized>(std::sync::Mutex<T>);
        pub type SleepMutex<T> = SpinLock<T>;
        impl<T> SpinLock<T> { pub const fn new(v: T) -> Self { SpinLock(std::sync::Mutex::new(v)) } }
        impl<T: ?Sized> SpinLock<T> {
            /// Un bureau qui tombe est un programme qui finit : aucun verrou n'est abandonne.
            pub fn est_a_moi(&self) -> bool { false }
            /// # Safety
            /// Sans effet ici.
            pub unsafe fn rend_abandonne(&self) {}
            pub fn lock(&self) -> std::sync::MutexGuard<'_, T> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
            pub fn try_lock(&self) -> Option<std::sync::MutexGuard<'_, T>> { self.0.try_lock().ok() }
        }

        /// Un signal compte, qu'un fil attend : le billet dit ce qu'il avait deja vu.
        pub struct WaitQueue { n: std::sync::Mutex<u64>, c: std::sync::Condvar }
        #[derive(Clone, Copy)]
        pub struct WaitTicket(u64);
        impl WaitQueue {
            pub const fn new() -> Self { WaitQueue { n: std::sync::Mutex::new(0), c: std::sync::Condvar::new() } }
            pub fn ticket(&self) -> WaitTicket { WaitTicket(*self.n.lock().unwrap()) }
            pub fn wait_noyau(&self, t: WaitTicket) {
                let mut n = self.n.lock().unwrap();
                while *n == t.0 { n = self.c.wait(n).unwrap(); }
            }
            pub fn wake_all(&self) -> usize { *self.n.lock().unwrap() += 1; self.c.notify_all(); 0 }
        }

        pub use reveil::Source as SourceReveil;
        pub fn signale_interface(_s: SourceReveil) { crate::appel::signale() }
        pub mod lockdep { pub fn temps() -> (u64, u64, u16, u64) { (0, 0, 0, 0) } }

        pub mod reveil {
            #[derive(Clone, Copy, PartialEq, Eq, Debug)]
            #[repr(usize)]
            pub enum Source { Clavier = 0, Souris = 1, Client = 2, Fenetre = 3, Explicite = 4 }
            pub const NOMBRE_SOURCES: usize = 5;
            pub const NOMS_SOURCES: [&str; NOMBRE_SOURCES] = ["clavier", "souris", "client", "fenetre", "explicite"];
            #[derive(Clone, Copy, PartialEq, Eq, Debug)]
            pub enum Fin { DejaSignale, Signale, Echeance }
            #[derive(Clone, Copy)]
            pub struct Billet((u64, u64));
            pub struct Reveil;
            pub static INTERFACE: Reveil = Reveil;
            impl Reveil {
                pub fn billet(&self) -> Billet { Billet(crate::appel::billet()) }
                pub fn attends(&self, b: Billet, echeance_ns: u64) -> Fin {
                    match crate::appel::dort(b.0, echeance_ns) { 0 => Fin::DejaSignale, 1 => Fin::Signale, _ => Fin::Echeance }
                }
                pub fn signale(&self, _s: Source) { crate::appel::signale() }
                pub fn statistiques(&self) -> (u64, u64, u64, u64) { crate::appel::reveils().0 }
                pub fn irq_statistiques(&self) -> (u64, u64, u64, bool) { crate::appel::reveils().1 }
                pub fn invalidations(&self, s: Source) -> u64 { crate::appel::reveils().2.get(s as usize).copied().unwrap_or(0) }
                pub fn invalidations_totales(&self) -> u64 { crate::appel::reveils().2.iter().sum() }
            }
        }
    }

    pub mod task {
        #[derive(Clone, Copy)]
        pub enum Priorite { Normale, Interactive }
        pub struct Fil { pub tid: u32 }
        pub fn try_current() -> Option<&'static Fil> {
            thread_local!(static MOI: &'static Fil = {
                static SUIVANT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);
                Box::leak(Box::new(Fil { tid: SUIVANT.fetch_add(1, core::sync::atomic::Ordering::Relaxed) }))
            });
            Some(MOI.with(|m| *m))
        }
        pub fn sleep_ticks(t: u64) { std::thread::sleep(std::time::Duration::from_millis(t)) }
        pub fn yield_now() { std::thread::yield_now() }
        pub fn spawn_noyau_sensible(f: fn() -> !, nom: &'static str, _p: Priorite) -> bool {
            std::thread::Builder::new().name(nom.into()).stack_size(256 * 1024).spawn(move || { f() }).is_ok()
        }
        pub fn exit_current(code: i32) -> ! { std::process::exit(code) }
        pub fn point_cooperatif<T>(_t: &mut T) {}
        pub fn note_wm_heartbeat() {}
        pub fn wm_heartbeat() -> u64 { 0 }
        pub fn stall_site_set(_site: u64, _v: u64) {}
        pub fn nettoie_zombies() {}
        pub fn declare_bureau() {}
        pub fn bureau_parti() {}
    }

    pub mod abi { pub fn realtime_ns() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64) } }
    pub mod blackbox {
        pub const BUILD_COMMIT: &str = match option_env!("BOUCHAUD_BUILD_COMMIT") { Some(v) => v, None => "inconnu" };
        pub fn filet_de_securite(_n: u64) -> bool { false } }
    pub mod dmesg { pub fn log_fmt(a: core::fmt::Arguments) { crate::appel::journal(a) } }
    pub mod heap { pub fn stats() -> (usize, usize, usize) { (0, 0, 0) } }
    pub mod vmm {
        pub fn frame_stats_relaxed() -> (usize, usize) { let m = super::mesures(); ((m.ram_utilisee >> 12) as usize, (m.ram_totale >> 12) as usize) }
        pub fn frame_stats() -> (usize, usize, usize) { let (u, t) = frame_stats_relaxed(); (u, t.saturating_sub(u), t) }
    }
    pub mod system_metrics {
        #[derive(Default)]
        pub struct Sample { pub cpu_busy_pct: Option<u8>, pub ram_used_bytes: u64, pub ram_total_bytes: u64 }
        pub fn current() -> Option<Sample> { let m = super::mesures(); Some(Sample { cpu_busy_pct: m.cpu, ram_used_bytes: m.ram_utilisee, ram_total_bytes: m.ram_totale }) }
    }
    pub mod perf { pub fn browser_click() {} }
    pub mod panique_voulue { pub fn execute() {} }
    pub mod releve { pub fn essai(_quoi: &str) {} }
    pub mod pourquoi { pub fn tour(_t: u64) {} }
    pub mod portable {
        #[derive(Clone, Copy)]
        pub struct Batterie { pub pourcent: u8, pub charge: bool, pub secteur: bool, pub minutes: Option<u32> }
        static BATTERIE: super::super::Relu<Option<(u8, bool, bool, Option<u32>)>> = super::super::Relu::neuf();
        pub fn batterie() -> Option<Batterie> {
            BATTERIE.lit(500, crate::appel::batterie).map(|(pourcent, charge, secteur, minutes)| Batterie { pourcent, charge, secteur, minutes })
        }
        pub fn demarre() { crate::appel::portable_demarre() }
    }
    pub mod native {
        pub mod graphismes { pub fn moteur_attendu() -> bool { crate::appel::moteur_graphique_attendu() } }
        pub mod partage {
            pub fn a_ouvrir() -> Option<alloc::string::String> { crate::relais::a_ouvrir() }
            pub fn renonce(chemin: &str) { crate::appel::partage_renonce(chemin.into()) }
        }
        pub mod stockage { pub fn dossier_applications() -> Option<alloc::string::String> { Some(crate::appel::dossiers().3).filter(|d| !d.is_empty()) } }
    }
    pub mod incidents { pub fn bureau(cause: &str, _ms: u64, fenetres: bool) { crate::appel::bureau_revenu(cause.into(), fenetres) } }
    pub mod sysroot {
        /// Le noyau publie l'atlas des polices avant de lancer une application.
        pub fn mkdir_public(_chemin: &str) -> usize { 0 }
        pub fn ecrit_binaire_public(_d: usize, _nom: &str, _o: &[u8], _m: u16) {}
    }
    pub mod power {
        pub const EXIT_OK: u32 = 0;
        fn attends() -> ! { loop { std::thread::sleep(std::time::Duration::from_secs(60)) } }
        pub fn shutdown_avec_raison(_code: u32, _raison: &str) -> ! { crate::appel::eteint(); attends() }
        pub fn reboot() -> ! { crate::appel::redemarre(); attends() }
    }
    pub mod exec {
        use alloc::{string::String, vec::Vec};
        pub fn shell_environment() -> Vec<String> { crate::appel::environnement() }
        /// Le noyau ne demarre pour lui qu'un programme sans fenetre, et compose son environnement.
        pub fn lance_detache(chemin: &str, _args: &[String], _env: &[String], _cwd: usize, _f: &mut dyn FnMut(usize) -> Vec<i32>) -> Result<u32, String> {
            if chemin != crate::gui::window_manager::CHEMIN_FONDS { return Err(String::from("programme refusé au bureau")); }
            crate::appel::lance_fonds()
        }
    }
    pub mod historique {
        use crate::{appel, drivers::ac97};
        use alloc::string::String;
        pub const ANNULATION: &str = "Vous avez annulé un changement";
        pub fn tour(_t: u64) {}
        pub fn note(quoi: &str, pourquoi: &str, cle: &str, retour: &str) { appel::historique_note(quoi.into(), pourquoi.into(), cle.into(), retour.into()) }
        pub fn rends(cle: &str) { appel::historique_rends(cle.into()) }
        pub fn annule(n: u32) -> Result<String, String> { appel::historique_annule(n) }
        pub use crate::emprunts::historique_reglages::Reglages;
    }
    pub mod security {
        pub use crate::emprunts::{natif, permissions};
        pub mod autorisations { pub fn bureau_ouvert(oui: bool) { crate::appel::bureau_pret(oui) } }
    }
    pub mod update {
        use alloc::string::String;
        pub struct Raison(String);
        impl Raison { pub fn texte(&self) -> &str { &self.0 } }
        pub struct Passage { pub slot: bouchaud_update_core::Slot, pub raison: Raison }
        pub fn passage() -> Option<Passage> {
            use bouchaud_update_core::Slot;
            crate::appel::mise_a_jour().4.map(|(a, r)| Passage { slot: if a { Slot::A } else { Slot::B }, raison: Raison(r) })
        }
        pub fn en_recovery() -> bool { crate::appel::mise_a_jour().2 }
        pub fn sante_confirmee() -> bool { crate::appel::mise_a_jour().3 }
        pub mod ota {
            pub fn etat_texte() -> alloc::string::String { crate::appel::mise_a_jour().0 }
            pub fn historique_texte() -> alloc::string::String { crate::appel::mise_a_jour().1 }
            pub fn verifier_maintenant() { crate::appel::mise_a_jour_verifie() }
        }
    }
}

pub mod fs {
    use alloc::{string::String, vec::Vec};
    pub mod atelier {
        pub const RACINE: &str = "/home/atelier";
        static PRET: super::super::Relu<bool> = super::super::Relu::neuf();
        pub fn pret() -> bool { PRET.lit(500, || crate::appel::disque_etat().1) }
        pub fn attend(ms: u64) -> bool { crate::appel::disque_attend(ms) }
    }
    pub mod volume_rr { pub use crate::appel::{ide_demande as demande, ide_etat as etat, ide_ouverture as ouverture}; }
    /// Le noyau les monte et les ejecte avant chaque sommeil du bureau.
    pub mod cle_usb {
        pub fn prends_ouverture() -> Option<alloc::string::String> { crate::relais::dossier() }
        pub fn tour() -> Option<u64> { None }
    }
    pub mod persistance { pub const RACINE: &str = "/persist"; }
    pub mod dossiers {
        use alloc::string::String;
        pub fn dossier_personnel() -> String { crate::appel::dossiers().0 }
        pub fn prepare_session() -> Option<usize> { None }
    }
    pub mod backing {
        use alloc::vec::Vec;
        pub fn contenu(n: usize) -> Option<Vec<u8>> { crate::appel::contenu(super::ramfs::chemin(n)?, 0, usize::MAX) }
        pub fn read_at(n: usize, debut: usize, vers: &mut [u8]) -> usize {
            let Some(o) = super::ramfs::chemin(n).and_then(|c| crate::appel::contenu(c, debut, vers.len())) else { return 0 };
            let k = o.len().min(vers.len());
            vers[..k].copy_from_slice(&o[..k]);
            k
        }
    }
    pub mod ramfs {
        //! Des noms et des genres : le bureau ne voit des fichiers que ce que la table lui montre.
        use alloc::{string::String, vec::Vec};
        use std::collections::BTreeMap;
        use std::sync::{Mutex, MutexGuard};
        #[derive(Copy, Clone, PartialEq, Debug)]
        pub enum NodeKind { File, Dir, Lien, Prise }
        pub struct Noeud { pub kind: NodeKind, nom: String, chemin: String }
        impl Noeud { pub fn name_str(&self) -> &str { &self.nom } }

        /// Un chemin deja vu garde son numero.
        #[derive(Default)]
        struct Vus { noeuds: Vec<&'static Noeud>, rangs: BTreeMap<String, usize> }
        static VUS: Mutex<Vus> = Mutex::new(Vus { noeuds: Vec::new(), rangs: BTreeMap::new() });
        fn vus() -> MutexGuard<'static, Vus> { VUS.lock().unwrap_or_else(|e| e.into_inner()) }

        pub struct Noeuds;
        impl core::ops::Index<usize> for Noeuds { type Output = Noeud; fn index(&self, n: usize) -> &Noeud { vus().noeuds[n] } }
        pub struct FileSystem { pub nodes: Noeuds }
        pub fn fs() -> FileSystem { FileSystem { nodes: Noeuds } }
        pub fn chemin(n: usize) -> Option<String> { vus().noeuds.get(n).map(|n| n.chemin.clone()) }

        fn range(chemin: String, genre: u8) -> usize {
            let kind = match genre { 0 => NodeKind::File, 1 => NodeKind::Dir, 2 => NodeKind::Lien, _ => NodeKind::Prise };
            let mut v = vus();
            let neuf = |chemin: String| -> &'static Noeud {
                Box::leak(Box::new(Noeud { kind, nom: chemin.rsplit('/').next().unwrap_or("").into(), chemin }))
            };
            if let Some(&n) = v.rangs.get(&chemin) {
                if v.noeuds[n].kind != kind { v.noeuds[n] = neuf(chemin); }
                return n;
            }
            v.noeuds.push(neuf(chemin.clone()));
            let n = v.noeuds.len() - 1;
            v.rangs.insert(chemin, n);
            n
        }
        impl FileSystem {
            pub fn resolve(&self, chemin: &str, _depuis: usize) -> Option<usize> { Some(range(chemin.into(), crate::appel::resout(chemin.into())?)) }
            pub fn resolve_checked(&self, chemin: &str, depuis: usize) -> Result<usize, ()> { self.resolve(chemin, depuis).ok_or(()) }
            pub fn enfants_lisibles(&self, n: usize) -> Result<Vec<usize>, ()> {
                let dossier = chemin(n).ok_or(())?;
                Ok(crate::appel::enfants(dossier.clone()).into_iter()
                    .map(|(nom, g)| range(alloc::format!("{}/{}", dossier.trim_end_matches('/'), nom), g)).collect())
            }
            pub fn racine_durable(&self, n: usize) -> Option<usize> { crate::appel::dossiers().2.contains(&chemin(n)?).then_some(n) }
            pub fn used_nodes(&self) -> usize { vus().noeuds.len() }
        }
    }
}

pub mod net {
    use crate::appel::Reseau;
    pub use crate::emprunts::encoding;
    static RESEAU: super::Relu<Reseau> = super::Relu::neuf();
    pub fn reseau() -> Reseau { RESEAU.lit(100, crate::appel::reseau) }
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Demarrage { SansCarte, CarteRefusee, LienBas, SansBail, SansConfiguration, Pret }
    pub struct QualiteLien { pub vitesse_mbps: u32, pub duplex_complet: bool, pub trames_perdues: u32 }
    pub fn etat_demarrage() -> Demarrage {
        [Demarrage::SansCarte, Demarrage::CarteRefusee, Demarrage::LienBas, Demarrage::SansBail, Demarrage::SansConfiguration, Demarrage::Pret][reseau().etape.min(5) as usize]
    }
    pub fn carte_presente() -> bool { reseau().carte }
    pub fn connecte() -> bool { reseau().connecte }
    pub fn bail_obtenu() -> bool { reseau().bail }
    pub fn ipv4_ready() -> bool { reseau().ipv4 }
    pub fn nom_reseau() -> alloc::string::String { reseau().nom }
    pub fn our_ip() -> [u8; 4] { reseau().adresse }
    pub fn qualite_lien() -> QualiteLien { let q = reseau().qualite; QualiteLien { vitesse_mbps: q.0, duplex_complet: q.1, trames_perdues: q.2 } }
    pub mod security { pub mod tls { pub mod rng { pub fn random32() -> [u8; 32] { crate::appel::hasard() } } } }
    pub mod diag_distant {
        pub struct Vue;
        pub static VUE: Vue = Vue;
        static ACTIF: super::super::Relu<bool> = super::super::Relu::neuf();
        impl Vue {
            pub fn active(&self) -> bool { ACTIF.lit(100, crate::appel::direct_actif) }
            pub fn debut_trame(&self) { if self.active() { crate::appel::direct_trame(true) } }
            pub fn presente(&self, x: usize, y: usize, l: usize, h: usize) { crate::appel::direct_presente(x, y, l, h) }
            pub fn fin_trame(&self) { if self.active() { crate::appel::direct_trame(false) } }
        }
        pub mod observation {
            pub fn demandee() -> bool { crate::appel::direct_observation() }
            pub fn pompe() { crate::appel::direct_observe() }
        }
    }
}

pub mod platform {
    pub mod pc {
        pub use crate::emprunts::decor;
        pub mod ecran_faute {
            pub fn point(nom: &str) { crate::appel::point(nom.into()) }
            pub fn point_silencieux(nom: &str) { crate::appel::point_silencieux(nom.into()) }
            pub fn amorcage_clos() { crate::appel::amorcage_clos() }
            pub fn jauge_affichee() -> u32 { crate::appel::jauge_affichee() }
        }
        pub mod hardware_facts {
            pub fn reported_cpus() -> usize { crate::appel::machine().0 }
            pub fn usable_ram_bytes() -> u64 { crate::appel::machine().1 }
            pub fn xhci_active() -> bool { crate::appel::machine().2 }
            pub fn xhci_present() -> bool { crate::appel::machine().3 }
            pub fn xhci_connected_ports() -> usize { crate::appel::machine().4 }
        }
        pub mod installation {
            pub fn lance_le_montage_differe() -> bool { crate::appel::disque_monte() }
            pub fn montage_en_cours() -> bool { crate::appel::machine().5 }
        }
        pub mod stage2 {
            pub fn legacy_ps2_souris() -> bool { false }
            pub fn legacy_ps2_clavier() -> bool { false }
            /// Le noyau s'en charge.
            pub fn demarre_la_souris_ps2() {}
        }
    }
}

pub mod shell {
    static ENV: super::Relu<alloc::vec::Vec<alloc::string::String>> = super::Relu::neuf();
    pub fn exported() -> alloc::vec::Vec<alloc::string::String> { ENV.lit(u64::MAX, crate::appel::environnement) }
}

pub mod users {
    pub struct Session;
    impl Session { pub fn home(&self) -> alloc::string::String { crate::appel::dossiers().1 } }
    pub fn session() -> Session { Session }
    pub mod identifiants { pub fn inactivite_s() -> u32 { 0 } }
    pub mod verrou {
        /// Le noyau connait le delai choisi, et ce qui reste a demander depuis le demarrage.
        pub fn doit_verrouiller(delaisse_ms: u64, _delai: u64) -> bool {
            static DERNIER: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
            let t = crate::kernel::timer::monotonic_ms();
            if t.saturating_sub(DERNIER.load(core::sync::atomic::Ordering::Relaxed)) < 200 { return false; }
            DERNIER.store(t, core::sync::atomic::Ordering::Relaxed);
            crate::appel::verrou_du(delaisse_ms)
        }
    }
}
