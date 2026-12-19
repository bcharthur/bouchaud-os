//! BOUCHAUD_VOLUME_OUTILS_V1 -- index signe du volume « outils » (Claude Code).
//!
//! Les autres volumes ont leur index dans le noyau : en changer, c'est refaire
//! l'image. Celui-ci se met a jour seul. L'index recu du miroir n'est cru que
//! s'il porte la signature Ed25519 d'une cle que le systeme reconnait deja, et
//! une sequence au moins egale a celle du noyau (pas de retour en arriere).
//! Chaque bloc reste verifie contre l'index a chaque lecture.
//!
//! Format, gros-boutiste : `BOOUTIL1` | sequence u64 | octets u32 |
//! (taille u32, SHA-256) par bloc | signature de tout ce qui precede.
//! Module pur : teste sur l'hote par `tools/fs/test_outils_index.rs`.

pub const MAGIE: &[u8; 8] = b"BOOUTIL1";
pub const ENTETE: usize = 20;
pub const ENTREE: usize = 36;
pub const SIGNATURE: usize = 64;
pub const OCTETS_MAX: usize = 1 << 30;
/// Place d'un index garde sur STATE, complete par des zeros.
pub const PLACE: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Index<'a> {
    pub sequence: u64,
    /// Taille de l'archive decompressee.
    pub octets: usize,
    pub entrees: &'a [u8],
    /// L'index entier, signature comprise.
    pub brut: &'a [u8],
}

/// Lit la forme. `complete` : des zeros peuvent suivre (copie de STATE).
pub fn lis(brut: &[u8], bloc: usize, complete: bool) -> Option<Index<'_>> {
    if brut.len() < ENTETE + SIGNATURE || &brut[..8] != MAGIE {
        return None;
    }
    let sequence = u64::from_be_bytes(brut[8..16].try_into().ok()?);
    let octets = u32::from_be_bytes(brut[16..20].try_into().ok()?) as usize;
    if sequence == 0 || !(1024..=OCTETS_MAX).contains(&octets) || octets % 512 != 0 {
        return None;
    }
    let fin = ENTETE + octets.div_ceil(bloc) * ENTREE;
    let longueur = fin + SIGNATURE;
    if longueur > brut.len()
        || (longueur < brut.len() && !(complete && brut[longueur..].iter().all(|&b| b == 0)))
    {
        return None;
    }
    Some(Index { sequence, octets, entrees: &brut[ENTETE..fin], brut: &brut[..longueur] })
}

/// Un index venu d'ailleurs que du noyau : forme, signature et anti-retour.
pub fn admis<'a>(
    brut: &'a [u8],
    bloc: usize,
    complete: bool,
    plancher: u64,
    signature_valide: impl Fn(&[u8], &[u8; SIGNATURE]) -> bool,
) -> Result<Index<'a>, &'static str> {
    let index = lis(brut, bloc, complete).ok_or("forme")?;
    if index.sequence < plancher {
        return Err("retour_en_arriere");
    }
    let (message, signature) = index.brut.split_at(index.brut.len() - SIGNATURE);
    if !signature_valide(message, signature.try_into().map_err(|_| "forme")?) {
        return Err("signature");
    }
    Ok(index)
}
