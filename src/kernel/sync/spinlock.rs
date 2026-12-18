//! Small SMP-safe locking primitives for the kernel.
//!
//! NG1 introduces only non-sleeping locks. Sleeping mutexes and wait queues are
//! added in the next migration step once task blocking is converted to an
//! explicit wakeup model.

use core::arch::asm;
use core::cell::UnsafeCell;
use core::hint::spin_loop;
use core::ops::{Deref, DerefMut};
use core::panic::Location;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::arch::x86_64::smp;

const NO_OWNER: usize = usize::MAX;

// ── Qui tourne, sur quel verrou, depuis ou ────────────────────────────────────
//
// Un CPU bloque dans `lock()` ne laisse aucune trace ailleurs : il n'acquiert
// pas le BKL, ne prend pas de faute, ne change pas de tache. Vu de la sonde, un
// noyau fige sur un verrou tournant et un noyau occupe a calculer se
// ressemblent trait pour trait — sauf que le premier ne finira jamais.
//
// `lock()` porte deja `#[track_caller]` : le site d'appel est disponible sans
// rien couter. On le publie des que l'attente depasse le seuil, et on ne le
// retire qu'a l'acquisition du meme verrou, de sorte qu'une interruption qui
// prend brievement un autre verrou n'efface pas la trace du contexte
// interrompu.
//
// Le chemin non contendu ne paie rien : le compteur et la publication vivent
// dans la boucle d'attente, qui ne s'execute que si le verrou est deja pris.

pub const ATTENTE_ABSENTE: u32 = 0;
/// Attente anormalement longue : le proprietaire existe et ne rend pas la main.
pub const ATTENTE_LONGUE: u32 = 1;
/// Reprise du meme verrou par le CPU qui le detient deja : blocage certain.
///
/// `lock()` n'a jamais ete reentrant ; la verification etait un `debug_assert!`,
/// donc absente du noyau qui tourne reellement. Une reprise recursive y boucle
/// en silence pour toujours.
pub const ATTENTE_REENTRANTE: u32 = 2;

const TOURS_AVANT_SIGNALEMENT: u32 = 1 << 16;

struct Attente {
    etat: AtomicU32,
    verrou: AtomicUsize,
    proprietaire: AtomicUsize,
    fichier: AtomicUsize,
    fichier_len: AtomicUsize,
    ligne: AtomicU32,
    depuis: AtomicU64,
    /// `&'static Location` de la prise du DETENTEUR, lue au signalement
    /// (BOUCHAUD_SOUFFRANCE_SITE_DETENTEUR_V1). 0 : inconnu.
    site_detenteur: AtomicUsize,
}

impl Attente {
    const fn new() -> Self {
        Self {
            etat: AtomicU32::new(ATTENTE_ABSENTE),
            verrou: AtomicUsize::new(0),
            proprietaire: AtomicUsize::new(NO_OWNER),
            fichier: AtomicUsize::new(0),
            fichier_len: AtomicUsize::new(0),
            ligne: AtomicU32::new(0),
            depuis: AtomicU64::new(0),
            site_detenteur: AtomicUsize::new(0),
        }
    }
}

static ATTENTES: [Attente; smp::MAX_CPUS] =
    [const { Attente::new() }; smp::MAX_CPUS];

/// Etat d'attente publie par un CPU, tel que la sonde le lit.
pub struct AttenteVerrou {
    pub etat: u32,
    pub verrou: usize,
    pub proprietaire: usize,
    pub fichier: &'static str,
    pub ligne: u32,
    pub depuis: u64,
    /// Fichier et ligne ou le detenteur a pris le verrou (`"?"`/0 : inconnu).
    pub fichier_detenteur: &'static str,
    pub ligne_detenteur: u32,
}

