//! BOUCHAUD_BUREAU_RELEVE_V1 -- le bureau tombe, la machine reste.
//!
//! Le bureau est encore un fil du noyau : une panique y arretait tout. Ici, son
//! fil repart du haut de sa pile avec les fenetres deja ouvertes ; les
//! applications sont des processus et n'ont rien vu. C'est permis quand la
//! panique n'a rien laisse derriere elle : ni verrou tenu, ni interruption en
//! cours, ni lecture du registre. Sinon la machine s'arrete, comme avant.
//!
//! Une session protegee revient verrouillee : une panique n'ouvre aucune porte.

/// Que faire de la panique arrivee a `maintenant`, connaissant les precedentes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision { Garde, Ferme, Arret }

/// Une panique qui revient vient peut-etre d'une fenetre : la troisieme en une
/// minute les ferme toutes, la quatrieme arrete la machine.
pub struct Essais([u64; 3]);

impl Essais {
    pub const fn neufs() -> Self { Self([u64::MAX; 3]) }
    pub fn decide(&mut self, maintenant: u64) -> Decision {
        let recentes = self.0.iter().filter(|&&t| t != u64::MAX && maintenant.saturating_sub(t) < 60_000).count();
        if recentes == 3 { return Decision::Arret; }
        self.0.rotate_left(1);
        self.0[2] = maintenant;
        if recentes == 2 { Decision::Ferme } else { Decision::Garde }
    }
}

#[cfg(target_os = "none")]
pub use noyau::*;

