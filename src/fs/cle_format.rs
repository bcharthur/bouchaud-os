//! Ce que porte une cle USB, et comment la preparer proprement
//! (BOUCHAUD_CLE_FORMAT_V1). Pur : `tools/fs/test_cle_format.rs`.
//!
//! Une cle formatee par Bouchaud OS porte une table MBR a une partition FAT32,
//! alignee sur 1 Mio : c'est ce que lisent Windows, macOS, Linux, mais aussi les
//! televisions, imprimantes et consoles, qui ignorent souvent le GPT.

use super::{fat32, gpt};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use gpt::Support;

/// Ce qu'on a trouve sur une cle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Contenu {
    /// Un volume FAT32 : premier bloc, nombre de blocs.
    Fat32 { debut: u64, blocs: u64 },
    /// La cle porte un systeme Bouchaud OS : ni montee, ni formatee d'ici.
    SystemeBouchaud,
    /// Un format reconnu que Bouchaud OS ne lit pas.
    Autre(&'static str),
    /// Rien de reconnaissable : a formater.
    Vide,
    Illisible,
}

const ALIGNEMENT: u64 = 1 << 20;

/// Le format que porte un premier secteur (et la suite, pour ext).
fn reconnait<S: Support>(s: &mut S, debut: u64) -> Option<&'static str> {
    let taille = s.taille_bloc();
    let mut b = vec![0u8; taille];
    if !s.lit(debut, &mut b) { return None; }
    if &b[3..11] == b"EXFAT   " { return Some("exFAT"); }
    if &b[3..11] == b"NTFS    " { return Some("NTFS"); }
    if b[510] == 0x55 && b[511] == 0xAA {
        if &b[82..90] == b"FAT32   " || (b[17] == 0 && b[18] == 0 && b[22] == 0 && b[23] == 0 && b[16] != 0 && b[36] != 0) {
            return Some("FAT32");
        }
        if &b[54..57] == b"FAT" { return Some("FAT16"); }
    }
    let bloc = 1024 / taille as u64;
    if s.lit(debut + bloc, &mut b) {
        let o = 1024 % taille;
        if b[o + 56..o + 58] == [0x53, 0xEF] { return Some("ext4"); }
    }
    None
}

fn volume<S: Support>(s: &mut S, debut: u64, blocs: u64) -> Option<Contenu> {
    if debut >= s.blocs() || blocs == 0 { return None; }
    let blocs = blocs.min(s.blocs() - debut);
    Some(match reconnait(s, debut)? {
        "FAT32" => Contenu::Fat32 { debut, blocs },
        autre => Contenu::Autre(autre),
    })
}

/// Lit la table de la cle et cherche le premier volume utilisable.
pub fn examine<S: Support>(s: &mut S) -> Contenu {
    let taille = s.taille_bloc();
    let mut mbr = vec![0u8; taille];
    if taille < 512 || !s.lit(0, &mut mbr) { return Contenu::Illisible; }
    let mut autre = None;
    if let Ok((partitions, _)) = gpt::lit_table(s) {
        if partitions.iter().any(|p| p.type_guid == gpt::TYPE_SYSTEME_BOUCHAUD || p.nom.starts_with(b"BOUCHAUD-")) {
            return Contenu::SystemeBouchaud;
        }
        // Le secours d'une table effacee ne l'emporte pas sur un MBR neuf.
        let actuelle = mbr[446 + 4] == 0xEE || mbr[510] != 0x55;
        for p in partitions.iter().filter(|_| actuelle) {
            match volume(s, p.premier, p.blocs()) {
                Some(Contenu::Autre(a)) => autre = autre.or(Some(a)),
                Some(v) => return v,
                None => {}
            }
        }
    }
    if mbr[510] == 0x55 && mbr[511] == 0xAA {
        // Un volume sans table occupe le premier secteur lui-meme.
        if let Some(v) = volume(s, 0, s.blocs()) { return v; }
        for i in 0..4 {
            let e = &mbr[446 + i * 16..462 + i * 16];
            let lit = |o: usize| u32::from_le_bytes([e[o], e[o + 1], e[o + 2], e[o + 3]]) as u64;
            if e[4] == 0 || e[4] == 0xEE || lit(8) == 0 { continue; }
            match volume(s, lit(8), lit(12)) {
                Some(Contenu::Autre(a)) => autre = autre.or(Some(a)),
                Some(v) => return v,
                None => {}
            }
        }
    }
    autre.map_or(Contenu::Vide, Contenu::Autre)
}