#[inline(never)]
fn signale(etat: u32, verrou: usize, proprietaire: usize, ou: &'static Location<'static>, site_detenteur: usize) {
    let cpu = smp::cpu_index();
    if cpu >= smp::MAX_CPUS {
        return;
    }
    let attente = &ATTENTES[cpu];
    attente.verrou.store(verrou, Ordering::Relaxed);
    attente.proprietaire.store(proprietaire, Ordering::Relaxed);
    attente.fichier.store(ou.file().as_ptr() as usize, Ordering::Relaxed);
    attente.fichier_len.store(ou.file().len(), Ordering::Relaxed);
    attente.ligne.store(ou.line(), Ordering::Relaxed);
    attente.depuis.store(crate::kernel::timer::ticks(), Ordering::Relaxed);
    attente.site_detenteur.store(site_detenteur, Ordering::Relaxed);
    // Publie en dernier : la sonde ne lit les champs qu'apres avoir vu l'etat.
    attente.etat.store(etat, Ordering::Release);
}

#[inline]
fn acquitte(verrou: usize) {
    let cpu = smp::cpu_index();
    if cpu >= smp::MAX_CPUS {
        return;
    }
    let attente = &ATTENTES[cpu];
    // Seul le verrou signale peut lever son propre signalement : sinon une
    // interruption qui acquiert autre chose effacerait la trace du contexte
    // qu'elle interrompt, exactement le defaut qui rendait `site=` muet.
    if attente.verrou.load(Ordering::Relaxed) == verrou {
        attente.etat.store(ATTENTE_ABSENTE, Ordering::Release);
    }
}

/// Attente publiee par `cpu`, si ce CPU tourne sur un verrou depuis longtemps.
pub fn attente_verrou(cpu: usize) -> Option<AttenteVerrou> {
    if cpu >= smp::MAX_CPUS {
        return None;
    }
    let attente = &ATTENTES[cpu];
    let etat = attente.etat.load(Ordering::Acquire);
    if etat == ATTENTE_ABSENTE {
        return None;
    }
    let ptr = attente.fichier.load(Ordering::Relaxed);
    let len = attente.fichier_len.load(Ordering::Relaxed);
    // Le pointeur vient d'un `&'static str` de `Location`, donc valide pour
    // toute la duree du noyau. On refuse quand meme un champ jamais ecrit.
    let fichier = if ptr == 0 || len == 0 || len > 256 {
        "?"
    } else {
        unsafe {
            core::str::from_utf8_unchecked(core::slice::from_raw_parts(
                ptr as *const u8,
                len,
            ))
        }
    };
    let site = attente.site_detenteur.load(Ordering::Relaxed);
    let (fichier_detenteur, ligne_detenteur) = if site == 0 {
        ("?", 0)
    } else {
        // Toujours un `&'static Location` ecrit par `SpinLock::lock`/`try_lock`.
        let l = unsafe { &*(site as *const Location<'static>) };
        (l.file(), l.line())
    };
    Some(AttenteVerrou {
        etat,
        verrou: attente.verrou.load(Ordering::Relaxed),
        proprietaire: attente.proprietaire.load(Ordering::Relaxed),
        fichier,
        ligne: attente.ligne.load(Ordering::Relaxed),
        depuis: attente.depuis.load(Ordering::Relaxed),
        fichier_detenteur,
        ligne_detenteur,
    })
}

pub struct SpinLock<T: ?Sized> {
    locked: AtomicBool,
    owner_cpu: AtomicUsize,
    /// `&'static Location` de la derniere prise reussie (0 : jamais prise).
    /// Lu seulement par une attente anormalement longue, pour nommer OU le
    /// detenteur a pris le verrou (BOUCHAUD_SOUFFRANCE_SITE_DETENTEUR_V1).
    owner_site: AtomicUsize,
    value: UnsafeCell<T>,
}

unsafe impl<T: ?Sized + Send> Send for SpinLock<T> {}
unsafe impl<T: ?Sized + Send> Sync for SpinLock<T> {}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            owner_cpu: AtomicUsize::new(NO_OWNER),
            owner_site: AtomicUsize::new(0),
            value: UnsafeCell::new(value),
        }
    }

    pub fn into_inner(self) -> T {
        self.value.into_inner()
    }
}

