// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_RAMDISK_ZSTD_V1 -- le systeme d'un slot, compresse en zstd.
//!
//! Meme contrat que le gzip qu'il remplace (`inflate::gzip_decode_dans`) : la
//! taille en clair est lue AVANT toute allocation, la sortie va dans une
//! tranche de cette taille exacte, et la somme de controle est EXIGEE. La
//! fenetre est bornee : c'est ce que le decodeur alloue pendant l'amorcage.
#![cfg_attr(not(test), no_std)]

use ruzstd::decoding::FrameDecoder;

const MAGIE: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
/// `zstd --long=24` dans `tools/release/build_trigkey_ab_image.sh`.
pub const FENETRE_MAX: u64 = 16 * 1024 * 1024;

pub fn est_zstd(brut: &[u8]) -> bool {
    brut.starts_with(&MAGIE)
}

/// La taille en clair annoncee par l'en-tete (RFC 8878, 3.1.1.1), lue sans
/// allouer : la memoire physique la demande avant que le tas existe. `None` si
/// le flux n'est pas acceptable : taille absente, sans somme de controle, avec
/// dictionnaire, fenetre trop grande.
pub fn taille_annoncee(brut: &[u8]) -> Option<usize> {
    if !est_zstd(brut) {
        return None;
    }
    let d = *brut.get(4)?;
    let (un_segment, reserve, somme, dictionnaire) = (d & 0x20 != 0, d & 8 != 0, d & 4 != 0, d & 3);
    if reserve || !somme || dictionnaire != 0 {
        return None;
    }
    let octets = match d >> 6 { 0 if un_segment => 1, 0 => return None, 1 => 2, 2 => 4, _ => 8 };
    let debut = if un_segment { 5 } else { 6 };
    let mut brute = [0u8; 8];
    brute[..octets].copy_from_slice(brut.get(debut..debut + octets)?);
    let taille = u64::from_le_bytes(brute).checked_add(if octets == 2 { 256 } else { 0 })?;
    let fenetre = if un_segment { taille } else {
        let base = 1u64 << (10 + (brut[5] >> 3));
        base + base / 8 * (brut[5] & 7) as u64
    };
    if taille == 0 || fenetre > FENETRE_MAX {
        return None;
    }
    usize::try_from(taille).ok()
}

/// Decompresse dans `dest`, dont la longueur doit etre la taille annoncee.
pub fn decode_dans(brut: &[u8], dest: &mut [u8]) -> Result<(), &'static str> {
    if taille_annoncee(brut).ok_or("zstd_entete")? != dest.len() {
        return Err("zstd_destination");
    }
    let mut decodeur = FrameDecoder::new();
    decodeur.set_max_window_size(FENETRE_MAX);
    let n = decodeur.decode_all(brut, dest).map_err(|_| "zstd_flux")?;
    if n != dest.len() {
        return Err("zstd_longueur");
    }
    let attendue = decodeur.get_checksum_from_data();
    if attendue.is_none() || attendue != decodeur.get_calculated_checksum() {
        return Err("zstd_somme");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    /// L'encodeur de reference : il ne partage rien avec le decodeur.
    fn zstd(clair: &[u8], options: &[&str]) -> Vec<u8> {
        let mut c = Command::new("zstd").args(options).args(["-q", "-c", "--stream-size", &clair.len().to_string()])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("zstd absent de l'hote");
        let mut entree = c.stdin.take().unwrap();
        let copie = clair.to_vec();
        let f = std::thread::spawn(move || entree.write_all(&copie).unwrap());
        let sortie = c.wait_with_output().unwrap();
        f.join().unwrap();
        assert!(sortie.status.success());
        sortie.stdout
    }

    fn echantillon(n: u32) -> Vec<u8> {
        let mut x: u32 = 0x1234_5678;
        (0..n).map(|i| {
            x ^= x << 13; x ^= x >> 17; x ^= x << 5;
            if i % 3 == 0 { x as u8 } else { b"BOUCHAUD"[(i % 8) as usize] }
        }).collect()
    }

    fn decode(z: &[u8]) -> Result<Vec<u8>, &'static str> {
        let mut v = vec![0; taille_annoncee(z).ok_or("zstd_entete")?];
        decode_dans(z, &mut v).map(|_| v)
    }

    #[test]
    fn aller_retour_exact() {
        // Le second depasse la fenetre : le decodeur doit rendre au fur et a mesure.
        for n in [600_000, 40_000_000] {
            let clair = echantillon(n);
            assert!(decode(&zstd(&clair, &["-6", "--long=24", "-T4"])).unwrap() == clair);
        }
    }

    #[test]
    fn toute_alteration_est_refusee() {
        let clair = echantillon(600_000);
        let z = zstd(&clair, &["-19", "--long=24"]);
        for i in (0..z.len()).step_by(z.len() / 97) {
            let mut m = z.clone();
            m[i] ^= 0x10;
            assert!(decode(&m).map_or(true, |v| v == clair), "octet {i}");
        }
        let mut somme = z.clone();
        *somme.last_mut().unwrap() ^= 1;
        assert_eq!(decode(&somme), Err("zstd_somme"));
        for n in [0, 3, 8, 1000, z.len() - 5, z.len() - 1] {
            assert!(decode(&z[..n]).is_err(), "tronque a {n}");
        }
        let mut suite = z.clone();
        suite.extend_from_slice(b"reste");
        assert!(decode(&suite).is_err());
    }

    #[test]
    fn entete_hors_contrat_refuse() {
        let clair = echantillon(40_000_000);
        assert_eq!(taille_annoncee(&zstd(&clair, &["-3", "--long=26"])), None, "fenetre trop grande");
        let petit = echantillon(100_000);
        assert_eq!(taille_annoncee(&zstd(&petit, &["-3", "--no-check"])), None, "sans somme");
        assert_eq!(taille_annoncee(b"\x1f\x8b gzip"), None);
        let z = zstd(&petit, &["-3"]);
        assert_eq!(decode_dans(&z, &mut vec![0; petit.len() - 1]), Err("zstd_destination"));
    }
}
