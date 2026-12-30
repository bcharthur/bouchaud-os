//! LE disque interne de la machine, quel que soit son pilote : NVMe d'abord,
//! SATA sinon. Un seul est mis en service, et un seul volume le porte.

use super::{ahci, bloc, ecriture_interne, nvme};

pub const VOLUME: bloc::Volume = nvme::VOLUME_INTERNE;

/// Rend `true` quand un disque interne est utilisable.
pub fn bring_up() -> bool {
    // Les images de laboratoire ne connaissent que le NVMe dont elles portent
    // le numero de serie : un disque SATA n'y est meme pas ouvert.
    nvme::bring_up() || (matches!(ecriture_interne::POLITIQUE, ecriture_interne::regle::Politique::Libre) && ahci::bring_up())
}

pub fn present() -> bool { nvme::present() || ahci::present() }

pub fn hors_service() -> bool { nvme::hors_service() || ahci::hors_service() }

/// Capacite en blocs et taille de bloc.
pub fn geometrie() -> Option<(u64, usize)> {
    let d = bloc::descripteur(VOLUME);
    (present() && d.blocs != 0).then_some((d.blocs, d.taille_bloc))
}