impl<T: ?Sized> SpinLock<T> {
    #[inline]
    fn current_cpu() -> usize {
        smp::cpu_index()
    }

    #[track_caller]
    pub fn lock(&self) -> SpinLockGuard<'_, T> {
        // LA MARQUE EST POSEE AVANT LA PRISE, ET C'EST L'ORDRE QUI COMPTE.
        //
        // La poser apres laisserait une fenetre d'une instruction ou le verrou
        // est tenu et le coeur encore declare preemptible -- assez pour une
        // IRQ, qui est precisement ce contre quoi elle protege. La poser avant
        // rend un coeur QUI TOURNE non preemptible : c'est sans danger, il ne
        // detient rien, et cela ne coute qu'un report d'un quantum a une
        // demande ciblee qui le viserait.
        //
        // BOUCHAUD_FENETRE_MIGRATION_V1 : et la lecture du coeur fait partie
        // de la marque. Lue puis marquee en deux temps, interruptions
        // ouvertes, une tache noyau commutee entre les deux marquait le coeur
        // QU'ELLE QUITTAIT, prenait le verrou ailleurs avec `owner_cpu`
        // perime, et y restait preemptible verrou tenu -- l'interblocage que
        // cette marque existe pour empecher.
        let cpu = x86_64::instructions::interrupts::without_interrupts(|| {
            let cpu = Self::current_cpu();
            #[cfg(feature = "banc-fenetre-migration")]
            crate::platform::pc::banc_fenetre::pause();
            marque_verrou_simple_pris(cpu);
            cpu
        });
        crate::kernel::scheduler::preempt::note_fenetre(cpu, &crate::kernel::scheduler::preempt::FENETRE_VERROU);

        debug_assert!(
            self.owner_cpu.load(Ordering::Relaxed) != cpu,
            "SpinLock recursive acquisition on CPU {}",
            cpu
        );

        let verrou = self as *const Self as *const () as usize;
        let mut tours = 0u32;
        let mut signale_publie = false;

        loop {
            if self
                .locked
                .compare_exchange_weak(
                    false,
                    true,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                self.owner_cpu.store(cpu, Ordering::Relaxed);
                self.owner_site.store(Location::caller() as *const _ as usize, Ordering::Relaxed);
                if signale_publie {
                    acquitte(verrou);
                }
                return SpinLockGuard { lock: self };
            }

            // BOUCHAUD_TLB_POINT_DE_SERVICE_V1 : le detenteur peut attendre
            // l'acquittement d'un shootdown (casse COW sous `Mm`). Un coeur
            // qui tourne ici interruptions masquees ne prend pas l'IPI : il
            // sert les creneaux lui-meme, sinon les deux s'attendent.
            let masquees = !x86_64::instructions::interrupts::are_enabled();
            while self.locked.load(Ordering::Relaxed) {
                spin_loop();
                if masquees {
                    smp::sert_shootdowns_en_attente();
                }
                if signale_publie {
                    continue;
                }
                tours = tours.wrapping_add(1);
                if tours >= TOURS_AVANT_SIGNALEMENT {
                    let proprietaire = self.owner_cpu.load(Ordering::Relaxed);
                    let etat = if proprietaire == cpu {
                        ATTENTE_REENTRANTE
                    } else {
                        ATTENTE_LONGUE
                    };
                    signale(
                        etat,
                        verrou,
                        proprietaire,
                        Location::caller(),
                        self.owner_site.load(Ordering::Relaxed),
                    );
                    signale_publie = true;
                }
            }
        }
    }

    #[track_caller]
    pub fn try_lock(&self) -> Option<SpinLockGuard<'_, T>> {
        // BOUCHAUD_FENETRE_MIGRATION_V1 : meme operation unique que `lock`.
        let cpu = x86_64::instructions::interrupts::without_interrupts(|| {
            let cpu = Self::current_cpu();
            if self.owner_cpu.load(Ordering::Relaxed) == cpu {
                return None;
            }
            marque_verrou_simple_pris(cpu);
            Some(cpu)
        })?;
        crate::kernel::scheduler::preempt::note_fenetre(cpu, &crate::kernel::scheduler::preempt::FENETRE_VERROU);
        if self
            .locked
            .compare_exchange(
                false,
                true,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_err()
        {
            marque_verrou_simple_rendu(cpu);
            return None;
        }

        self.owner_cpu.store(cpu, Ordering::Relaxed);
        // Le site de la prise, comme pour `lock()`. (Le 14/11, #325 avait
        // renonce a cette ecriture sur un faux constat : l'image « normale »
        // du banc local contenait en fait le temoin `banc-souffrance-verrou`,
        // que `cargo bootimage` n'avait pas reconstruit. Le banc verifie
        // desormais le contenu des deux images.)
        self.owner_site.store(Location::caller() as *const _ as usize, Ordering::Relaxed);
        Some(SpinLockGuard { lock: self })
    }

    pub fn is_locked(&self) -> bool {
        self.locked.load(Ordering::Relaxed)
    }

    pub fn owner_cpu(&self) -> Option<usize> {
        let owner = self.owner_cpu.load(Ordering::Relaxed);
        if owner == NO_OWNER { None } else { Some(owner) }
    }
}

