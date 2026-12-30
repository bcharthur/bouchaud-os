//! Bouchaud OS native kernel interfaces.
//!
//! This namespace is deliberately independent from Linux, Windows and macOS.
//! Compatibility layers live OUTSIDE this module and translate foreign ABIs
//! into Bouchaud-native concepts.
//!
//! CHANTIER 7 introduces the first real native object ABI: typed generational
//! handles, per-process handle tables, channels with handle passing, events,
//! wait sets and shared regions.  The x86-64 syscall entry routes the native
//! namespace here before the Linux compatibility dispatcher.

pub mod abi;
pub mod activite;
pub mod affichage;
pub mod entrees;
pub mod event;
pub mod fenetre;
pub mod flux;
pub mod graphismes;
pub mod handle;
pub mod io;
pub mod ipc;
pub mod memory;
pub mod network;
pub mod object;
pub mod partage;
pub mod son;
mod partage_attentes;
pub mod process;
pub mod scheduler;
pub mod shm;
pub mod stockage;
pub mod sync;
pub mod time;
pub mod waitset;
