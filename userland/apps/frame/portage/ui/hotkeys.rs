// SPDX-License-Identifier: GPL-3.0-only
//! Pas de raccourcis globaux pour les applications de Bouchaud OS.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction { TogglePause, ToggleMute, NextWallpaper }

pub struct GlobalHotkeys;
impl GlobalHotkeys {
    pub fn register_default() -> Result<Self, String> { Err("sans objet sur Bouchaud OS".into()) }
    pub fn poll_actions(&mut self) -> Vec<HotkeyAction> { Vec::new() }
    pub fn take_refusal(&mut self) -> bool { false }
}
