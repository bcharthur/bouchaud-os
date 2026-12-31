//! Ce que les applications demandent au bureau. Aucune n'est dans le noyau.

pub(crate) mod releve;
pub(crate) mod terminal_exec;

// ── Demandes d'ouverture ──────────────────────────────────────────────────────
//
// BOUCHAUD_NOTES_OUVRIR_V1 : le Terminal et Fichiers demandent qu'un fichier
// s'ouvre dans Notes.
// Une application n'a pas acces a la liste des fenetres : elle depose la
// demande, le bureau la prend a son prochain tour et ouvre la fenetre.

static DEMANDE_NOTES: crate::kernel::sync::SpinLock<Option<alloc::string::String>> =
    crate::kernel::sync::SpinLock::new(None);

pub(crate) fn demande_notes(chemin: alloc::string::String) {
    *DEMANDE_NOTES.lock() = Some(chemin);
}

pub(crate) fn prends_demande_notes() -> Option<alloc::string::String> {
    DEMANDE_NOTES.lock().take()
}

/// BOUCHAUD_API_NATIVE_V1 : Fichiers demande d'ouvrir une application `.bo`.
static DEMANDE_NATIVE: crate::kernel::sync::SpinLock<Option<alloc::string::String>> =
    crate::kernel::sync::SpinLock::new(None);

pub(crate) fn demande_native(chemin: alloc::string::String) { *DEMANDE_NATIVE.lock() = Some(chemin); }

pub(crate) fn prends_demande_native() -> Option<alloc::string::String> { DEMANDE_NATIVE.lock().take() }

mod rendu;
pub(crate) use rendu::{draw_app, geste};
