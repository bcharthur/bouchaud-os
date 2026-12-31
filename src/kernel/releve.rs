//! BOUCHAUD_NOYAU_RELEVE_V1 -- un morceau du noyau tombe, la machine reste.
//!
//! Une panique arretait tout. Ici, le fil qui panique abandonne ce qu'il faisait
//! et repart du haut de sa pile : le bureau avec ses fenetres, un service au
//! debut de sa boucle, une commande en rendant une erreur. Un programme dont
//! l'appel systeme panique meurt seul.
//!
//! C'est permis quand rien n'est reste derriere : ni verrou tournant, ni
//! interruption en cours, ni lecture du registre. Les verrous dormants tenus se
//! comptent (`task::Dette`) ; ceux d'un `Domaine` se rendent, puis son pilote
//! repart. Un seul autre, et la machine s'arrete comme avant.

/// Que faire de la panique arrivee a `maintenant`, connaissant les precedentes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision { Garde, Ferme, Arret }

/// Une panique qui revient n'est pas un accident : la troisieme en une minute
/// renonce a ce qui l'entoure (fenetres, pilote), la quatrieme arrete la machine.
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

/// Ce que la personne lit, du nom d'un fil du noyau.
pub fn en_clair(fil: &str) -> &'static str {
    match fil {
        "radios" | "radio-action" | "radio-releve" => "Le Wi-Fi",
        "bluetooth-appareil" => "Le Bluetooth",
        "commande" => "Une commande",
        "pave-tactile" => "Le pavé tactile",
        "son-natif" => "Le son",
        f if f.starts_with("net-") || f.starts_with("bouchaud-") => "Le réseau",
        f if f.starts_with("usb-") => "L'USB",
        _ => "Un service du système",
    }
}

#[cfg(target_os = "none")]
pub use noyau::*;

