//! Qui a signe une application (BOUCHAUD_EDITEUR_V1, BOUCHAUD_EDITEUR_PQ_V1).
//!
//! La signature est en QUEUE du fichier, ou un chargeur ELF ne la lit pas :
//!
//!   v1  cle Ed25519 (32), signature (64), `MAGIE_1`
//!   v2  cle Ed25519 (32), signature (64), cle ML-DSA-65 (1952), signature
//!       (3309), `MAGIE_2`
//!
//! v1 signe `DOMAINE_1` puis le SHA-512 de ce qui precede. En v2, les DEUX
//! signent `DOMAINE_2` puis le SHA-512 de (ce SHA-512, les deux cles) : aucune
//! moitie ne se detache ni ne s'echange. Les deux doivent etre bonnes.
use crate::ed25519::{self, Sha512};
use crate::mldsa;

pub const MAGIE_1: &[u8; 16] = b"BOUCHAUD-SIGNE1\n";
pub const MAGIE_2: &[u8; 16] = b"BOUCHAUD-SIGNE2\n";
pub const DOMAINE_1: &[u8; 24] = b"bouchaud-application-v1\n";
pub const DOMAINE_2: &[u8; 24] = b"bouchaud-application-v2\n";
/// Separe cet usage d'une cle ML-DSA de tout autre.
pub const CONTEXTE: &[u8] = b"bouchaud-application";

pub const OCTETS_1: usize = 32 + 64 + 16;
pub const OCTETS_2: usize = 32 + 64 + mldsa::CLE + mldsa::SIGNATURE + 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signataire {
    Personne,
    Cle([u8; 32]),
    /// La cle Ed25519, et l'empreinte de la cle ML-DSA-65.
    Double([u8; 32], [u8; 32]),
}

/// Combien des derniers octets du fichier sont sa signature (`fin` : au plus
/// `OCTETS_2` d'entre eux).
pub fn longueur(fin: &[u8]) -> usize {
    if fin.len() >= OCTETS_2 && fin.ends_with(MAGIE_2) { OCTETS_2 }
    else if fin.len() >= OCTETS_1 && fin.ends_with(MAGIE_1) { OCTETS_1 }
    else { 0 }
}

fn message(domaine: &[u8; 24], empreinte: &[u8; 64]) -> [u8; 88] {
    let mut m = [0; 88];
    m[..24].copy_from_slice(domaine);
    m[24..].copy_from_slice(empreinte);
    m
}

/// `None` : une signature est la, et elle est fausse. `empreinte` : le SHA-512 du
/// fichier sans sa signature.
pub fn signataire(fin: &[u8], empreinte: &[u8; 64]) -> Option<Signataire> {
    let n = longueur(fin);
    let q = &fin[fin.len() - n..];
    if n == 0 { return Some(Signataire::Personne); }
    let cle: [u8; 32] = q[..32].try_into().ok()?;
    let signature: [u8; 64] = q[32..96].try_into().ok()?;
    if n == OCTETS_1 {
        return ed25519::verifie(&cle, &message(DOMAINE_1, empreinte), &signature).then_some(Signataire::Cle(cle));
    }
    let (pq, reste) = q[96..].split_at(mldsa::CLE);
    let pq: &[u8; mldsa::CLE] = pq.try_into().ok()?;
    let signature_pq: &[u8; mldsa::SIGNATURE] = reste[..mldsa::SIGNATURE].try_into().ok()?;
    let mut h = Sha512::new();
    h.update(empreinte);
    h.update(&cle);
    h.update(pq);
    let m = message(DOMAINE_2, &h.finalize());
    if !ed25519::verifie(&cle, &m, &signature) || !mldsa::verifie(pq, CONTEXTE, &m, signature_pq) { return None; }
    let mut h = Sha512::new();
    h.update(pq);
    let mut e = [0; 32];
    e.copy_from_slice(&h.finalize()[..32]);
    Some(Signataire::Double(cle, e))
}
