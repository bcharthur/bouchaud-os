//! Des doigts au pointeur. Un doigt deplace ; deux font defiler, et le contenu
//! suit les doigts ; toucher clique, toucher a deux ouvre le menu.

use alloc::vec::Vec;
use crate::rapport::{Contact, Trame};

/// Ce que ferait une souris.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Geste {
    pub dx: i32,
    pub dy: i32,
    pub roue: i32,
    /// Boutons tenus : 1 gauche, 2 droit.
    pub boutons: u8,
    /// Boutons a presser puis relacher aussitot.
    pub touche: u8,
}

pub struct Gestes {
    par_cm: (i32, i32),
    avant: Vec<Contact>,
    temps: Option<u32>,
    /// Ce qui ne fait pas encore un pixel (1/256), ni un cran.
    reste: (i32, i32, i32),
    debut_ms: u64,
    /// Chemin parcouru depuis la pose, en dixiemes de millimetre.
    chemin: i32,
    doigts_max: usize,
    boutons: u8,
    clique: bool,
}

/// Pixels par centimetre, au pas lent.
const VITESSE: i32 = 130;
/// Un cran de molette tous les quatre millimetres.
const CRAN: i32 = 4;
const TOUCHE_MS: u64 = 200;
/// Un doigt qui touche glisse toujours un peu : un millimetre et demi.
const TOUCHE_CHEMIN: i32 = 15;

/// Un pas du doigt, en 1/256 de dixieme de millimetre, rendu en 1/256 de pixel.
fn loin(pas: i32, vite: i32) -> i32 { (pas.clamp(-1 << 20, 1 << 20) as i64 * VITESSE as i64 * vite as i64 / 10_000) as i32 }

impl Gestes {
    pub fn neufs(par_cm: (i32, i32)) -> Self {
        Gestes { par_cm: (par_cm.0.max(1), par_cm.1.max(1)), avant: Vec::new(), temps: None, reste: (0, 0, 0), debut_ms: 0, chemin: 0, doigts_max: 0, boutons: 0, clique: false }
    }

    pub fn actif(&self) -> bool { !self.avant.is_empty() || self.boutons != 0 }

    /// Le pave se tait depuis longtemps : plus aucun doigt, plus aucun bouton.
    pub fn oublie(&mut self) -> Option<Geste> {
        let tenait = self.boutons != 0;
        *self = Gestes::neufs(self.par_cm);
        tenait.then(Geste::default)
    }

    pub fn avance(&mut self, t: &Trame, maintenant_ms: u64) -> Option<Geste> {
        // Relu deux fois : le meme rapport n'est pas un nouveau geste.
        if self.temps == Some(t.temps) && t.contacts == self.avant && t.bouton == (self.boutons != 0) { return None; }
        self.temps = Some(t.temps);
        let mut g = Geste::default();
        let n = t.contacts.len();
        if self.avant.is_empty() && n > 0 { (self.debut_ms, self.chemin, self.doigts_max, self.clique) = (maintenant_ms, 0, 0, false); }
        self.doigts_max = self.doigts_max.max(n);

        if t.bouton && self.boutons == 0 { self.boutons = if n >= 2 { 2 } else { 1 }; self.clique = true; }
        if !t.bouton { self.boutons = 0; }
        g.boutons = self.boutons;

        // Un doigt de plus ou de moins : on repart des nouvelles places.
        let memes = n == self.avant.len() && t.contacts.iter().all(|c| self.avant.iter().any(|a| a.numero == c.numero));
        if memes && n > 0 {
            let pas = |c: &Contact| {
                let a = self.avant.iter().find(|a| a.numero == c.numero).unwrap_or(c);
                // En dixiemes de millimetre, a 1/256 pres.
                (c.x.saturating_sub(a.x).saturating_mul(100 * 256) / self.par_cm.0, c.y.saturating_sub(a.y).saturating_mul(100 * 256) / self.par_cm.1)
            };
            let long = |p: &(i32, i32)| p.0.saturating_abs().saturating_add(p.1.saturating_abs());
            // Bouton tenu d'un doigt, l'autre glisse : c'est lui qu'on suit.
            let p = t.contacts.iter().map(pas).max_by_key(long).unwrap_or((0, 0));
            self.chemin = self.chemin.saturating_add(long(&p) / 256);
            if n == 1 || self.boutons != 0 {
                // Plus le doigt va vite, plus le pointeur va loin : deux fois et demie au plus.
                let vite = 100 + (long(&p) / 256).min(30) * 5;
                self.reste.0 += loin(p.0, vite);
                self.reste.1 += loin(p.1, vite);
                (g.dx, g.dy) = (self.reste.0 / 256, self.reste.1 / 256);
                self.reste.0 -= g.dx * 256;
                self.reste.1 -= g.dy * 256;
            } else if n == 2 {
                self.reste.2 += p.1.clamp(-1 << 20, 1 << 20);
                g.roue = self.reste.2 / (256 * 10 * CRAN);
                self.reste.2 -= g.roue * 256 * 10 * CRAN;
            }
        }
        if n == 0 && !self.avant.is_empty() && !self.clique && self.chemin <= TOUCHE_CHEMIN && maintenant_ms.saturating_sub(self.debut_ms) <= TOUCHE_MS {
            g.touche = match self.doigts_max { 1 => 1, 2 => 2, _ => 0 };
        }
        if n == 0 { self.reste = (0, 0, 0); }
        self.avant.clone_from(&t.contacts);
        Some(g)
    }
}
