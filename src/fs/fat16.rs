//! Lecture d'UN fichier de la racine d'un volume FAT16.
//!
//! L'outil d'image fabrique les slots systeme en FAT16 (le volume est trop petit
//! pour du FAT32 conforme). L'installateur y reprend le noyau. Lecture seule, et
//! rien d'autre : ni dossiers, ni ecriture. Chaque champ vient du disque et est
//! donc verifie avant de servir a calculer une adresse.

use alloc::vec;
use alloc::vec::Vec;

use super::gpt::Support;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refus { Lecture, PasFat16, Absent, TropGros, Chaine, Memoire }

fn u16a(o: &[u8], i: usize) -> u32 { u16::from_le_bytes([o[i], o[i + 1]]) as u32 }
fn u32a(o: &[u8], i: usize) -> u32 { u32::from_le_bytes([o[i], o[i + 1], o[i + 2], o[i + 3]]) }

/// Les places des 13 caracteres d'un nom long dans son entree.
const LONG: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

/// Lit `nom` (exact, nom long) a la racine du volume qui commence a `premier`
/// et tient dans `blocs`. Refuse plus de `max` octets.
pub fn lit_fichier<S: Support>(s: &mut S, premier: u64, blocs: u64, nom: &str, max: usize) -> Result<Vec<u8>, Refus> {
    let t = s.taille_bloc();
    if t < 512 { return Err(Refus::PasFat16); }
    let mut b = vec![0u8; t];
    if !s.lit(premier, &mut b) { return Err(Refus::Lecture); }
    let (par_amas, reserves, fats, entrees) = (b[13] as u32, u16a(&b, 14), b[16] as u32, u16a(&b, 17));
    let (court, par_fat) = (u16a(&b, 19), u16a(&b, 22));
    let total = if court != 0 { court } else { u32a(&b, 32) };
    if b[510] != 0x55 || b[511] != 0xAA || u16a(&b, 11) as usize != t
        || !par_amas.is_power_of_two() || reserves == 0 || !(1..=2).contains(&fats)
        || entrees == 0 || par_fat == 0 || total as u64 > blocs
    {
        return Err(Refus::PasFat16);
    }
    let racine = reserves + fats * par_fat;
    let secteurs_racine = (entrees * 32).div_ceil(t as u32);
    let donnees = racine + secteurs_racine;
    let amas = total.checked_sub(donnees).ok_or(Refus::PasFat16)? / par_amas;
    // C'est le NOMBRE D'AMAS, et lui seul, qui distingue FAT12, FAT16 et FAT32.
    if !(4085..65525).contains(&amas) || (amas as usize + 2) * 2 > par_fat as usize * t {
        return Err(Refus::PasFat16);
    }

    let mut r = vec![0u8; secteurs_racine as usize * t];
    if !s.lit(premier + racine as u64, &mut r) { return Err(Refus::Lecture); }
    let (mut debut, taille) = trouve(&r[..entrees as usize * 32], nom).ok_or(Refus::Absent)?;
    if taille > max { return Err(Refus::TropGros); }

    let mut fat = vec![0u8; par_fat as usize * t];
    if !s.lit(premier + reserves as u64, &mut fat) { return Err(Refus::Lecture); }
    let octets_amas = par_amas as usize * t;
    let compte = taille.div_ceil(octets_amas);
    let mut sortie = Vec::new();
    sortie.try_reserve_exact(compte * octets_amas).map_err(|_| Refus::Memoire)?;
    sortie.resize(compte * octets_amas, 0);
    let mut fait = 0;
    while fait < compte {
        // Les amas qui se suivent se lisent d'un coup, un Mio au plus.
        let mut n = 0;
        let mut courant = debut;
        while fait + n < compte && courant == debut + n as u32 && n * octets_amas < 1 << 20 {
            if !(2..amas + 2).contains(&courant) { return Err(Refus::Chaine); }
            courant = u16a(&fat, courant as usize * 2);
            n += 1;
        }
        let lba = premier + donnees as u64 + (debut as u64 - 2) * par_amas as u64;
        if !s.lit(lba, &mut sortie[fait * octets_amas..(fait + n) * octets_amas]) { return Err(Refus::Lecture); }
        fait += n;
        debut = courant;
    }
    // La chaine doit finir exactement ou la taille le dit.
    if compte > 0 && debut < 0xFFF8 { return Err(Refus::Chaine); }
    sortie.truncate(taille);
    Ok(sortie)
}

/// Premier amas et taille du fichier `nom` (nom long) dans la racine.
fn trouve(racine: &[u8], nom: &str) -> Option<(u32, usize)> {
    let mut long: Vec<u16> = Vec::new();
    let mut somme = 0u8;
    for e in racine.chunks_exact(32) {
        match (e[0], e[11]) {
            (0, _) => return None,
            (0xE5, _) => long.clear(),
            (ordre, 0x0F) => {
                // Les morceaux arrivent du dernier au premier.
                if ordre & 0x40 != 0 { long.clear(); somme = e[13]; }
                if e[13] != somme || long.len() > 13 * 20 { long.clear(); continue; }
                let morceau: Vec<u16> = LONG.iter().map(|&i| u16a(e, i) as u16).take_while(|&c| c != 0).collect();
                long.splice(0..0, morceau);
            }
            (_, attributs) => {
                let calcul = e[..11].iter().fold(0u8, |s, &c| s.rotate_right(1).wrapping_add(c));
                if attributs & 0x18 == 0 && calcul == somme && long.iter().copied().eq(nom.encode_utf16()) {
                    return Some((u16a(e, 26), u32a(e, 28) as usize));
                }
                long.clear();
            }
        }
    }
    None
}
