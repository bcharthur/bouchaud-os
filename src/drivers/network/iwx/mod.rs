//! Pilote Wi-Fi Intel AX200 et AX201 (iwx) : la carte, sa memoire et ses anneaux. Le
//! protocole de son firmware et tout ce qui vient des ondes se lisent dans `/bin/wifid`
//! (`userland/services/wifid`), un programme confine.
pub mod anneaux;
pub mod carte;
pub mod cmd;
pub mod ctxt;
pub mod fw;
pub mod hw;
pub mod pilote;
#[path = "../../../../userland/services/wifid/src/protocole.rs"]
pub mod protocole;
pub mod regs;
mod service;
pub mod tx;
