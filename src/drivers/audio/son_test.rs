//! BOUCHAUD_SON_TEST_V1 : le bouton « Tester le son » du centre de controle.
//! Trois notes montantes (0,6 s), par le meme chemin que `/dev/dsp`, sans
//! bloquer le bureau : tout tient dans l'anneau du pilote en une ecriture.
//!
//! BOUCHAUD_HDMI_ESSAI_V1 : le premier clic ouvre aussi le son par l'ecran
//! (HDMI). L'image peut ne pas suivre : sans un second clic pour confirmer,
//! l'ancien reglage revient tout seul.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::drivers::{ac97, dcn_audio};

static EN_COURS: AtomicBool = AtomicBool::new(false);
/// Echeance de l'essai HDMI (horloge monotone, ns) ; 0 : aucun essai.
static ESSAI_FIN: AtomicU64 = AtomicU64::new(0);
const DUREE_ESSAI_NS: u64 = 30_000_000_000;

pub fn libelle() -> &'static str {
    if ESSAI_FIN.load(Relaxed) != 0 {
        "Image OK ? Cliquer pour garder"
    } else {
        "\u{266a}  Tester le son"
    }
}

pub fn clic() {
    if ESSAI_FIN.swap(0, Relaxed) != 0 {
        crate::serial_println!("BOUCHAUD_HDMI_CONFIRME");
    } else {
        match dcn_audio::active() {
            Ok(true) => {
                // L'ecran met un instant a annoncer sa voie audio au codec.
                let fin = crate::kernel::timer::monotonic_ns() + 200_000_000;
                while crate::kernel::timer::monotonic_ns() < fin {
                    core::hint::spin_loop();
                }
                ESSAI_FIN.store(crate::kernel::timer::monotonic_ns() + DUREE_ESSAI_NS, Relaxed);
            }
            Ok(false) => {}
            Err(raison) => crate::serial_println!("BOUCHAUD_HDMI_INDISPONIBLE {}", raison),
        }
    }
    // La sortie est rechoisie a CHAQUE essai : un casque branche depuis le
    // demarrage passe devant l'ecran (`hda_choix`).
    ac97::reinit();
    joue();
}

/// 200 ms par note a 48 kHz.
const TRAMES_PAR_NOTE: usize = 9600;
const NOTES: [u64; 3] = [523, 659, 784];

fn joue() {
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
/// l'anneau cyclique s'arrete au lieu de repeter les notes. Rend vrai quand
/// le libelle du bouton a change.
pub fn pompe() -> bool {
    if EN_COURS.load(Relaxed) && ac97::vide() {
        EN_COURS.store(false, Relaxed);
        crate::serial_println!("BOUCHAUD_SON_TEST_FIN joue");
    }
    let fin = ESSAI_FIN.load(Relaxed);
    if fin != 0 && crate::kernel::timer::monotonic_ns() >= fin {
        ESSAI_FIN.store(0, Relaxed);
        crate::serial_println!("BOUCHAUD_HDMI_NON_CONFIRME");
        dcn_audio::retablit();
        ac97::reinit();
        return true;
    }
    false
}
