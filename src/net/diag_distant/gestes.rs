//! Des gestes de souris humains (BOUCHAUD_LAB_GESTES_V1). PUR.
//!
//! ENTREE : des etapes « jusqu'a (x, y) en tant de millisecondes ».
//! SORTIE : a chaque appel, la position ou la main se trouve.
//!
//! Une main accelere, freine et arrondit sa course : profil a secousse minimale
//! (`10 s^3 - 15 s^4 + 6 s^5`), et un arc en travers du trajet.

#[derive(Clone, Copy, Debug)]
pub struct Geste { pub x: i32, pub y: i32, pub ms: u32, pub boutons: u8, pub molette: i8, pub courbe: i32 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rapport { pub x: i32, pub y: i32, pub boutons: u8, pub molette: i8 }

const MAX: usize = 128;

pub struct File { etapes: [Geste; MAX], debut: usize, n: usize, depart: Option<(i32, i32)>, ecoule_us: u32 }

impl File {
    pub const fn neuve() -> Self {
        File { etapes: [Geste { x: 0, y: 0, ms: 0, boutons: 0, molette: 0, courbe: 0 }; MAX], debut: 0, n: 0, depart: None, ecoule_us: 0 }
    }
    pub fn ajoute(&mut self, g: Geste) -> bool {
        if self.n == MAX { return false; }
        self.etapes[(self.debut + self.n) % MAX] = g;
        self.n += 1;
        true
    }
    pub fn vide(&mut self) { (self.n, self.depart, self.ecoule_us) = (0, None, 0); }

    /// Ce qui reste a jouer.
    pub fn attente_ms(&self) -> u32 {
        (0..self.n).map(|i| self.etapes[(self.debut + i) % MAX].ms.max(1)).sum::<u32>().saturating_sub(self.ecoule_us / 1000)
    }

    /// La main, `pas_us` apres le rapport precedent. `ici` : le pointeur, d'ou
    /// part une etape neuve. `None` : rien a jouer.
    pub fn rapport(&mut self, pas_us: u32, ici: (i32, i32)) -> Option<Rapport> {
        if self.n == 0 { return None; }
        let g = self.etapes[self.debut];
        let (x0, y0) = match self.depart {
            Some(d) => { self.ecoule_us += pas_us; d }
            None => { self.depart = Some(ici); self.ecoule_us = 0; ici }
        };
        let duree = g.ms as u64 * 1000;
        if self.ecoule_us as u64 >= duree {
            self.debut = (self.debut + 1) % MAX;
            self.n -= 1;
            // Le retard de reveil est rendu a l'etape suivante : le geste
            // entier garde sa duree.
            self.ecoule_us -= duree as u32;
            self.depart = (self.n != 0).then_some((g.x, g.y));
            return Some(Rapport { x: g.x, y: g.y, boutons: g.boutons, molette: g.molette });
        }
        let s = (self.ecoule_us as u64 * 65536 / duree) as i64;
        let (s2, s3) = (s * s >> 16, (s * s >> 16) * s >> 16);
        let p = 10 * s3 - 15 * (s3 * s >> 16) + 6 * (s3 * s2 >> 16);
        // Fleche nulle aux deux bouts, `courbe / 256` du trajet au milieu.
        let f = 4 * (p * (65536 - p) >> 16) * g.courbe as i64 >> 8;
        let (dx, dy) = ((g.x - x0) as i64, (g.y - y0) as i64);
        Some(Rapport { x: x0 + ((dx * p - dy * f) >> 16) as i32, y: y0 + ((dy * p + dx * f) >> 16) as i32, boutons: g.boutons, molette: 0 })
    }
}
