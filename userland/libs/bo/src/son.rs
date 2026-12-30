//! Le son : des notes, ou ce qu'un fichier WAV contient. Plusieurs applications
//! jouent a la fois ; le volume reste a la personne.

use crate::abi::numbers as nr;
use crate::capacite::{appel, Capability, Error, Result};
use std::time::{Duration, Instant};

/// Trames par seconde.
pub const FREQUENCE: u32 = 48_000;

/// Une sortie. La lacher coupe ce qui reste a jouer : [`Son::termine`] l'attend.
pub struct Son { capacite: Capability }

impl Son {
    /// [`Error::Introuvable`] : pas de carte son. [`Error::Invalide`] : ce systeme
    /// est plus ancien que l'API 1.16.
    pub fn ouvre() -> Result<Son> { Capability::obtient_nombre(6, 0).map(|capacite| Son { capacite }) }

    /// Joue, a la suite : gauche, droite, gauche... a [`FREQUENCE`]. Rend la main
    /// quand il reste moins d'une demi-seconde en attente.
    pub fn joue(&self, mut pcm: &[i16]) -> Result<()> {
        while pcm.len() >= 2 {
            // SAFETY : la tranche porte `len / 2` trames de quatre octets.
            let n = unsafe { appel(nr::SON_JOUE, [self.capacite.id(), pcm.as_ptr() as u64, pcm.len() as u64 / 2, 2_000_000_000, 0, 0]) }? as usize;
            pcm = &pcm[n * 2..];
        }
        Ok(())
    }

    /// Une note qui s'eteint doucement. `force` : 0 a 1.
    pub fn note(&self, hertz: f32, duree: Duration, force: f32) -> Result<()> { self.joue(&note(hertz, duree, force)) }

    /// Ce que la personne n'a pas encore entendu.
    pub fn reste(&self) -> Result<Duration> {
        // SAFETY : aucun pointeur.
        unsafe { appel(nr::SON_RESTE, [self.capacite.id(), 0, 0, 0, 0, 0]) }.map(|n| Duration::from_secs_f64(n as f64 / FREQUENCE as f64))
    }

    /// Attend que tout soit entendu.
    pub fn termine(self) -> Result<()> {
        let fin = Instant::now() + Duration::from_secs(3);
        loop {
            let reste = self.reste()?;
            if reste.is_zero() { return Ok(()); }
            if Instant::now() > fin { return Err(Error::Delai); }
            std::thread::sleep(reste.min(Duration::from_millis(50)));
        }
    }
}

/// Une note, prete a jouer : elle monte sans claquer et s'eteint.
pub fn note(hertz: f32, duree: Duration, force: f32) -> Vec<i16> {
    let n = (duree.as_secs_f32() * FREQUENCE as f32) as usize;
    let (monte, eteint) = ((FREQUENCE as usize / 200).min(n / 2).max(1), (FREQUENCE as usize / 12).min(n / 2).max(1));
    (0..n).flat_map(|i| {
        let enveloppe = (i as f32 / monte as f32).min((n - i) as f32 / eteint as f32).min(1.0);
        // La phase se borne a chaque tour : une longue note reste juste.
        let tour = (i as f64 * hertz as f64 / FREQUENCE as f64).fract() as f32;
        let v = ((tour * std::f32::consts::TAU).sin() * enveloppe * force.clamp(0.0, 1.0) * i16::MAX as f32) as i16;
        [v, v]
    }).collect()
}

/// Un fichier WAV (PCM 8 ou 16 bits, une ou deux voies), pret pour [`Son::joue`].
/// Rien de ce qu'il annonce n'est cru sans verifier.
pub fn wav(o: &[u8]) -> Result<Vec<i16>> {
    let mot = |i: usize| o.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let demi = |i: usize| o.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    if o.get(..4) != Some(b"RIFF") || o.get(8..12) != Some(b"WAVE") { return Err(Error::Invalide); }
    let (mut format, mut ou) = (None, 12);
    loop {
        let (genre, taille) = (o.get(ou..ou + 4).ok_or(Error::Invalide)?, mot(ou + 4).ok_or(Error::Invalide)? as usize);
        let debut = ou + 8;
        if genre == b"fmt " {
            format = Some((demi(debut).ok_or(Error::Invalide)?, demi(debut + 2).ok_or(Error::Invalide)?,
                mot(debut + 4).ok_or(Error::Invalide)?, demi(debut + 14).ok_or(Error::Invalide)?));
        }
        if genre == b"data" {
            let Some((1, voies @ (1 | 2), hertz @ 4_000..=192_000, bits @ (8 | 16))) = format else { return Err(Error::Invalide) };
            let corps = &o[debut..debut.saturating_add(taille).min(o.len())];
            return Ok(convertit(corps, voies as usize, hertz, bits as usize / 8));
        }
        ou = debut.checked_add(taille).and_then(|n| n.checked_add(taille & 1)).ok_or(Error::Invalide)?;
    }
}

