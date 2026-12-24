//! BOUCHAUD_REPARTITEUR_GRAPHIQUE_V1 -- capacite Graphismes (ABI 1.9).
//!
//! Le noyau n'offre ici que des MECANISMES : dire l'etat de l'affichage,
//! executer une etape du moteur de copie, changer de mode avec retour
//! automatique, donner la classe d'une famille de fenetre. Quand et pourquoi
//! le faire se decide hors du ring 0, dans `/bin/graphismed`.

use core::sync::atomic::{AtomicU64, AtomicU8, Ordering::Relaxed};

use super::abi::types::{Error, HandleId, ObjectKind, Result, Rights};
use super::abi::usercopy;
use super::abi::wire::{GraphicsLoad, GraphicsState};
use super::handle;
use crate::drivers::{amd::sdma as amd_sdma, dcn_echange, dcn_edid, dcn_mode};
use crate::kernel::task::{self, Priorite};

/// Ce que le superviseur recoit : de quoi le deleguer, attenue.
pub const DROITS: Rights = Rights(
    Rights::INSPECT.0 | Rights::GRAPHICS_CONTROL.0 | Rights::DUP.0 | Rights::TRANSFER.0,
);

/// Horloge pixel du mode pose par le micrologiciel (1080p60).
const PIXEL_MICROLOGICIEL_KHZ: u32 = 148_500;
const CHARGES_MAX: usize = 256;

static ORDRES: AtomicU64 = AtomicU64::new(0);
static DERNIER_CLASSEMENT_NS: AtomicU64 = AtomicU64::new(0);

fn exige(args: &[u64; 6], droit: Rights) -> Result<()> {
    handle::current_table()
        .lookup_kind(HandleId::from_raw(args[0]), droit, ObjectKind::Graphismes)
        .map(|_| ())
}

/// Le repartiteur a-t-il lu les charges il y a moins de deux secondes ? Mort
/// ou absent, le bureau reprend sa propre regle de priorite.
pub fn repartiteur_present() -> bool {
    let dernier = DERNIER_CLASSEMENT_NS.load(Relaxed);
    dernier != 0 && crate::kernel::timer::monotonic_ns().saturating_sub(dernier) < 2_000_000_000
}

/// FNV-1a du commit construit.
fn empreinte() -> u64 {
    crate::kernel::blackbox::BUILD_COMMIT
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h, o| (h ^ o as u64).wrapping_mul(0x100_0000_01b3))
}

pub fn etat(args: [u64; 6]) -> Result<u64> {
    exige(&args, Rights::INSPECT)?;
    let (frames, missed) = crate::gui::mesures_sortie::reference::cumul();
    let flags = [
        dcn_edid::mode_cent().is_some(),
        dcn_mode::pixel_khz() != PIXEL_MICROLOGICIEL_KHZ,
        dcn_mode::echeance_ns().is_some(),
        dcn_echange::pret(),
        dcn_echange::actif(),
        dcn_echange::en_panne(),
        amd_sdma::en_service(),
        dcn_mode::affame(),
        matches!(
            crate::fs::persistance::etat_montage(),
            crate::fs::persistance::EtatMontage::Neuf | crate::fs::persistance::EtatMontage::Restaure
        ),
        MOTEUR.load(Relaxed) == OUVERTURE,
    ]
    .iter()
    .enumerate()
    .fold(0, |f, (i, &oui)| f | (oui as u32) << i);
    let etat = GraphicsState {
        flags,
        measured_mhz: dcn_mode::mesure_mhz(),
        frames,
        missed,
        gpu_faults: amd_sdma::pannes(),
        orders: ORDRES.load(Relaxed),
        build: empreinte(),
    };
    usercopy::write(args[1], &etat.bytes_le())?;
    Ok(0)
}

