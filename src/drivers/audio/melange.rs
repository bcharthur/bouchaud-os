//! BOUCHAUD_SON_NATIF_V1 : plusieurs applications jouent a la fois.
//!
//! La carte n'a qu'un anneau. Chaque application native a une VOIX, une file de
//! trames a 48 kHz ; le pilote les ajoute a ce qu'il ecrit, que ce soit le son
//! d'un programme par `/dev/dsp` ou, sans lui, du silence. Une voix fermee se tait
//! aussitot. Rien n'attend ici, et tout est borne.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

pub const FREQUENCE: usize = 48_000;
/// Une demi-seconde par voix : au-dela, qui joue attend.
pub const FILE_MAX: usize = FREQUENCE / 2;
pub const VOIX_MAX: usize = 16;

struct Voix {
    id: u64,
    file: VecDeque<(i16, i16)>,
    /// Rang de sa derniere trame ecrite vers la carte.
    derniere: u64,
}

pub struct Melange { voix: Vec<Voix>, suivant: u64, ecrites: u64 }

impl Melange {
    pub const fn neuf() -> Melange { Melange { voix: Vec::new(), suivant: 1, ecrites: 0 } }

    pub fn ouvre(&mut self) -> Option<u64> {
        if self.voix.len() >= VOIX_MAX { return None; }
        let id = self.suivant;
        self.suivant += 1;
        self.voix.push(Voix { id, file: VecDeque::new(), derniere: 0 });
        Some(id)
    }

    pub fn ferme(&mut self, id: u64) { self.voix.retain(|v| v.id != id); }

    /// Trames de la voix la plus remplie : de quoi ecrire sans rien couper.
    pub fn attendent(&self) -> usize { self.voix.iter().map(|v| v.file.len()).max().unwrap_or(0) }

    /// `pcm` : gauche, droite, gauche... Rend les trames prises ; `None` : pas de
    /// place encore.
    pub fn pousse(&mut self, id: u64, pcm: &[i16]) -> Option<usize> {
        let v = self.voix.iter_mut().find(|v| v.id == id)?;
        let n = (pcm.len() / 2).min(FILE_MAX - v.file.len());
        if n == 0 { return None; }
        v.file.extend(pcm[..n * 2].chunks_exact(2).map(|t| (t[0], t[1])));
        Some(n)
    }

    /// Trames de cette voix qu'on n'a pas encore entendues ; `en_vol` : celles que
    /// la carte n'a pas encore jouees, toutes voix confondues.
    pub fn reste(&self, id: u64, en_vol: usize) -> usize {
        self.voix.iter().find(|v| v.id == id).map_or(0, |v| {
            let jouees = self.ecrites.saturating_sub(en_vol as u64);
            v.file.len() + v.derniere.saturating_sub(jouees) as usize
        })
    }

    /// La trame que la carte jouera : celle du programme, plus une de chaque voix.
    pub fn mele(&mut self, gauche: i16, droite: i16) -> (i16, i16) {
        self.ecrites += 1;
        let (mut g, mut d) = (gauche as i32, droite as i32);
        for v in &mut self.voix {
            let Some((a, b)) = v.file.pop_front() else { continue };
            v.derniere = self.ecrites;
            g += a as i32;
            d += b as i32;
        }
        let borne = |x: i32| x.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        (borne(g), borne(d))
    }
}