#[cfg(target_os = "none")]
mod noyau {
    use super::*;
    use crate::kernel::{scheduler::preempt, sync::SpinLock, task, timer, update};
    use alloc::{format, string::String};
    use core::panic::PanicInfo;
    use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};

    /// Des verrous dormants que l'on sait rendre a la place d'un fil tombe.
    struct Domaine {
        nom: &'static str,
        /// Combien le fil appelant en tient.
        tenus: fn() -> u32,
        /// # Safety
        /// Le fil appelant a abandonne les cadres qui les tenaient.
        rend: unsafe fn(),
        /// Le pilote repart (`true`), ou reste arrete.
        apres: fn(bool),
    }

    static DOMAINES: [Domaine; 4] = [
        Domaine { nom: "images", tenus: images_tenues, rend: rend_images, apres: |_| {} },
        Domaine { nom: "wifi", tenus: crate::drivers::iwx::pilote::verrous_a_moi, rend: crate::drivers::iwx::pilote::rend_verrous,
            apres: crate::drivers::radio_pilotage::wifi_releve },
        Domaine { nom: "bluetooth", tenus: crate::drivers::bluetooth::pilote::verrous_a_moi, rend: crate::drivers::bluetooth::pilote::rend_verrous,
            apres: crate::drivers::radio_pilotage::bluetooth_releve },
        Domaine { nom: "usb", tenus: crate::drivers::xhci_active::controleurs_a_moi, rend: crate::drivers::xhci_active::rend_controleurs, apres: |_| {} },
    ];

    fn images_tenues() -> u32 { crate::gui::smooth::image_a_moi() as u32 + crate::gui::visuels_widgets::images_a_moi() }
    unsafe fn rend_images() { crate::gui::smooth::rend_image(); crate::gui::visuels_widgets::rend_images() }

    struct Suite { cause: String, fil: String, pid: u32, noyau: bool, touches: u32, decision: Decision, reprend: fn() -> ! }

    /// Une releve a la fois ; une panique pendant la releve arrete la machine.
    static EN_COURS: AtomicBool = AtomicBool::new(false);
    static ESSAIS: SpinLock<Essais> = SpinLock::new(Essais::neufs());
    static SUITE: SpinLock<Option<Suite>> = SpinLock::new(None);

    fn processus_tombe() -> ! { task::exit_group_par_signal(6) }

    /// Appele par le gestionnaire de panique, interruptions fermees. Ne rend la
    /// main que si la machine doit s'arreter, interruptions fermees elles aussi.
    pub fn tente(info: &PanicInfo, ouvertes: bool) {
        if !preempt::abandon_sur(ouvertes) { return; }
        // Un systeme pas encore juge sain doit echouer : c'est ce qui ramene la
        // version d'avant.
        if update::passage().is_some() && !update::sante_confirmee() { return; }
        let Some(t) = task::try_current() else { return };
        let bureau = task::est_le_bureau();
        let reprend: fn() -> ! = if bureau {
            if !crate::gui::reprise::permise() { return; }
            crate::gui::fil_noyau::fil_bureau_releve
        } else if t.noyau {
            let Some(suite) = t.suite_de_panique() else { return };
            suite
        } else { processus_tombe };
        let dettes = t.dettes.load(Acquire);
        let connues: u32 = DOMAINES.iter().map(|d| (d.tenus)()).sum();
        if dettes != connues || EN_COURS.swap(true, AcqRel) { return; }
        x86_64::instructions::interrupts::enable();
        let decision = if bureau { crate::gui::reprise::decide() } else { ESSAIS.lock().decide(timer::monotonic_ms()) };
        if decision == Decision::Arret || (bureau && !crate::gui::equipe::abandonne()) {
            crate::serial_println!("BOUCHAUD_RELEVE refus={}", if decision == Decision::Arret { "trop-de-paniques" } else { "peinture-en-cours" });
            x86_64::instructions::interrupts::disable();
            return;
        }
        let lieu = info.location().map_or(String::from("?"), |l| format!("{}:{}", l.file(), l.line()));
        let cause = format!("{} ({lieu})", info.message());
        let mut touches = 0;
        for (i, d) in DOMAINES.iter().enumerate().filter(|(_, d)| (d.tenus)() != 0) {
            touches |= 1 << i;
            crate::serial_println!("BOUCHAUD_RELEVE_VERROUS domaine={} rendus={}", d.nom, (d.tenus)());
            // SAFETY : tenus par ce fil et par lui seul, dans des cadres abandonnes.
            unsafe { (d.rend)() }
        }
        t.dettes.store(0, Release);
        if bureau { crate::gui::reprise::prepare(decision, cause.clone()); }
        *SUITE.lock() = Some(Suite { cause, fil: t.process.metadata.lock().name.clone(), pid: t.process.pid, noyau: t.noyau, touches, decision, reprend });
        // La trame de l'appel systeme, au sommet, reste lisible jusqu'a la mort.
        let pile = (t.kstack_top - if t.noyau { 0 } else { 1024 }) & !0xF;
        // SAFETY : la pile de ce fil, reprise a son sommet ; rien de ce qu'elle
        // portait n'est plus designe (aucun verrou, aucune aide, aucun domaine).
        unsafe {
            core::arch::asm!("mov rsp, {pile}", "xor ebp, ebp", "call {suite}", "ud2",
                pile = in(reg) pile, suite = sym apres, options(noreturn));
        }
    }

    extern "C" fn apres() -> ! {
        let Some(s) = SUITE.lock().take() else { panic!("releve sans suite") };
        EN_COURS.store(false, Release);
        let Suite { cause, fil, pid, noyau, touches, decision, reprend } = s;
        crate::serial_println!("BOUCHAUD_RELEVE fil={} pid={} noyau={} decision={:?} domaines={:#x} cause={}", fil, pid, noyau, decision, touches, cause);
        for (i, d) in DOMAINES.iter().enumerate() {
            if touches & 1 << i != 0 { (d.apres)(decision == Decision::Garde); }
        }
        if !noyau {
            crate::kernel::incidents::ecoute(pid, format!("Le système n'a pas su lui répondre : {cause}\n").as_bytes());
        } else if !task::est_le_bureau() {
            let nom = if touches & 2 != 0 { "Le Wi-Fi" } else if touches & 4 != 0 { "Le Bluetooth" } else { en_clair(&fil) };
            crate::kernel::incidents::service(nom, &cause, decision == Decision::Garde);
            // Une faute au premier tour ne fait pas trois paniques d'un coup.
            task::sleep_ticks(timer::ms_to_ticks(1_000));
        }
        drop((cause, fil));
        reprend()
    }

    // --- `panic-test LIEU [ms] [fois] [verrou|image]` ---------------------------

    static ESSAI: SpinLock<String> = SpinLock::new(String::new());
    static ESSAI_A: AtomicU64 = AtomicU64::new(u64::MAX);
    static ESSAI_FOIS: AtomicU32 = AtomicU32::new(0);
    static ESSAI_TIENT: AtomicU32 = AtomicU32::new(0);

    pub fn arme_essai(lieu: &str, dans_ms: u64, fois: u32, tient: &str) {
        *ESSAI.lock() = lieu.into();
        ESSAI_FOIS.store(fois.max(1), Relaxed);
        ESSAI_TIENT.store(match tient { "verrou" => 1, "image" => 2, _ => 0 }, Relaxed);
        ESSAI_A.store(timer::monotonic_ms() + dans_ms, Release);
    }

    /// L'essai arme vise-t-il `lieu`, et maintenant ? Une lecture d'atomique
    /// quand rien n'est arme.
    pub fn essai_du(lieu: &str) -> bool {
        let a = ESSAI_A.load(Relaxed);
        a != u64::MAX && timer::monotonic_ms() >= a && *ESSAI.lock() == lieu
    }

    /// Comme `essai_du`, et compte ce coup.
    pub fn essai_pris(lieu: &str) -> bool {
        if !essai_du(lieu) { return false; }
        let a = ESSAI_A.load(Relaxed);
        let reste = ESSAI_FOIS.load(Relaxed).saturating_sub(1);
        ESSAI_FOIS.store(reste, Relaxed);
        ESSAI_A.store(if reste == 0 { u64::MAX } else { a + 4_000 }, Relaxed);
        true
    }

    pub fn essai(lieu: &str) {
        if !essai_pris(lieu) { return; }
        static TEMOIN: SpinLock<()> = SpinLock::new(());
        match ESSAI_TIENT.load(Relaxed) {
            1 => { let _tenu = TEMOIN.lock(); panic!("essai de releve ({lieu}), verrou tenu") }
            2 => crate::gui::smooth::avec_image_tenue(|| panic!("essai de releve ({lieu}), image tenue")),
            _ => panic!("essai de releve ({lieu})"),
        }
    }

    /// Le meme, pour un programme : `lieu` est son nom.
    pub fn essai_du_processus() {
        if ESSAI_A.load(Relaxed) == u64::MAX { return; }
        let nom = task::current().process.metadata.lock().name.clone();
        essai(nom.rsplit('/').next().unwrap_or(""));
    }
}
