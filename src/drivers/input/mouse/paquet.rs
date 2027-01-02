// Décodeur IRQ12 et état de souris.
//
// Règle V7 : cette couche ne prend JAMAIS le BKL et ne parcourt JAMAIS la table
// des tâches. Elle publie seulement l'état et un signal différé atomique.

#[inline]
pub fn irq_note_enter() {
    IRQ_PHASE.store(PHASE_ENTER, Ordering::Release);
    IRQ_ENTRIES.fetch_add(1, Ordering::Relaxed);
    LAST_IRQ_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Release);
}

#[inline]
pub fn irq_note_read(status: u8, byte: u8) {
    LAST_STATUS.store(status, Ordering::Relaxed);
    LAST_BYTE.store(byte, Ordering::Relaxed);
    IRQ_BYTES.fetch_add(1, Ordering::Relaxed);
    IRQ_PHASE.store(PHASE_READ, Ordering::Release);
}

#[inline]
pub fn irq_note_eoi() {
    IRQ_EOI.fetch_add(1, Ordering::Relaxed);
    IRQ_PHASE.store(PHASE_EOI, Ordering::Release);
}

#[inline]
pub fn irq_note_exit() {
    IRQ_EXIT.fetch_add(1, Ordering::Relaxed);
    IRQ_PHASE.store(PHASE_EXIT, Ordering::Release);
}

/// Traite un octet reçu de la souris. Appelé depuis IRQ12/IRQ1.
///
/// Aucun verrou, aucune allocation, aucun journal série.
pub fn handle_byte(b: u8) {
    IRQ_PHASE.store(PHASE_DECODE, Ordering::Release);
    unsafe {
        match CYCLE {
            0 => {
                if b & 0x08 == 0 { return; }
                PKT[0] = b;
                CYCLE = 1;
            }
            1 => { PKT[1] = b; CYCLE = 2; }
            2 if HAS_WHEEL.load(Ordering::Acquire) => {
                PKT[2] = b;
                CYCLE = 3;
            }
            2 => {
                PKT[2] = b;
                CYCLE = 0;
                apply_packet(false);
            }
            3 => {
                PKT[3] = b;
                CYCLE = 0;
                apply_packet(true);
            }
            _ => { CYCLE = 0; }
        }
    }
}

unsafe fn apply_packet(with_wheel: bool) {
    PACKETS.fetch_add(1, Ordering::Relaxed);
    LAST_PACKET_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Release);

    let flags = PKT[0];
    let dx = PKT[1] as i8 as i32;
    let dy = PKT[2] as i8 as i32;

    let old_x = MX.load(Ordering::Relaxed);
    let old_y = MY.load(Ordering::Relaxed);
    let old_btn = BTN.load(Ordering::Relaxed);
    let old_wheel = WHEEL_DELTA.load(Ordering::Relaxed);

    let max_x = crate::drivers::gfx::width().saturating_sub(1) as i32;
    let max_y = crate::drivers::gfx::height().saturating_sub(1) as i32;
    let new_x = old_x.saturating_add(dx).clamp(0, max_x);
    let new_y = old_y.saturating_sub(dy).clamp(0, max_y);
    let new_btn = recompose_boutons(SOURCE_PS2, flags & 0x07);

    MX.store(new_x, Ordering::Release);
    MY.store(new_y, Ordering::Release);
    if (new_x, new_y) != (old_x, old_y) { note_mouvement(); }
    BTN.store(new_btn, Ordering::Release);
    if new_btn != old_btn {
        LAST_BUTTON_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Release);
    }
    note_appui(old_btn, new_btn, new_x, new_y);

    if with_wheel {
        let wheel = PKT[3] as i8 as i32;
        if wheel != 0 {
            let _ = WHEEL_DELTA.fetch_update(
                Ordering::AcqRel,
                Ordering::Acquire,
                |v| Some(v.saturating_add(wheel)),
            );
        }
    }

    let new_wheel = WHEEL_DELTA.load(Ordering::Acquire);
    if (new_x, new_y, new_btn, new_wheel) != (old_x, old_y, old_btn, old_wheel) {
        PACKETS_CHANGED.fetch_add(1, Ordering::Relaxed);
        DEFERRED_SIGNALS.fetch_add(1, Ordering::Relaxed);
        IRQ_PHASE.store(PHASE_PUBLISH, Ordering::Release);

        // Crucial V7: no WaitQueue wake and no BKL from the hard input IRQ.
        crate::kernel::sync::reveil::signale_interface_irq(
            crate::kernel::sync::reveil::Source::Souris,
        );
    }
}

