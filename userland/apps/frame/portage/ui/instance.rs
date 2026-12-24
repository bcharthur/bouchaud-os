// SPDX-License-Identifier: GPL-3.0-only
//! Une seule application a la fois. Un second lancement pose `ouvre` dans le
//! dossier de la session ; la premiere rouvre alors sa fenetre.

use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub type ActivateEvent = Arc<AtomicBool>;

pub struct SingleInstanceGuard { activate_event: ActivateEvent, _verrou: File }

impl SingleInstanceGuard {
    pub fn acquire() -> Result<Option<Self>, String> {
        let dossier = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).ok_or("XDG_RUNTIME_DIR absent")?;
        fs::create_dir_all(&dossier).map_err(|e| e.to_string())?;
        let ouvre = dossier.join("ouvre");
        let verrou = OpenOptions::new().create(true).truncate(false).write(true).open(dossier.join("verrou")).map_err(|e| e.to_string())?;
        if rustix::fs::flock(&verrou, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_err() {
            let _ = fs::write(&ouvre, []);
            return Ok(None);
        }
        let _ = fs::remove_file(&ouvre);
        frame_desktop_host::pause(false);
        let activate_event = ActivateEvent::default();
        let drapeau = Arc::clone(&activate_event);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            if fs::remove_file(&ouvre).is_ok() {
                drapeau.store(true, Ordering::Release);
                crate::window::wake_main_loop();
            }
        });
        Ok(Some(Self { activate_event, _verrou: verrou }))
    }
    pub fn activate_event(&self) -> ActivateEvent { Arc::clone(&self.activate_event) }
}
