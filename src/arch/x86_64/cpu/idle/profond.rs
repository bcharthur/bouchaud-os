// BOUCHAUD_SOMMEIL_PROFOND_V1 : le mecanisme. Lire le port C2 ou C3 endort le
// coeur ; une interruption EN ATTENTE le reveille, meme IF=0. Le port vient du
// registre que le micrologiciel remplit (CSTATE_BASE_ADDRESS) : C2 a +1, C3 a +2
// (coreboot, soc/amd/cezanne/acpi.c).

const MSR_CSTATE_BASE: u32 = 0xC001_0073;
/// Rien d'utilisable sur ce coeur.
const SANS_PORT: u32 = u32::MAX;
/// Zero : pas encore sonde.
static PORT_SOMMEIL: [AtomicU32; smp::MAX_CPUS] = [const { AtomicU32::new(0) }; smp::MAX_CPUS];
static HABITUDE_NS: [AtomicU64; smp::MAX_CPUS] = [const { AtomicU64::new(0) }; smp::MAX_CPUS];
static SOMMEILS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static SOMMEILS_NS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static ETAGE_PERMIS: AtomicU8 = AtomicU8::new(2);

/// Borne l'etage (1 : `hlt` seul) : comparer sur une meme image.
pub fn permet_sommeil(etage: u8) {
    ETAGE_PERMIS.store(etage.clamp(1, 3), Ordering::Relaxed);
}

/// Etage permis, port du coeur zero, puis nombre et duree des sommeils par etage.
pub fn releve_sommeil() -> (u8, Option<u16>, [(u64, u64); 3]) {
    let port = PORT_SOMMEIL[0].load(Ordering::Relaxed);
    (ETAGE_PERMIS.load(Ordering::Relaxed), (port != 0 && port != SANS_PORT).then_some(port as u16),
        core::array::from_fn(|i| (SOMMEILS[i].load(Ordering::Relaxed), SOMMEILS_NS[i].load(Ordering::Relaxed))))
}

/// Le port de base, ou rien. Un hyperviseur n'a pas ces ports ; une puce dont le
/// minuteur local s'arrete en dormant (sans ARAT) perdrait ses reveils.
fn sonde_port_sommeil() -> Option<u16> {
    use core::arch::x86_64::__cpuid;
    let v = __cpuid(0);
    let amd = v.ebx == 0x6874_7541 && v.edx == 0x6974_6e65 && v.ecx == 0x444d_4163;
    if !amd || v.eax < 6 { return None; }
    let un = __cpuid(1);
    let famille = ((un.eax >> 8) & 0xf) + ((un.eax >> 20) & 0xff);
    if un.ecx & (1 << 31) != 0 || !(0x17..=0x19).contains(&famille) || __cpuid(6).eax & (1 << 2) == 0 {
        return None;
    }
    let base = unsafe { ::x86_64::registers::model_specific::Msr::new(MSR_CSTATE_BASE).read() } as u16;
    (base >= 0x400 && base < 0xfff0).then_some(base)
}

/// Endort ce coeur jusqu'a la prochaine interruption. Interruptions coupees a
/// l'entree, ouvertes au retour, comme `sti; hlt`.
#[inline]
fn endort_coeur(cpu: usize) {
    let mut port = PORT_SOMMEIL[cpu].load(Ordering::Relaxed);
    if port == 0 {
        port = sonde_port_sommeil().map_or(SANS_PORT, u32::from);
        PORT_SOMMEIL[cpu].store(port, Ordering::Relaxed);
    }
    if port == SANS_PORT {
        unsafe { asm!("sti; hlt", options(nostack)); }
        return;
    }
    let avant = crate::kernel::timer::monotonic_ns();
    let reste = smp::echeance_minuteur_ns(cpu, avant);
    let connu = HABITUDE_NS[cpu].load(Ordering::Relaxed);
    let etage = etage_sommeil(ETAGE_PERMIS.load(Ordering::Relaxed), connu, reste);
    if etage == ETAGE_LEGER {
        unsafe { asm!("sti; hlt", options(nostack)); }
    } else {
        // L'interruption qui reveille est servie a `sti`, une instruction plus
        // loin, donc avant toute lecture de l'etat par l'appelant.
        unsafe { asm!("in al, dx", "sti", "nop", in("dx") port as u16 + etage as u16 - 1, out("al") _, options(nostack)); }
    }
    let dormi = crate::kernel::timer::monotonic_ns().saturating_sub(avant);
    HABITUDE_NS[cpu].store(habitude(connu, dormi), Ordering::Relaxed);
    SOMMEILS[etage as usize - 1].fetch_add(1, Ordering::Relaxed);
    SOMMEILS_NS[etage as usize - 1].fetch_add(dormi, Ordering::Relaxed);
}
