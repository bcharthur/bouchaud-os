//! Systeme de fichiers de Bouchaud OS.
//!
//! Le systeme vivant est `ramfs`, en memoire. Ce qui doit survivre a
//! l'extinction passe par `persistance`, qui deplie une zone du disque de
//! donnees dans `/persist` au demarrage et l'y reecrit sur `sync`, sur `fsync`
//! d'un fichier persistant, et -- pour tout le reste -- par l'ecriture differee
//! (`ecriture_differee`, au plus quelques secondes apres la modification).
//! Les dossiers personnels (`dossiers`) vivent sous `/persist/home`.
//!
//! La suite est dans `docs/current/ROADMAP_CURRENT.md`.

pub mod atelier;
pub mod atelier_format;
pub mod avant;
pub mod chiffre_format;
pub mod chiffrement;
pub mod backing;
#[cfg(volume_outils)]
mod outils_index;
#[cfg(volume_rr)]
pub mod volume_rr;
pub mod backing_attrib;
pub mod cle_format;
pub mod cle_usb;
pub mod fat16;
pub mod fat32;
pub mod cache_jetable;
pub mod contenu;
pub mod inotify;
pub mod navigateur;
pub mod inotify_core;
pub mod dossiers;
pub mod durabilite;
pub mod dossiers_politique;
pub mod ecriture_differee;
pub mod ecriture_differee_politique;
pub mod gpt;
/// BOUCHAUD_FIND_PARCOURS_V1 : parcours pur et borne (find).
pub mod parcours;
pub mod persistance;
pub mod noms;
pub mod operations;
pub mod liens;
pub mod ramfs;
pub mod secrets;
pub mod renommage;
pub mod vfs_chemins;
pub mod vfs;
pub mod tar;
