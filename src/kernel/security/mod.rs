pub mod wx;
pub mod access;
pub mod audit;
pub mod autorisations;
pub mod capability;
pub mod chemins;
pub mod credentials;
pub mod execution;
pub mod filesystem;
pub mod lancements;
pub mod memory;
pub mod natif;
pub mod network;
pub mod path;
pub mod permissions;
pub mod policy;
pub mod profile;
pub mod repetition;
pub mod retrait;
pub mod sandbox;
pub mod syscall;

pub use capability::Capabilities;
pub use profile::SecurityProfile;

pub fn state() -> &'static str {
    "active (credentials per-processus, capabilities, W^X/NX, sandbox, audit)"
}
