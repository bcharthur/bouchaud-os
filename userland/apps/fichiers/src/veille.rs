//! Surveiller le dossier affiche (inotify) : la fenetre se met a jour quand une
//! autre application y ecrit, ou quand une cle USB s'en va.

use std::ffi::CString;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

extern "C" {
    fn inotify_init1(drapeaux: i32) -> i32;
    fn inotify_add_watch(fd: i32, chemin: *const std::ffi::c_char, masque: u32) -> i32;
    fn inotify_rm_watch(fd: i32, veille: i32) -> i32;
}
const NON_BLOQUANT_ET_FERME: i32 = 0o4000 | 0o2000000;
/// Attributs, fermeture apres ecriture, arrivees, departs, dossier disparu.
const MASQUE: u32 = 0x4 | 0x8 | 0x40 | 0x80 | 0x100 | 0x200 | 0x400 | 0x800;

/// Sans inotify, la fenetre se met encore a jour a chaque geste.
#[derive(Default)]
pub struct Veille {
    canal: Option<File>,
    active: Option<i32>,
}

impl Veille {
    pub fn nouvelle() -> Self {
        // SAFETY : aucun pointeur ; le descripteur rendu est a nous seuls.
        let fd = unsafe { inotify_init1(NON_BLOQUANT_ET_FERME) };
        // SAFETY : `fd` vient d'etre ouvert et rien d'autre ne le possede.
        Self { canal: (fd >= 0).then(|| unsafe { File::from_raw_fd(fd) }), active: None }
    }

    /// -1 sans inotify : `poll` ignore ce descripteur.
    pub fn fd(&self) -> RawFd {
        self.canal.as_ref().map_or(-1, |c| c.as_raw_fd())
    }

    pub fn surveille(&mut self, dossier: &Path) {
        let Ok(chemin) = CString::new(dossier.as_os_str().as_bytes()) else { return };
        let fd = self.fd();
        if fd < 0 {
            return;
        }
        // SAFETY : `fd` est ouvert, `chemin` vit pendant l'appel.
        unsafe {
            if let Some(ancienne) = self.active.take() {
                inotify_rm_watch(fd, ancienne);
            }
            let v = inotify_add_watch(fd, chemin.as_ptr(), MASQUE);
            self.active = (v >= 0).then_some(v);
        }
    }

    /// Oublie ce qui est arrive : l'appelant relit le dossier entier.
    pub fn vide(&mut self) {
        if let Some(c) = &mut self.canal {
            let mut o = [0u8; 4096];
            while matches!(c.read(&mut o), Ok(n) if n > 0) {}
        }
    }
}
