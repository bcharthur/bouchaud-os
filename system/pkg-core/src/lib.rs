//! bouchaud-pkg-core -- la POLITIQUE de la bibliotheque d'applications.
//!
//! BOUCHAUD_PAQUETS_V1. `no_std` + `alloc`, aucune dependance au noyau : meme
//! regle que `update-core`. Ce crate decide ; il n'ecrit sur aucun disque et ne
//! telecharge rien (`bo-ota` telecharge, un installateur en anneau 3 ecrit).
//!
//! Chaine de confiance, chaque maillon verifie avant le suivant :
//!
//!   cle de confiance (compilee dans le systeme)
//!     -> signature Ed25519 sur les octets EXACTS du manifeste   SIGNATURE FIABLE
//!     -> le manifeste nomme la charge : SHA-256 et longueur       CHARGE VALIDE
//!
//! Deux verdicts, jamais fondus : un hash correct d'une charge non signee n'est
//! pas un paquet de confiance. La signature est celle de l'EDITEUR DU DEPOT
//! (nous, ou un depot que l'utilisateur a choisi) : l'icone officielle d'un
//! paquet voyage DANS la charge signee, elle n'est jamais redessinee ici.
#![no_std]
extern crate alloc;

pub mod catalogue;
pub mod charge;
pub mod depot;
pub mod etat;
pub mod installateur;
pub mod manifeste;
pub mod paquet;
pub mod version;

/// SHA-256 du noyau (une seule implementation dans le depot, verifiee par ses
/// vecteurs de reference).
#[path = "../../../src/net/security/tls/sha256.rs"]
pub mod sha256;

pub use bouchaud_update_core::manifeste::CleDeConfiance;