pub struct SpinLockGuard<'a, T: ?Sized> {
    lock: &'a SpinLock<T>,
}

impl<T: ?Sized> Deref for SpinLockGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { &*self.lock.value.get() }
    }
}

impl<T: ?Sized> DerefMut for SpinLockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { &mut *self.lock.value.get() }
    }
}

/// BOUCHAUD_P0_REVEIL_CIBLE_V1
///
/// UN COEUR QUI TIENT UN VERROU TOURNANT SIMPLE NE PEUT PAS ETRE PREEMPTE.
///
/// `SpinLock` ne masque pas les interruptions et ne s'annonce pas a `lockdep` :
/// rien ne disait, depuis l'etat du coeur, qu'il en tenait un. Cela n'avait
/// aucune importance tant qu'aucune interruption ne pouvait commuter un fil
/// noyau. La preemption ciblee du reveil vient d'ouvrir ce chemin, et sans ce
/// compteur elle pourrait couper un porteur de verrou : la tache entrante
/// demanderait le meme verrou, tournerait dessus SUR CE COEUR, et la sortante
/// serait prete sans coeur pour le rendre. Une attente active, donc sans fin.
///
/// Le compteur est rendu sur le coeur ou il a ete pris -- `owner_cpu` le dit --
/// et non sur le coeur courant : une tache qui aurait migre entre les deux ne
/// peut pas laisser un coeur marque pour toujours.
#[inline]
fn marque_verrou_simple_pris(cpu: usize) {
    if let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu) {
        crate::arch::x86_64::cpu_local::local(id).verrou_simple_pris();
    }
}

#[inline]
fn marque_verrou_simple_rendu(cpu: usize) {
    if let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu) {
        crate::arch::x86_64::cpu_local::local(id).verrou_simple_rendu();
    }
}

impl<T: ?Sized> Drop for SpinLockGuard<'_, T> {
    fn drop(&mut self) {
        let proprietaire = self.lock.owner_cpu.swap(NO_OWNER, Ordering::Relaxed);
        self.lock.locked.store(false, Ordering::Release);
        if proprietaire != NO_OWNER {
            marque_verrou_simple_rendu(proprietaire);
        }
    }
}

/// Spin lock variant for data shared with interrupt handlers.
///
/// Interrupts are disabled before acquiring the inner spin lock and restored to
/// their previous state only after the lock has been released.
pub struct SpinLockIrq<T: ?Sized> {
    inner: SpinLock<T>,
}

