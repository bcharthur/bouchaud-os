//! BOUCHAUD_RAMDISK_GZIP_V1 -- le decodage VERIFIE du ramdisk compresse.
//!
//! Le code teste est celui du noyau (`src/net/encoding/inflate.rs`). Les flux
//! gzip sont produits par `gzip` de l'hote (un encodeur qui ne partage rien
//! avec le decodeur) ; sans `gzip` sur l'hote, les cas qui en dependent sont
//! sautes en le disant.
extern crate alloc;

#[path = "../../src/net/encoding/inflate.rs"]
#[allow(dead_code)]
pub mod inflate_reel;

pub mod brotli {
    pub fn decode(_body: &[u8]) -> Option<alloc::vec::Vec<u8>> { None }
}
pub mod net { pub mod encoding { pub use crate::brotli; } }

use std::io::Write;
use std::process::{Command, Stdio};

fn gzip(donnees: &[u8]) -> Option<Vec<u8>> {
    let mut c = Command::new("gzip").args(["-9", "-n", "-c"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
    c.stdin.take()?.write_all(donnees).ok()?;
    let o = c.wait_with_output().ok()?;
    o.status.success().then_some(o.stdout)
}

fn echantillon() -> Vec<u8> {
    // Melange compressible / pseudo-aleatoire : les trois types de blocs.
    let mut v = Vec::new();
    let mut x: u32 = 0x1234_5678;
    for i in 0..600_000u32 {
        x ^= x << 13; x ^= x >> 17; x ^= x << 5;
        v.push(if i % 3 == 0 { (x & 0xFF) as u8 } else { b"BOUCHAUD"[(i % 8) as usize] });
    }
    v
}

#[test]
fn aller_retour_exact() {
    let clair = echantillon();
    let Some(z) = gzip(&clair) else { eprintln!("gzip absent : saute"); return };
    let r = inflate_reel::gzip_decode_verifie(&z, 1 << 30).expect("decodage");
    assert_eq!(r, clair);
    assert_eq!(r.capacity(), clair.len(), "sortie dimensionnee d'avance, sans reallocation");
}

#[test]
fn crc_faux_refuse() {
    let clair = echantillon();
    let Some(mut z) = gzip(&clair) else { return };
    let n = z.len();
    z[n - 8] ^= 1;
    assert_eq!(inflate_reel::gzip_decode_verifie(&z, 1 << 30), Err("gzip_crc"));
}

#[test]
fn longueur_annoncee_fausse_refusee() {
    let clair = echantillon();
    let Some(mut z) = gzip(&clair) else { return };
    let n = z.len();
    z[n - 4] ^= 1;
    assert!(inflate_reel::gzip_decode_verifie(&z, 1 << 30).is_err());
}

#[test]
fn plafond_respecte() {
    let clair = echantillon();
    let Some(z) = gzip(&clair) else { return };
    assert_eq!(inflate_reel::gzip_decode_verifie(&z, clair.len() - 1), Err("gzip_trop_grand"));
}

#[test]
fn flux_tronque_refuse() {
    let clair = echantillon();
    let Some(z) = gzip(&clair) else { return };
    assert!(inflate_reel::gzip_decode_verifie(&z[..z.len() / 2], 1 << 30).is_err());
    assert!(inflate_reel::gzip_decode_verifie(&z[..12], 1 << 30).is_err());
}

#[test]
fn pas_un_gzip() {
    assert_eq!(inflate_reel::gzip_decode_verifie(b"ustar00 pas du tout gzip", 1 << 30), Err("gzip_entete"));
}

#[test]
fn dans_une_tranche_fixe() {
    let clair = echantillon();
    let Some(z) = gzip(&clair) else { return };
    assert_eq!(inflate_reel::gzip_taille_annoncee(&z), Some(clair.len()));
    let mut dest = vec![0u8; clair.len()];
    assert_eq!(inflate_reel::gzip_decode_dans(&z, &mut dest), Ok(clair.len()));
    assert_eq!(dest, clair);
}

#[test]
fn tranche_de_mauvaise_taille_refusee() {
    let clair = echantillon();
    let Some(z) = gzip(&clair) else { return };
    let mut petit = vec![0u8; clair.len() - 1];
    assert_eq!(inflate_reel::gzip_decode_dans(&z, &mut petit), Err("gzip_destination"));
}

#[test]
fn isize_menteur_ne_deborde_pas() {
    // Trailer qui annonce MOINS que le flux : la sortie bornee refuse au lieu
    // d'ecrire au-dela de la tranche.
    let clair = echantillon();
    let Some(mut z) = gzip(&clair) else { return };
    let n = z.len();
    let faux = (clair.len() as u32 - 4096).to_le_bytes();
    z[n - 4..].copy_from_slice(&faux);
    let mut dest = vec![0u8; clair.len() - 4096];
    assert!(inflate_reel::gzip_decode_dans(&z, &mut dest).is_err());
}
