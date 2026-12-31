//! Le pave tactile d'un portable (BOUCHAUD_PAVE_TACTILE_V1), sans rien toucher
//! de la machine.
//!
//! `maitre` fait parler le controleur I2C (DesignWare, celui des portables Intel
//! et AMD) ; `hid` y suit « HID over I2C » 1.0 ; `rapport` lit la description
//! que le pave donne de lui-meme ; `gestes` en fait un pointeur, des clics et un
//! defilement. Le noyau ne fournit que des registres et du temps.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod gestes;
pub mod hid;
pub mod maitre;
pub mod rapport;
