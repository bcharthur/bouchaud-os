//! « HID over I2C », version 1.0.

use alloc::{vec, vec::Vec};
use crate::maitre::{Maitre, Panne, Registres};

/// Ce que le pave dit de lui : ou lire, ou ordonner.
#[derive(Clone, Copy, Debug)]
struct Fiche { description: u16, taille: u16, entree: u16, ordre: u16, donnee: u16 }

pub struct Appareil<R> { bus: Maitre<R>, fiche: Fiche, tampon: Vec<u8> }

const DESCRIPTION_MAX: u16 = 4096;

fn mot(o: &[u8], i: usize) -> u16 { u16::from_le_bytes([o[i], o[i + 1]]) }

impl<R: Registres> Appareil<R> {
    /// `registre` : celui de la fiche, que donne la table du fabricant.
    /// `dort` : des millisecondes. Rend aussi la description des rapports.
    pub fn ouvre(mut bus: Maitre<R>, registre: u16, dort: &mut dyn FnMut(u32)) -> Result<(Self, Vec<u8>), Panne> {
        let mut o = [0u8; 30];
        bus.echange(&registre.to_le_bytes(), &mut o)?;
        let f = Fiche { description: mot(&o, 6), taille: mot(&o, 4), entree: mot(&o, 10), ordre: mot(&o, 16), donnee: mot(&o, 18) };
        if mot(&o, 0) != 30 || mot(&o, 2) != 0x0100 || !(1..=DESCRIPTION_MAX).contains(&f.taille) || !(3..=1024).contains(&f.entree) {
            return Err(Panne::Inconnu);
        }
        let mut a = Appareil { bus, fiche: f, tampon: vec![0; f.entree as usize] };
        // Allumer, puis remettre a zero : il repond par un rapport vide.
        a.ordonne(&[0x00, 0x08])?;
        dort(60);
        a.ordonne(&[0x00, 0x01])?;
        for _ in 0..20 {
            dort(20);
            if a.bus.echange(&[], &mut a.tampon).is_ok() && mot(&a.tampon, 0) == 0 { break; }
        }
        let mut description = vec![0; f.taille as usize];
        a.bus.echange(&f.description.to_le_bytes(), &mut description)?;
        Ok((a, description))
    }

    fn ordonne(&mut self, suite: &[u8]) -> Result<(), Panne> {
        let mut o = self.fiche.ordre.to_le_bytes().to_vec();
        o.extend(suite);
        self.bus.echange(&o, &mut [])
    }

    /// Regle un rapport de fonction.
    pub fn regle(&mut self, id: u8, valeur: &[u8]) -> Result<(), Panne> {
        let mut o = if id < 15 { vec![0x30 | id, 0x03] } else { vec![0x3F, 0x03, id] };
        o.extend(self.fiche.donnee.to_le_bytes());
        o.extend((valeur.len() as u16 + 3).to_le_bytes());
        o.push(id);
        o.extend(valeur);
        self.ordonne(&o)
    }

    /// Le rapport du moment ; `None` s'il n'a rien a dire.
    pub fn rapport(&mut self) -> Result<Option<&[u8]>, Panne> {
        self.bus.echange(&[], &mut self.tampon)?;
        let n = mot(&self.tampon, 0) as usize;
        Ok(if (3..=self.tampon.len()).contains(&n) { Some(&self.tampon[2..n]) } else { None })
    }
}
