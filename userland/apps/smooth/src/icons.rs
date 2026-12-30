//! Les images que les vues demandent par une clé : une application, un fichier, ou l'un de ces préfixes.
use smooth_platform::image::{self, Pixels};

pub const FACE: &str = "face:";
pub const BIG: &str = "big:";

/// Les icônes d'applications : `<dossier>/<id>.png`.
const DOSSIERS: [&str; 2] = ["/usr/share/smooth/icones", "/usr/share/icons"];

/// L'icône qu'une application native porte dans une note de son exécutable (`bo::application!`).
fn native(chemin: &str) -> Option<Pixels> {
    use crate::natif::{note, ICONE_COTE, ICONE_OCTETS, NOTES_MAX, NOTE_ICONE};
    use std::os::unix::fs::FileExt;
    let f = std::fs::File::open(chemin).ok()?;
    let lit = |ou: u64, n: usize| {
        let mut o = vec![0u8; n];
        f.read_exact_at(&mut o, ou).ok().map(|_| o)
    };
    let mot = |o: &[u8], i: usize| u64::from_le_bytes(o[i..i + 8].try_into().unwrap());
    // En-tête ELF64, puis ses segments : 56 octets chacun, les notes sont de genre 4.
    let tete = lit(0, 64).filter(|t| t.starts_with(b"\x7fELF\x02\x01"))?;
    let (segments, n) = (mot(&tete, 32), u16::from_le_bytes([tete[56], tete[57]]).min(64));
    let icone = (0..n as u64).find_map(|i| {
        let s = lit(segments.checked_add(i * 56)?, 56)?;
        let taille = usize::try_from(mot(&s, 32)).ok().filter(|&t| s[..4] == [4, 0, 0, 0] && t <= NOTES_MAX)?;
        note(&lit(mot(&s, 8), taille)?, NOTE_ICONE).filter(|i| i.len() == ICONE_OCTETS).map(<[u8]>::to_vec)
    })?;
    let m = |v: u8, a: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
    let bgra = icone.chunks_exact(4).flat_map(|p| [m(p[2], p[3]), m(p[1], p[3]), m(p[0], p[3]), p[3]]).collect();
    Some(Pixels { w: ICONE_COTE as u32, h: ICONE_COTE as u32, bgra })
}

pub fn load(key: &str, _window: Option<isize>) -> Option<Pixels> {
    if key.is_empty() || key.starts_with("tray:") {
        return None;
    }
    // `nom#fenetre` : deux fenetres de la même application ont la même image.
    let key = key.split('#').next()?;
    let chemin = key.strip_prefix(FACE).or(key.strip_prefix(BIG)).unwrap_or(key);
    if chemin.is_empty() {
        return None;
    }
    if chemin.ends_with(".bo") {
        return native(chemin);
    }
    if chemin.starts_with('/') {
        return image::load(chemin, 720).ok();
    }
    if chemin.contains(['/', '\\']) {
        return None;
    }
    let autre = std::env::var("SMOOTH_ICONES").unwrap_or_default();
    let ouvre = |d: &str| image::load(&format!("{d}/{chemin}.png"), 256).ok();
    ouvre(&autre).or_else(|| DOSSIERS.into_iter().find_map(ouvre))
}
