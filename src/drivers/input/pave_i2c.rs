//! Le pave tactile d'un portable (BOUCHAUD_PAVE_TACTILE_V1).
//!
//! `system/pave-core` fait tout le travail ; ici, ses registres, son temps, et la
//! souris qu'il devient. Personne n'attend l'interruption du pave : il est
//! regarde cent vingt fois par seconde quand un doigt est dessus, quarante sinon.

use bouchaud_pave_core::{gestes::{Geste, Gestes}, hid::Appareil, maitre::{Cadence, Maitre, Panne, Registres}, rapport::Pave};

use crate::kernel::{memory, sync::SpinLock, task, timer};

/// Ou le trouver : ce que disent les tables du fabricant.
#[derive(Clone, Copy, Debug)]
pub struct Prise { pub base: u64, pub adresse: u16, pub vitesse: u32, pub registre: u16, pub cadence: Option<Cadence>, pub intel: bool }

static PRISE: SpinLock<Option<Prise>> = SpinLock::new(None);
const FENETRE: u64 = 0x1000;
const MS: u64 = timer::TICKS_PER_SECOND.div_ceil(1000);

struct Controleur(*mut u8);

impl Registres for Controleur {
    // SAFETY : `r` vient de `maitre`, toujours aligne et sous `FENETRE`, que
    // `ouvre` a projetee.
    fn lit(&mut self, r: u32) -> u32 { unsafe { (self.0.add(r as usize) as *const u32).read_volatile() } }
    fn ecrit(&mut self, r: u32, v: u32) { unsafe { (self.0.add(r as usize) as *mut u32).write_volatile(v) } }
    /// Un octet prend 25 us sur ce bus : quelques regards, puis on rend la main.
    fn patiente(&mut self, n: u32) -> bool {
        if n < 3 {
            let fin = timer::monotonic_ns() + 20_000;
            while timer::monotonic_ns() < fin { core::hint::spin_loop(); }
        } else { task::sleep_ticks(MS); }
        n < 60
    }
}

/// Une fois au plus : une machine n'a qu'un pave.
pub fn demarre(p: Prise) {
    // Le verrou est rendu avant de creer le fil.
    let premier = PRISE.lock().replace(p).is_none();
    if premier && !task::spawn_noyau_volume(fil, "pave-tactile") {
        crate::serial_println!("BOUCHAUD_PAVE etat=sans-fil");
    }
}

fn ouvre(p: &Prise) -> Result<(Appareil<Controleur>, Pave), Panne> {
    if memory::est_distribuable(p.base, FENETRE) { return Err(Panne::Inconnu); }
    let mut c = Controleur(memory::mappe_mmio(p.base, FENETRE).map_err(|_| Panne::Inconnu)?);
    // Intel tient ce controleur en remise a zero jusqu'a ce qu'on l'en sorte.
    if p.intel { c.ecrit(0x204, 0); c.ecrit(0x204, 7); task::sleep_ticks(MS); }
    let bus = Maitre::ouvre(c, p.adresse, p.vitesse, p.cadence)?;
    let (mut a, description) = Appareil::ouvre(bus, p.registre, &mut |ms| task::sleep_ticks(ms as u64 * MS))?;
    let pave = Pave::lis(&description).ok_or(Panne::Inconnu)?;
    // Sans ce reglage, il se ferait passer pour une simple souris.
    if let Some((id, ordre)) = pave.ordre_precision() { a.regle(id, &ordre)?; }
    Ok((a, pave))
}

fn injecte(source: usize, g: Geste) {
    use crate::drivers::mouse::inject_usb_report as dit;
    if g.touche != 0 { dit(source, g.boutons | g.touche, 0, 0, 0); }
    let (mut dx, mut dy, mut roue) = (g.dx, g.dy, g.roue);
    loop {
        let pas = |v: &mut i32| { let p = (*v).clamp(-127, 127); *v -= p; p as i8 };
        dit(source, g.boutons, pas(&mut dx), pas(&mut dy), pas(&mut roue));
        if (dx, dy, roue) == (0, 0, 0) { return; }
    }
}

fn prise() -> Option<Prise> { *PRISE.lock() }

fn fil() -> ! {
    crate::kernel::task::si_panique(fil);
    let Some(p) = prise() else { task::exit_current(0) };
    let mut essai = 0;
    let (mut a, mut pave) = loop {
        match ouvre(&p) {
            Ok(o) => break o,
            Err(e) => {
                crate::serial_println!("BOUCHAUD_PAVE etat=refuse raison={:?} base={:#x} adresse={:#x}", e, p.base, p.adresse);
                essai += 1;
                if essai == 3 { task::exit_current(0); }
                task::sleep_ticks(500 * MS);
            }
        }
    };
    crate::serial_println!("BOUCHAUD_PAVE etat=pret adresse={:#x} par_cm={:?}", p.adresse, pave.par_cm);
    let source = crate::drivers::mouse::reserve_source_souris();
    let mut gestes = Gestes::neufs(pave.par_cm);
    let (mut entendu, mut tenu) = (0, false);
    loop {
        let maintenant = timer::monotonic_ms();
        if let Ok(Some(r)) = a.rapport() {
            entendu = maintenant;
            if let Some(g) = pave.decode(r).and_then(|t| gestes.avance(&t, maintenant)) {
                // Un bouton rendu se dit comme un appui : c'est lui qui reveille le bureau.
                if g != Geste::default() || gestes.actif() || tenu { injecte(source, g); }
                tenu = g.boutons != 0;
            }
        } else if gestes.actif() && maintenant > entendu + 200 {
            if let Some(g) = gestes.oublie() { injecte(source, g); }
            tenu = false;
        }
        task::sleep_ticks(if gestes.actif() { 8 } else { 25 } * MS);
    }
}