fn convertit(corps: &[u8], voies: usize, hertz: u32, octets: usize) -> Vec<i16> {
    let trames = corps.len() / (voies * octets);
    let lit = |t: usize, v: usize| {
        let i = (t.min(trames - 1) * voies + v.min(voies - 1)) * octets;
        if octets == 1 { (corps[i] as i32 - 128) << 8 } else { i16::from_le_bytes([corps[i], corps[i + 1]]) as i32 }
    };
    let n = trames as u64 * FREQUENCE as u64 / hertz as u64;
    (0..n).flat_map(|i| {
        let ou = i * hertz as u64;
        let (t, part) = ((ou / FREQUENCE as u64) as usize, (ou % FREQUENCE as u64) as i64);
        let entre = |v| { let (a, b) = (lit(t, v) as i64, lit(t + 1, v) as i64); (a + (b - a) * part / FREQUENCE as i64) as i16 };
        [entre(0), entre(1)]
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fichier(voies: u16, hertz: u32, bits: u16, corps: &[u8]) -> Vec<u8> {
        let mut o = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0\x01\0".to_vec();
        for b in [&voies.to_le_bytes()[..], &hertz.to_le_bytes(), &[0; 6], &bits.to_le_bytes(), b"data", &(corps.len() as u32).to_le_bytes(), corps] { o.extend_from_slice(b); }
        o
    }

    #[test]
    fn un_wav_devient_ce_que_la_carte_joue() {
        assert_eq!(wav(&fichier(2, 48_000, 16, &[1, 0, 2, 0, 3, 0, 4, 0])).unwrap(), [1, 2, 3, 4]);
        assert_eq!(wav(&fichier(1, 48_000, 16, &[1, 0, 2, 0])).unwrap(), [1, 1, 2, 2]);
        assert_eq!(wav(&fichier(1, 24_000, 8, &[128, 129])).unwrap(), [0, 0, 128, 128, 256, 256, 256, 256]);
        assert_eq!(wav(&fichier(1, 44_100, 16, &[0; 88_200])).unwrap().len(), 96_000);
        assert!(wav(&fichier(2, 48_000, 16, &[])).unwrap().is_empty());
    }

    #[test]
    fn un_wav_menteur_est_refuse_sans_tomber() {
        let bon = fichier(2, 48_000, 16, &[0; 64]);
        for n in 0..bon.len() { let _ = wav(&bon[..n]); }
        for i in 0..bon.len() { for v in [0, 1, 0x7f, 0xff] { let mut f = bon.clone(); f[i] = v; let _ = wav(&f); } }
        for (v, h, b) in [(3, 48_000, 16), (0, 48_000, 16), (1, 0, 16), (1, 48_000, 24)] { assert!(wav(&fichier(v, h, b, &[0; 8])).is_err()); }
        assert!(wav(b"").is_err() && wav(&[0; 100]).is_err());
    }

    #[test]
    fn une_note_ne_claque_pas_et_reste_juste() {
        let n = note(1000.0, Duration::from_secs(1), 0.5);
        assert_eq!((n.len(), n[0]), (96_000, 0));
        assert!(n[95_998].abs() < 200 && n.iter().all(|v| v.abs() <= 16_384));
        let passages = n.chunks(2).zip(n.chunks(2).skip(1)).filter(|(a, b)| a[0] < 0 && b[0] >= 0).count();
        assert!((998..=1001).contains(&passages), "{passages}");
        assert!(note(440.0, Duration::ZERO, 1.0).is_empty());
    }
}