unsafe impl<T: ?Sized + Send> Send for SpinLockIrq<T> {}
unsafe impl<T: ?Sized + Send> Sync for SpinLockIrq<T> {}

impl<T> SpinLockIrq<T> {
    pub const fn new(value: T) -> Self {
        Self {
            inner: SpinLock::new(value),
        }
    }
}

impl<T: ?Sized> SpinLockIrq<T> {
    #[inline]
    fn interrupts_enabled() -> bool {
        let flags: u64;
        unsafe {
            asm!(
                "pushfq",
                "pop {}",
                out(reg) flags,
                options(nomem, preserves_flags)
            );
        }
        flags & (1 << 9) != 0
    }

    #[track_caller]
    pub fn lock(&self) -> SpinLockIrqGuard<'_, T> {
        let site = core::panic::Location::caller();
        let restore_interrupts = Self::interrupts_enabled();
        unsafe { asm!("cli", options(nomem, nostack, preserves_flags)); }
        // BOUCHAUD_ATTRIBUTION_REVEIL_V1 : la section masquee la plus externe
        // (celle qui rouvrira IF) est mesuree, attente du verrou comprise.
        let debut_tsc = if restore_interrupts { crate::arch::x86_64::cpu::rdtsc() } else { 0 };
        let guard = self.inner.lock();

        SpinLockIrqGuard {
            guard: Some(guard),
            restore_interrupts,
            debut_tsc,
            site,
        }
    }

    #[track_caller]
    pub fn try_lock(&self) -> Option<SpinLockIrqGuard<'_, T>> {
        let restore_interrupts = Self::interrupts_enabled();
        unsafe { asm!("cli", options(nomem, nostack, preserves_flags)); }

        let site = core::panic::Location::caller();
        let debut_tsc = if restore_interrupts { crate::arch::x86_64::cpu::rdtsc() } else { 0 };
        match self.inner.try_lock() {
            Some(guard) => Some(SpinLockIrqGuard {
                guard: Some(guard),
                restore_interrupts,
                debut_tsc,
                site,
            }),
            None => {
                if restore_interrupts {
                    unsafe { asm!("sti", options(nomem, nostack, preserves_flags)); }
                }
                None
            }
        }
    }

    pub fn is_locked(&self) -> bool {
        self.inner.is_locked()
    }
}

pub struct SpinLockIrqGuard<'a, T: ?Sized> {
    guard: Option<SpinLockGuard<'a, T>>,
    restore_interrupts: bool,
    /// TSC a la baisse d'IF (0 si IF etait deja baisse a la prise).
    debut_tsc: u64,
    site: &'static core::panic::Location<'static>,
}

impl<T: ?Sized> Deref for SpinLockIrqGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.guard.as_ref().expect("SpinLockIrqGuard released").deref()
    }
}

impl<T: ?Sized> DerefMut for SpinLockIrqGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard
            .as_mut()
            .expect("SpinLockIrqGuard released")
            .deref_mut()
    }
}

impl<T: ?Sized> Drop for SpinLockIrqGuard<'_, T> {
    fn drop(&mut self) {
        // Release the lock before re-enabling interrupts. Otherwise an IRQ on
        // this CPU could immediately recurse into the protected structure.
        let cpu = self.guard.as_ref().map(|g| g.lock.owner_cpu.load(Ordering::Relaxed));
        drop(self.guard.take());

        if self.restore_interrupts {
            if let Some(cpu) = cpu {
                crate::kernel::attribution_reveil::note_section_masquee(
                    cpu,
                    self.debut_tsc,
                    crate::arch::x86_64::cpu::rdtsc(),
                    self.site as *const core::panic::Location<'static> as u64,
                    crate::kernel::timer::cycles_par_ms(),
                );
            }
            unsafe { asm!("sti", options(nomem, nostack, preserves_flags)); }
        }
    }
}