/// Position courante du curseur.
pub fn pos() -> (usize, usize) {
    (
        MX.load(Ordering::Acquire).max(0) as usize,
        MY.load(Ordering::Acquire).max(0) as usize,
    )
}

pub fn left_down() -> bool {
    BTN.load(Ordering::Acquire) & 0x01 != 0
}

/// BOUCHAUD_CLIC_PERDU_V1 : nombre de fronts montants du bouton gauche depuis
/// le demarrage. Voir `politique::appui_a_rejouer`.
pub fn appuis_gauche() -> u64 {
    APPUIS_GAUCHE.load(Ordering::Acquire)
}

/// Le dernier appui gauche venu d'une vraie souris : son rang, ou et quand.
#[derive(Clone, Copy)]
pub struct Appui {
    pub numero: u64,
    pub x: i32,
    pub y: i32,
    pub ms: u64,
    /// Ou le pointeur etait montre a cet instant (`gfx::sceau`).
    pub montre: u64,
}

/// Impair pendant l'ecriture : le lecteur recommence.
static APPUI_NUMERO: AtomicU64 = AtomicU64::new(0);
static APPUI_OU: AtomicU64 = AtomicU64::new(0);
static APPUI_MS: AtomicU64 = AtomicU64::new(0);
static APPUI_MONTRE: AtomicU64 = AtomicU64::new(0);
/// Touches et gestes rapportes par un service hors du noyau. Lui seul dit qu'ils ont eu
/// lieu : ils servent partout, et n'accordent rien sans un code lu a l'ecran.
static DOUTEUSES: AtomicU64 = AtomicU64::new(0);

pub fn note_douteuse() { DOUTEUSES.fetch_add(1, Ordering::AcqRel); }
pub fn douteuses() -> u64 { DOUTEUSES.load(Ordering::Acquire) }

fn note_appui(avant: u8, apres: u8, x: i32, y: i32) {
    if apres & !avant & 0x01 == 0 { return; }
    let n = APPUI_NUMERO.load(Ordering::Relaxed);
    // Deux souris appuient a la fois : le premier appui suffit.
    if n & 1 != 0 || APPUI_NUMERO.compare_exchange(n, n + 1, Ordering::AcqRel, Ordering::Relaxed).is_err() { return; }
    APPUI_OU.store((x as u32 as u64) << 32 | y as u32 as u64, Ordering::Release);
    APPUI_MS.store(crate::kernel::timer::monotonic_ms(), Ordering::Release);
    APPUI_MONTRE.store(crate::drivers::gfx::sceau::curseur_montre(), Ordering::Release);
    APPUI_NUMERO.store(n + 2, Ordering::Release);
}

pub fn appui_de_la_personne() -> Appui {
    loop {
        let numero = APPUI_NUMERO.load(Ordering::Acquire);
        let (ou, ms, montre) = (APPUI_OU.load(Ordering::Acquire), APPUI_MS.load(Ordering::Acquire), APPUI_MONTRE.load(Ordering::Acquire));
        if numero & 1 == 0 && APPUI_NUMERO.load(Ordering::Acquire) == numero {
            return Appui { numero, x: (ou >> 32) as u32 as i32, y: ou as u32 as i32, ms, montre };
        }
        core::hint::spin_loop();
    }
}

