//! BOUCHAUD_ATLAS_POLICE_V1 -- la police d'Atelier pour les applications ring 3.
//!
//! Le bureau dessine son texte avec `fontdue` sur Selawik. Une application
//! ring 3 (Notes, Calculatrice...) n'a pas de rasteriseur TrueType : elle
//! dessinait en 5x7, et ne ressemblait pas au reste d'Atelier. Le noyau publie
//! donc, une fois, les glyphes qu'il dessine LUI-MEME -- memes couvertures,
//! memes avances, meme ligne de base --, dans des fichiers que toute
//! application projette en lecture (`userland/libs/police/atelier.h`).
//!
//! Format (petit-boutiste), un fichier par taille, `glyphes-<px>.bin` :
//!   en-tete 16 o : "BOGA", version u16 = 1, px u16, ascendante i16,
//!                  nombre u16, reserve u32
//!   entrees 20 o : point de code u32, avance i16, gauche i16, haut i16,
//!                  largeur u16, hauteur u16, reserve u16, decalage u32
//!   couvertures  : largeur x hauteur octets par glyphe, au decalage donne
//!                  (depuis le debut du fichier).
//!
//! Le meme fichier sert le gras : comme `blend_span`, l'application double
//! chaque pixel vers la droite.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

pub const REPERTOIRE: &str = "/usr/share/atelier";
pub const TAILLES: [i32; 5] = [12, 13, 14, 16, 24];
/// Le corps a chasse fixe.
const MONO: i32 = 13;

static INSTALLE: AtomicBool = AtomicBool::new(false);

/// Les points de code exportes : ASCII imprimable, Latin-1 (accents
/// francais), et quelques signes courants d'un texte francais.
fn points_de_code() -> impl Iterator<Item = char> {
    (0x20u32..=0x7e)
        .chain(0xa0..=0xff)
        .chain([0x152, 0x153, 0x2019, 0x201c, 0x201d, 0x2026, 0x20ac, 0x2013, 0x2014, 0x203a, 0x232b])
        .filter_map(char::from_u32)
}

/// La console montre aussi ce que d'autres programmes ecrivent : alphabets
/// latins, grec et cyrillique, fleches, traits, paves, symboles.
fn points_de_code_mono() -> impl Iterator<Item = char> {
    points_de_code().chain([0x100u32..=0x17f, 0x370..=0x3ff, 0x400..=0x45f, 0x2010..=0x2027, 0x2030..=0x203a, 0x2190..=0x21ff,
        0x2200..=0x22ff, 0x2500..=0x25ff, 0x2600..=0x2604, 0x2713..=0x2718, 0x2722..=0x274f, 0x276e..=0x276f].into_iter().flatten().filter_map(char::from_u32))
}

/// Serialise l'atlas d'une taille. Pur, hors des polices : rend `None` si un
/// glyphe manque (rien n'est publie a moitie).
pub fn serialise(px: i32, ascendante: i32, codes: &[char],
                 glyphe: impl Fn(char) -> Option<(usize, usize, i32, i32, i32, Vec<u8>)>) -> Option<Vec<u8>> {
    let mut entrees = Vec::with_capacity(codes.len() * 20);
    let mut couvertures = Vec::new();
    let base = 16 + codes.len() * 20;
    for &c in codes {
        let (w, h, gauche, haut, avance, cov) = glyphe(c)?;
        if cov.len() != w * h || w > u16::MAX as usize || h > u16::MAX as usize {
            return None;
        }
        let decalage = (base + couvertures.len()) as u32;
        entrees.extend_from_slice(&(c as u32).to_le_bytes());
        entrees.extend_from_slice(&(avance as i16).to_le_bytes());
        entrees.extend_from_slice(&(gauche as i16).to_le_bytes());
        entrees.extend_from_slice(&(haut as i16).to_le_bytes());
        entrees.extend_from_slice(&(w as u16).to_le_bytes());
        entrees.extend_from_slice(&(h as u16).to_le_bytes());
        entrees.extend_from_slice(&0u16.to_le_bytes());
        entrees.extend_from_slice(&decalage.to_le_bytes());
        couvertures.extend_from_slice(&cov);
    }
    let mut out = Vec::with_capacity(base + couvertures.len());
    out.extend_from_slice(b"BOGA");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(px as u16).to_le_bytes());
    out.extend_from_slice(&(ascendante as i16).to_le_bytes());
    out.extend_from_slice(&(codes.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&entrees);
    out.extend_from_slice(&couvertures);
    Some(out)
}

/// Publie les atlas, une fois. Appele avant de lancer une application ring 3
/// du bureau : la rasterisation (quelques centaines de glyphes) ne coute qu'a
/// ceux qui en ont besoin.
pub fn installe() {
    if INSTALLE.swap(true, Ordering::AcqRel) {
        return;
    }
    let dossier = crate::kernel::sysroot::mkdir_public(REPERTOIRE);
    if dossier == 0 {
        return;
    }
    let mut publies = 0;
    let codes: Vec<char> = points_de_code().collect();
    for px in TAILLES {
        let Some(asc) = crate::gui::font::ascendante(px) else { break };
        let octets = serialise(px, asc, &codes, |c| {
            crate::gui::font::glyphe_exporte(c, px)
                .map(|(w, h, l, t, a, cov)| (w, h, l, t, a, cov.to_vec()))
        });
        if let Some(octets) = octets {
            crate::kernel::sysroot::ecrit_binaire_public(
                dossier, &alloc::format!("glyphes-{}.bin", px), &octets, 0o444);
            publies += 1;
        }
    }
    // Ce que la police a chasse fixe n'a pas n'est pas publie : l'application le
    // remplace par un point median.
    let mut mono: Vec<char> = points_de_code_mono().filter(|&c| crate::gui::font::glyphe_mono(c, 12).is_some()).collect();
    mono.sort_unstable();
    mono.dedup();
    if let Some(octets) = crate::gui::font::ascendante_mono(MONO).and_then(|asc| serialise(MONO, asc, &mono, |c| crate::gui::font::glyphe_mono(c, MONO))) {
        crate::kernel::sysroot::ecrit_binaire_public(dossier, &alloc::format!("mono-{}.bin", MONO), &octets, 0o444);
        publies += 1;
    }
    crate::serial_println!("BOUCHAUD_ATLAS_POLICE tailles={} repertoire={} mono={}", publies, REPERTOIRE, mono.len());
}