pub fn ordre(args: [u64; 6]) -> Result<u64> {
    exige(&args, Rights::GRAPHICS_CONTROL)?;
    let (numero, a, b) = (args[1], args[2], args[3]);
    if matches!(numero, 1..=5) {
        ORDRES.fetch_add(1, Relaxed);
    }
    let accepte = match (numero, a) {
        (1, 1..=6) => amd_sdma::essaie(a as u8),
        (2, 0 | 1) => dcn_echange::demande(a == 1),
        (3, 5..=60) => dcn_edid::mode_cent().is_some() && dcn_mode::demande(1, a as u32),
        (4, _) => dcn_mode::demande(2, 0),
        (5, _) => dcn_mode::demande(3, 0),
        (6, _) => dcn_mode::releve_manques().is_some(),
        (8, _) => {
            if a == 1 {
                PROMESSE_FIN_NS.store(crate::kernel::timer::monotonic_ns() + 3_000_000_000, Relaxed);
                let _ = MOTEUR.compare_exchange(0, PROMIS, Relaxed, Relaxed);
            }
            dcn_mode::laisse_paraitre()
        }
        (9, 0) => ouvre_moteur(),
        (7, _) => return classe(u32::try_from(a).map_err(|_| Error::InvalidArgument)?, b),
        _ => return Err(Error::InvalidArgument),
    };
    // Materiel absent, etape refusee ou demande deja en cours : rien n'a change.
    if accepte { Ok(0) } else { Err(Error::DeviceError) }
}

const PROMIS: u8 = 1;
const OUVERTURE: u8 = 2;
const FINI: u8 = 3;
static MOTEUR: AtomicU8 = AtomicU8::new(0);

/// Le moteur 3D va-t-il servir d'un instant a l'autre ? Le bureau attend alors
/// son fond anime sous l'ecran de demarrage (`gui::accueil`).
pub fn moteur_attendu() -> bool {
    match MOTEUR.load(Relaxed) {
        OUVERTURE => true,
        // Mode refuse, repartiteur mort : une promesse sans suite expire.
        PROMIS => crate::kernel::timer::monotonic_ns() < PROMESSE_FIN_NS.load(Relaxed),
        _ => false,
    }
}
static PROMESSE_FIN_NS: AtomicU64 = AtomicU64::new(0);

/// Ouvre le moteur 3D aux applications, une fois par demarrage. Dans un fil a
/// soi : cela prend deux secondes, et `serviced` relance un service muet une.
fn ouvre_moteur() -> bool {
    fn fil() -> ! {
        crate::drivers::amd::gfx::essaie(14);
        MOTEUR.store(FINI, Relaxed);
        task::exit_current(0)
    }
    if MOTEUR.load(Relaxed) >= OUVERTURE { return true; }
    MOTEUR.store(OUVERTURE, Relaxed);
    let parti = task::spawn_noyau(fil, "moteur-3d");
    if !parti { MOTEUR.store(FINI, Relaxed); }
    parti
}

/// Seules les familles de fenetres se classent : ni service, ni fil noyau.
fn classe(pid: u32, graphique: u64) -> Result<u64> {
    let voulue = match graphique {
        0 => Priorite::Normale,
        1 => Priorite::Interactive,
        _ => return Err(Error::InvalidArgument),
    };
    let racines = crate::gui::client::racines();
    let processus = task::processes();
    let mut courant = pid;
    // Une chaine de parents est finie ; la borne couvre un pid recycle.
    for _ in 0..32 {
        if racines.iter().any(|r| r.0 == courant) {
            task::pose_priorite_de(pid, voulue);
            return Ok(0);
        }
        match processus.iter().find(|p| p.pid == courant) {
            Some(p) if p.parent > 1 => courant = p.parent,
            _ => break,
        }
    }
    Err(Error::AccessDenied)
}

/// Rend le nombre de processus ecrits ; au-dela de `max`, les suivants sont tus.
pub fn charges(args: [u64; 6]) -> Result<u64> {
    exige(&args, Rights::INSPECT)?;
    let max = usize::try_from(args[2]).unwrap_or(usize::MAX);
    if max == 0 || max > CHARGES_MAX {
        return Err(Error::InvalidArgument);
    }
    let racines = crate::gui::client::racines();
    let mut octets = alloc::vec::Vec::new();
    let charges = task::charges_graphiques();
    for c in charges.iter().take(max) {
        let racine = racines.iter().find(|r| r.0 == c.pid);
        octets.extend_from_slice(&GraphicsLoad {
            pid: c.pid,
            parent: c.parent,
            flags: racine.is_some() as u32
                | (racine.is_some_and(|r| r.1) as u32) << 1
                | (c.interactif as u32) << 2,
            threads: c.fils,
            cpu_ns: c.cpu_ns,
            switches: c.commutations,
            burst_ns: c.salve_ns,
        }.bytes_le());
    }
    usercopy::write(args[1], &octets)?;
    DERNIER_CLASSEMENT_NS.store(crate::kernel::timer::monotonic_ns(), Relaxed);
    Ok(charges.len().min(max) as u64)
}
