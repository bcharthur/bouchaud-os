//! BOUCHAUD_BLUETOOTHD_V1 -- ce qui reste du Bluetooth dans le noyau : l'USB, les
//! entrees, le son, les secrets. Ce que disent les appareils se lit dans
//! `/bin/bluetoothd` (`userland/services/bluetoothd`), un programme confine.

pub mod choix;
pub mod entree;
pub mod pilote;
#[path = "../../../userland/services/bluetoothd/src/protocole.rs"]
pub mod protocole;
mod service;
pub mod transport;