/// La cle porte-t-elle la partition `unique` ? `None` : table illisible, on ne
/// sait pas.
pub fn porte_la_partition<S: Support>(s: &mut S, unique: [u8; 16]) -> Option<bool> {
    let (partitions, _) = gpt::lit_table(s).ok()?;
    Some(partitions.iter().any(|p| p.unique.octets() == unique))
}

/// Etiquette d'un volume FAT : onze caracteres, sans ce que FAT interdit.
pub fn etiquette(voulue: &str) -> String {
    let s: String = voulue.trim().chars()
        .map(|c| match c {
            '\u{e0}' | '\u{e2}' | '\u{c0}' | '\u{c2}' => 'A',
            '\u{e7}' | '\u{c7}' => 'C',
            '\u{e8}' | '\u{e9}' | '\u{ea}' | '\u{eb}' | '\u{c8}' | '\u{c9}' | '\u{ca}' => 'E',
            '\u{ee}' | '\u{ef}' => 'I',
            '\u{f4}' => 'O',
            '\u{f9}' | '\u{fb}' => 'U',
            c if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') => c.to_ascii_uppercase(),
            _ => '_',
        })
        .take(11).collect();
    let s = s.trim();
    String::from(if s.is_empty() { "CLE USB" } else { s })
}

fn mbr(debut: u64, blocs: u64, signature: u32, taille: usize) -> Vec<u8> {
    let mut m = vec![0u8; taille];
    m[440..444].copy_from_slice(&signature.to_le_bytes());
    let e = &mut m[446..462];
    // Adresses CHS hors de portee : « voir l'adresse lineaire ».
    e[1..4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    e[4] = 0x0C; // FAT32, adresse lineaire
    e[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    e[8..12].copy_from_slice(&(debut as u32).to_le_bytes());
    e[12..16].copy_from_slice(&(blocs as u32).to_le_bytes());
    m[510] = 0x55;
    m[511] = 0xAA;
    m
}

/// Formate la cle entiere : une partition FAT32. Tout ce qu'elle portait
/// devient inaccessible.
///
/// La table est ecrite en DERNIER, et l'ancienne effacee en premier : une cle
/// arrachee au milieu se presente vide, jamais avec l'ancienne table devant un
/// systeme de fichiers a moitie neuf. Tout est relu avant de dire « fait ».
pub fn formate<S: Support>(s: &mut S, nom: &str, alea: u32) -> Result<(u64, u64), &'static str> {
    let (taille, total) = (s.taille_bloc(), s.blocs());
    if !matches!(taille, 512 | 1024 | 2048 | 4096) { return Err("taille de bloc non prise en charge"); }
    let debut = ALIGNEMENT / taille as u64;
    if total > u32::MAX as u64 { return Err("cl\u{e9} de plus de 2 To non prise en charge"); }
    if total < debut * 2 { return Err("cl\u{e9} trop petite"); }
    // La fin reste libre : c'est la qu'un GPT garde sa table de secours.
    let blocs = (total - debut) / debut * debut;

    let refus = "la cl\u{e9} refuse l'\u{e9}criture";
    let vide = vec![0u8; ALIGNEMENT as usize];
    if !s.ecrit(0, &vide) || !s.ecrit(total - debut, &vide) || !s.vidange() { return Err(refus); }
    fat32::formate(s, debut, blocs, &etiquette(nom), alea).map_err(|e| match e {
        fat32::Erreur::VolumeTropPetit => "cl\u{e9} trop petite pour FAT32",
        _ => refus,
    })?.termine().map_err(|_| refus)?;
    if !s.vidange() { return Err(refus); }
    let table = mbr(debut, blocs, alea, taille);
    if !s.ecrit(0, &table) || !s.vidange() { return Err(refus); }

    let mut relue = vec![0u8; taille];
    if !s.lit(0, &mut relue) || relue != table { return Err("la cl\u{e9} ne rend pas ce qui a \u{e9}t\u{e9} \u{e9}crit"); }
    match examine(s) {
        Contenu::Fat32 { debut: d, blocs: b } if d == debut => {
            let mut f = fat32::fichiers::Fichiers::ouvre(s, d, b).map_err(|_| "le volume neuf ne se relit pas")?;
            let racine = f.racine();
            match f.liste(racine) {
                Ok(l) if l.is_empty() => Ok((d, b)),
                _ => Err("le volume neuf ne se relit pas"),
            }
        }
        _ => Err("le volume neuf ne se relit pas"),
    }
}