#[cfg(target_os = "none")]
mod noyau {
    use super::*;
    use crate::gui::{client::Client, smooth::Barre, window::Win};
    use crate::kernel::task;
    use alloc::{format, string::String, vec::Vec};
    use core::panic::PanicInfo;
    use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*};

    static FENETRES: AtomicPtr<Vec<Win>> = AtomicPtr::new(core::ptr::null_mut());
    static WIDGETS: AtomicPtr<Option<Client>> = AtomicPtr::new(core::ptr::null_mut());
    static BARRE: AtomicPtr<Barre> = AtomicPtr::new(core::ptr::null_mut());
    /// Le mot de passe a ete demande : avant, une relance ouvrirait la session.
    static ADMIS: AtomicBool = AtomicBool::new(false);
    /// Touches par le seul fil du bureau.
    static mut ESSAIS: Essais = Essais::neufs();
    static mut REPRIS: Option<(Vec<Win>, String)> = None;

    pub fn admis() { ADMIS.store(true, Release); }

    /// Le bureau dit ou sont ses fenetres et ses deux programmes.
    pub fn confie(fenetres: &mut Vec<Win>, widgets: &mut Option<Client>, barre: &mut Barre) {
        FENETRES.store(fenetres, Release);
        WIDGETS.store(widgets, Release);
        BARRE.store(barre, Release);
    }

    /// Le bureau se ferme : ces adresses ne valent plus rien.
    pub fn rend() {
        FENETRES.store(core::ptr::null_mut(), Release);
        WIDGETS.store(core::ptr::null_mut(), Release);
        BARRE.store(core::ptr::null_mut(), Release);
        ADMIS.store(false, Release);
    }

    /// Les fenetres d'avant la panique, et ce qui l'a causee.
    pub fn prends() -> Option<(Vec<Win>, String)> {
        // SAFETY : ecrit et lu par le fil du bureau seulement.
        unsafe { (*core::ptr::addr_of_mut!(REPRIS)).take() }
    }

    /// Appele par le gestionnaire de panique, interruptions fermees. Ne rend la
    /// main que si la machine doit s'arreter, interruptions fermees elles aussi.
    pub fn tente(info: &PanicInfo, ouvertes: bool) {
        if !ADMIS.load(Acquire) && !crate::gui::verrou::en_cours() { return; }
        if !crate::kernel::scheduler::preempt::abandon_sur(ouvertes) || !task::est_le_bureau() { return; }
        // Un systeme pas encore juge sain doit echouer : c'est ce qui ramene la
        // version d'avant.
        if crate::kernel::update::passage().is_some() && !crate::kernel::update::sante_confirmee() { return; }
        // Les seuls verrous dormants que l'on sait rendre : les images peintes.
        let (tenus, images) = (task::mutex_du_bureau(), crate::gui::smooth::image_tenue() as u32 + crate::gui::visuels_widgets::images_tenues());
        if tenus != 0 && tenus != images { return; }
        let Some(pile) = task::try_current().map(|t| t.kstack_top) else { return };
        x86_64::instructions::interrupts::enable();
        let maintenant = crate::kernel::timer::monotonic_ms();
        // SAFETY : ce fil est le seul a y toucher.
        let decision = unsafe { (*core::ptr::addr_of_mut!(ESSAIS)).decide(maintenant) };
        if decision == Decision::Arret || !crate::gui::equipe::abandonne() {
            crate::serial_println!("BOUCHAUD_BUREAU_RELEVE refus={}", if decision == Decision::Arret { "trop-de-paniques" } else { "peinture-en-cours" });
            x86_64::instructions::interrupts::disable();
            return;
        }
        let lieu = info.location().map_or(String::from("?"), |l| format!("{}:{}", l.file(), l.line()));
        let cause = format!("{} ({lieu})", info.message());
        // SAFETY : ces adresses sont sur la pile de ce fil, dont les cadres ne
        // seront plus jamais repris ; `rend` les efface quand le bureau finit.
        let (mut fenetres, widgets, barre) = unsafe {
            (FENETRES.swap(core::ptr::null_mut(), AcqRel).as_mut().map(core::mem::take).unwrap_or_default(),
             WIDGETS.swap(core::ptr::null_mut(), AcqRel).as_mut().and_then(Option::take),
             BARRE.swap(core::ptr::null_mut(), AcqRel).as_mut().map(core::mem::take))
        };
        crate::serial_println!("BOUCHAUD_BUREAU_RELEVE decision={:?} fenetres={} images_rendues={} cause={}", decision, fenetres.len(), tenus, cause);
        // SAFETY : tenus par ce fil et par lui seul, dans des cadres abandonnes.
        if tenus != 0 { unsafe { crate::gui::smooth::rend_image(); crate::gui::visuels_widgets::rend_images(); } }
        task::oublie_mutex_du_bureau();
        if decision == Decision::Ferme { fenetres.clear(); }
        // Ces deux programmes repartent avec le bureau.
        drop((widgets, barre));
        crate::gui::smooth::oublie();
        // SAFETY : comme ESSAIS.
        unsafe { *core::ptr::addr_of_mut!(REPRIS) = Some((fenetres, cause)); }
        // SAFETY : la pile de ce fil, reprise a son sommet ; rien de ce qu'elle
        // portait n'est plus designe : `equipe` est vide, les fenetres sont au tas.
        unsafe {
            core::arch::asm!("mov rsp, {pile}", "xor ebp, ebp", "call {suite}", "ud2",
                pile = in(reg) pile, suite = sym suite, options(noreturn));
        }
    }

    extern "C" fn suite() -> ! { crate::gui::window_manager::fil_bureau_releve() }

    // `panic-test bureau [ms] [fois] [verrou|image]`
    static ESSAI_A: AtomicU64 = AtomicU64::new(u64::MAX);
    static ESSAI_FOIS: AtomicU32 = AtomicU32::new(0);
    static ESSAI_TIENT: AtomicU32 = AtomicU32::new(0);

    pub fn arme_essai(dans_ms: u64, fois: u32, tient: &str) {
        ESSAI_FOIS.store(fois, Relaxed);
        ESSAI_TIENT.store(match tient { "verrou" => 1, "image" => 2, _ => 0 }, Relaxed);
        ESSAI_A.store(crate::kernel::timer::monotonic_ms() + dans_ms, Release);
    }

    /// A chaque tour du bureau : une lecture, sauf essai arme.
    pub fn essai() {
        let a = ESSAI_A.load(Relaxed);
        if a == u64::MAX || crate::kernel::timer::monotonic_ms() < a { return; }
        let reste = ESSAI_FOIS.load(Relaxed).saturating_sub(1);
        ESSAI_FOIS.store(reste, Relaxed);
        ESSAI_A.store(if reste == 0 { u64::MAX } else { a + 4_000 }, Relaxed);
        static TEMOIN: crate::kernel::sync::SpinLock<()> = crate::kernel::sync::SpinLock::new(());
        match ESSAI_TIENT.load(Relaxed) {
            1 => { let _tenu = TEMOIN.lock(); panic!("essai du bureau, verrou tenu") }
            2 => crate::gui::smooth::avec_image_tenue(|| panic!("essai du bureau, image tenue")),
            _ => panic!("essai du bureau"),
        }
    }
}
