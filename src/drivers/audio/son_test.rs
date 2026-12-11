//! BOUCHAUD_SON_TEST_V1 : le bouton « Tester le son » du centre de controle.
//! Trois notes montantes (0,6 s), par le meme chemin que `/dev/dsp`, sans
//! bloquer le bureau : tout tient dans l'anneau du pilote en une ecriture.

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::drivers::ac97;

static EN_COURS: AtomicBool = AtomicBool::new(false);

/// 200 ms par note a 48 kHz.
const TRAMES_PAR_NOTE: usize = 9600;
const NOTES: [u64; 3] = [523, 659, 784];

pub fn joue() {
    if !ac97::pret() && !ac97::init() {
        crate::serial_println!("BOUCHAUD_SON_TEST aucune carte son");
        return;
    }
    ac97::configure(Some(48000), Some(2), Some(16));
    let mut pcm = alloc::vec::Vec::with_capacity(NOTES.len() * TRAMES_PAR_NOTE * 4);
    for hz in NOTES {
        for i in 0..TRAMES_PAR_NOTE {
            // Sinus par parabole, avec un fondu de 5 ms a chaque bout.
            let phase = ((i as u64 * hz * 65536 / 48000) & 0xFFFF) as i64;
            let (x, signe) = if phase < 32768 { (phase, 1) } else { (phase - 32768, -1) };
            let v = signe * (4 * x * (32768 - x) / 32768);
            let fondu = i.min(TRAMES_PAR_NOTE - i).min(240) as i64;
            let echantillon = (v * fondu / 240 / 3) as i16;
            pcm.extend_from_slice(&echantillon.to_le_bytes());
            pcm.extend_from_slice(&echantillon.to_le_bytes());
        }
    }
    let ecrits = ac97::ecrit(&pcm);
    EN_COURS.store(ecrits > 0, Relaxed);
    crate::serial_println!("BOUCHAUD_SON_TEST octets={} sur={} volume={} sourdine={}",
        ecrits, pcm.len(), ac97::volume(), ac97::muet() as u8);
}

/// Appele a chaque tour du bureau : releve ce qui a ete joue, pour que
/// l'anneau cyclique s'arrete au lieu de repeter les notes.
pub fn pompe() {
    if EN_COURS.load(Relaxed) && ac97::vide() {
        EN_COURS.store(false, Relaxed);
        crate::serial_println!("BOUCHAUD_SON_TEST_FIN joue");
    }
}
