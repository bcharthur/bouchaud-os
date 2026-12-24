// SPDX-License-Identifier: GPL-3.0-only
//! Bouchaud OS n'a pas d'extension a installer : le fond est toujours pret.
//! `AssignmentHistory`, plus bas, est celui de frame-rust.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use frame_scene::MonitorWallpaperAssignment;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[allow(dead_code, reason = "les etats de GNOME, nommes par app.rs")]
pub(crate) enum SetupState { Ready, Outdated, Starting, NotInstalled, NeedsRelogin, Disabled, AllDisabled, Unsupported, Error }
impl SetupState { pub(crate) const fn shows_wallpapers(self) -> bool { matches!(self, Self::Ready | Self::Outdated) } }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetupNotice { pub(crate) state: SetupState, pub(crate) enable_failed: bool }

pub(crate) const fn failure_text(_: SetupState) -> Option<(&'static str, &'static str)> { None }

pub(crate) struct SetupWatcher;
impl SetupWatcher {
    pub(crate) fn start() -> Option<Self> { None }
    pub(crate) fn notice(&self) -> SetupNotice { SetupNotice { state: SetupState::Ready, enable_failed: false } }
    pub(crate) fn take_change(&self) -> Option<SetupNotice> { None }
    pub(crate) fn request_enable(&self) {}
}