/// Le meme compte pour le bouton droit.
pub fn appuis_droit() -> u64 {
    APPUIS_DROIT.load(Ordering::Acquire)
}

/// Date monotone (ns) du dernier changement d'etat des boutons, 0 si aucun.
pub fn dernier_bouton_ns() -> u64 {
    LAST_BUTTON_NS.load(Ordering::Acquire)
}

pub fn buttons() -> u8 {
    BTN.load(Ordering::Acquire) & 0x07
}

pub fn wheel_pending() -> bool {
    WHEEL_DELTA.load(Ordering::Acquire) != 0
}

/// BOUCHAUD_ENTREES_RING3_V1 : compteur des paquets qui ont CHANGE l'etat
/// (position, boutons, molette). Le compositeur ring 3 compare au dernier vu.
pub fn changements() -> u64 {
    PACKETS_CHANGED.load(Ordering::Acquire)
}

pub fn take_wheel() -> i32 {
    WHEEL_DELTA.swap(0, Ordering::AcqRel)
}

/// Publie l'etat des boutons de `source` et rend l'union de toutes les sources.
///
/// Voir `BOUCHAUD_SOURIS_BOUTONS_PAR_SOURCE_V1` dans `mouse/etat.rs` pour le
/// defaut que cette union corrige. La boucle est bornee par une constante et
/// ne prend aucun verrou : elle est appelee depuis un contexte d'interruption.
fn recompose_boutons(source: usize, boutons: u8) -> u8 {
    if source < SOURCES_BOUTONS {
        BOUTONS_PAR_SOURCE[source].store(boutons & 0x07, Ordering::Release);
    }
    let mut union = 0u8;
    for etat in BOUTONS_PAR_SOURCE.iter() {
        union |= etat.load(Ordering::Acquire);
    }
    let union = union & 0x07;
    // BOUCHAUD_CLIC_PERDU_V1 : `swap` atomique, un front n'est compte qu'une
    // fois meme si deux sources publient en meme temps.
    let fronts = union & !DERNIERE_UNION.swap(union, Ordering::AcqRel);
    if fronts & 0x01 != 0 {
        APPUIS_GAUCHE.fetch_add(1, Ordering::AcqRel);
    }
    if fronts & 0x02 != 0 {
        APPUIS_DROIT.fetch_add(1, Ordering::AcqRel);
    }
    union
}

/// Reserve une source de boutons pour un nouveau point de terminaison souris.
///
/// Au-dela de `SOURCES_BOUTONS`, la derniere source est PARTAGEE plutot que
/// de deborder du tableau : le service reste degrade mais jamais faux.
pub fn reserve_source_souris() -> usize {
    loop {
        let occupees = SOURCES_OCCUPEES.load(Ordering::Acquire);
        let mut libre = SOURCES_BOUTONS;
        for index in 1..SOURCES_BOUTONS {
            if occupees & (1u32 << index) == 0 {
                libre = index;
                break;
            }
        }
        if libre == SOURCES_BOUTONS {
            return SOURCES_BOUTONS - 1;
        }
        if SOURCES_OCCUPEES
            .compare_exchange(
                occupees,
                occupees | (1u32 << libre),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            BOUTONS_PAR_SOURCE[libre].store(0, Ordering::Release);
            return libre;
        }
    }
}

/// Un peripherique disparait : sa source ne tient plus aucun bouton.
///
/// Sans cette remise a zero, debrancher une souris bouton enfonce laisserait
/// le bureau croire le bouton maintenu pour toujours -- et la source
/// reservee ne reviendrait jamais, si bien qu'une dizaine de rebranchements
/// epuiseraient le tableau.
pub fn libere_source_souris(source: usize) {
    if source == SOURCE_PS2 || source >= SOURCES_BOUTONS {
        return;
    }
    BOUTONS_PAR_SOURCE[source].store(0, Ordering::Release);
    SOURCES_OCCUPEES.fetch_and(!(1u32 << source), Ordering::AcqRel);
    let mut union = 0u8;
    for etat in BOUTONS_PAR_SOURCE.iter() {
        union |= etat.load(Ordering::Acquire);
    }
    BTN.store(union & 0x07, Ordering::Release);
}

