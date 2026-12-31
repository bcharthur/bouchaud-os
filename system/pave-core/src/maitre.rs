//! Le controleur I2C DesignWare, en scrutation.

pub trait Registres {
    fn lit(&mut self, r: u32) -> u32;
    fn ecrit(&mut self, r: u32, v: u32);
    /// Patiente avant le `n`-ieme regard sans progres ; faux quand il faut renoncer.
    fn patiente(&mut self, n: u32) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panne {
    /// Pas de controleur a cette adresse.
    Inconnu,
    /// Personne ne repond sur le bus.
    Muet,
    Delai,
}

const CON: u32 = 0x00;
const TAR: u32 = 0x04;
const DONNEE: u32 = 0x10;
const MASQUE: u32 = 0x30;
const BRUT: u32 = 0x34;
const EFFACE: u32 = 0x40;
const EFFACE_ABANDON: u32 = 0x54;
const ACTIF: u32 = 0x6C;
const ETAT: u32 = 0x70;
const TENUE: u32 = 0x7C;
const ACTIF_ETAT: u32 = 0x9C;
const PROFONDEURS: u32 = 0xF4;
const GENRE: u32 = 0xFC;

const LIRE: u32 = 1 << 8;
const FIN: u32 = 1 << 9;
const REPRISE: u32 = 1 << 10;

/// Durees d'horloge que dit la table du fabricant (`FMCN`) : haut, bas, tenue.
pub type Cadence = (u32, u32, u32);

pub struct Maitre<R> { pub registres: R, adresse: u16, rapide: bool, avance: usize }

impl<R: Registres> Maitre<R> {
    pub fn ouvre(mut registres: R, adresse: u16, vitesse: u32, cadence: Option<Cadence>) -> Result<Self, Panne> {
        if registres.lit(GENRE) != 0x4457_0140 { return Err(Panne::Inconnu); }
        let rapide = vitesse >= 400_000;
        let (haut, bas) = if rapide { (0x1C, 0x20) } else { (0x14, 0x18) };
        // Autant de lectures en vol que la file d'arrivee en garde.
        let p = registres.lit(PROFONDEURS);
        let avance = ((p >> 8 & 0xFF).min(p >> 16 & 0xFF) as usize + 1).clamp(2, 64);
        let mut m = Maitre { registres, adresse, rapide, avance: if p == 0 { 16 } else { avance } };
        m.arrete()?;
        let r = &mut m.registres;
        match cadence {
            Some((h, b, tenue)) => { r.ecrit(haut, h); r.ecrit(bas, b); if tenue != 0 { r.ecrit(TENUE, tenue); } }
            // Rien de regle : la bonne vitesse pour l'horloge la plus rapide, moins ailleurs.
            None if r.lit(haut) == 0 || r.lit(bas) == 0 => { let (h, b) = if rapide { (130, 280) } else { (900, 1000) }; r.ecrit(haut, h); r.ecrit(bas, b); }
            None => {}
        }
        Ok(m)
    }

    fn jusqu_a(&mut self, r: u32, bits: u32, leves: bool) -> Result<(), Panne> {
        let mut n = 0;
        while (self.registres.lit(r) & bits != 0) != leves {
            if !self.registres.patiente(n) { return Err(Panne::Delai); }
            n += 1;
        }
        Ok(())
    }

    fn arrete(&mut self) -> Result<(), Panne> {
        self.registres.ecrit(ACTIF, 0);
        self.jusqu_a(ACTIF_ETAT, 1, false)
    }

    /// Ecrit `envoi`, puis lit `recu`, dans un seul echange.
    pub fn echange(&mut self, envoi: &[u8], recu: &mut [u8]) -> Result<(), Panne> {
        let total = envoi.len() + recu.len();
        if total == 0 { return Ok(()); }
        self.arrete()?;
        let r = &mut self.registres;
        // Maitre seul, reprise permise.
        r.ecrit(CON, 1 | if self.rapide { 2 } else { 1 } << 1 | 1 << 5 | 1 << 6);
        r.ecrit(TAR, self.adresse as u32);
        r.ecrit(MASQUE, 0);
        r.ecrit(ACTIF, 1);
        r.lit(EFFACE);
        let fait = self.deroule(envoi, recu, total).and_then(|_| self.jusqu_a(ETAT, 1 << 5, false));
        let fin = self.arrete();
        fait.and(fin)
    }

    fn deroule(&mut self, envoi: &[u8], recu: &mut [u8], total: usize) -> Result<(), Panne> {
        let (mut mis, mut lus, mut n) = (0, 0, 0);
        while mis < total || lus < recu.len() {
            let r = &mut self.registres;
            if r.lit(BRUT) & 1 << 6 != 0 { r.lit(EFFACE_ABANDON); return Err(Panne::Muet); }
            let avant = (mis, lus);
            while lus < recu.len() && r.lit(ETAT) & 1 << 3 != 0 { recu[lus] = r.lit(DONNEE) as u8; lus += 1; }
            while mis < total && mis.saturating_sub(envoi.len()) < lus + self.avance && r.lit(ETAT) & 1 << 1 != 0 {
                let fin = if mis + 1 == total { FIN } else { 0 };
                r.ecrit(DONNEE, fin | match envoi.get(mis) {
                    Some(&o) => o as u32,
                    None => LIRE | if mis == envoi.len() && mis > 0 { REPRISE } else { 0 },
                });
                mis += 1;
            }
            if (mis, lus) == avant {
                if !r.patiente(n) { return Err(Panne::Delai); }
                n += 1;
            } else { n = 0; }
        }
        // Un refus arrive apres le dernier octet ecrit.
        self.jusqu_a(ETAT, 1 << 2, true)?;
        if self.registres.lit(BRUT) & 1 << 6 != 0 { self.registres.lit(EFFACE_ABANDON); return Err(Panne::Muet); }
        Ok(())
    }
}