/// Relache les boutons que `source` tient.
pub fn relache_source(source: usize) {
    BTN.store(recompose_boutons(source, 0), Ordering::Release);
}

// BOUCHAUD_USB_HID_MOUSE_BRIDGE_V3
/// Injecte un rapport HID boot mouse dans le MEME etat que le chemin PS/2.
/// HID utilise +Y vers le bas, contrairement aux paquets PS/2 (+Y vers le haut).
///
/// `source` identifie le point de terminaison qui parle : ses boutons ne
/// valent que pour lui, et l'etat global est l'union de toutes les sources.
/// Sans cela, une interface au repos effacait le bouton maintenu sur une
/// autre -- voir `recompose_boutons`.
pub fn inject_usb_report(source: usize, buttons: u8, dx: i8, dy: i8, wheel: i8) {
    rapporte(source, buttons, dx, dy, wheel, true);
}

/// Une souris dont un service hors du noyau rapporte les gestes.
pub fn inject_d_un_service(source: usize, buttons: u8, dx: i8, dy: i8, wheel: i8) {
    note_douteuse();
    rapporte(source, buttons, dx, dy, wheel, true);
}

/// Le pointeur que `/bin/bureau` deplace au clavier : il clique dans les fenetres,
/// jamais a une question du noyau (`appui_de_la_personne`).
pub fn inject_du_bureau(source: usize, buttons: u8, dx: i8, dy: i8, wheel: i8) {
    rapporte(source, buttons, dx, dy, wheel, false);
}

fn rapporte(source: usize, buttons: u8, dx: i8, dy: i8, wheel: i8, personne: bool) {
    // La main de l'utilisateur passe devant le pilotage du laboratoire.
    if buttons != 0 || dx != 0 || dy != 0 || wheel != 0 {
        crate::net::diag_distant::observation::note_souris(source);
    }
    PACKETS.fetch_add(1, Ordering::Relaxed);
    LAST_PACKET_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Release);

    let old_x = MX.load(Ordering::Relaxed);
    let old_y = MY.load(Ordering::Relaxed);
    let old_btn = BTN.load(Ordering::Relaxed);
    let old_wheel = WHEEL_DELTA.load(Ordering::Relaxed);
    let max_x = crate::drivers::gfx::width().saturating_sub(1) as i32;
    let max_y = crate::drivers::gfx::height().saturating_sub(1) as i32;
    let new_x = old_x.saturating_add(dx as i32).clamp(0, max_x);
    let new_y = old_y.saturating_add(dy as i32).clamp(0, max_y);
    let new_btn = recompose_boutons(source, buttons & 0x07);

    MX.store(new_x, Ordering::Release);
    MY.store(new_y, Ordering::Release);
    if (new_x, new_y) != (old_x, old_y) { note_mouvement(); }
    BTN.store(new_btn, Ordering::Release);
    if new_btn != old_btn {
        LAST_BUTTON_NS.store(crate::kernel::timer::monotonic_ns(), Ordering::Release);
    }
    if personne { note_appui(old_btn, new_btn, new_x, new_y); }
    if wheel != 0 {
        let wheel = wheel as i32;
        let _ = WHEEL_DELTA.fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| {
            Some(v.saturating_add(wheel))
        });
    }
    let new_wheel = WHEEL_DELTA.load(Ordering::Acquire);
    if (new_x, new_y, new_btn, new_wheel) != (old_x, old_y, old_btn, old_wheel) {
        PACKETS_CHANGED.fetch_add(1, Ordering::Relaxed);
        DEFERRED_SIGNALS.fetch_add(1, Ordering::Relaxed);
        crate::kernel::sync::reveil::signale_interface_irq(
            crate::kernel::sync::reveil::Source::Souris,
        );
    }
}
