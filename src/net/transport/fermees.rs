//! BOUCHAUD_TCP_ORPHELIN_V1 : les connexions que nous venons de fermer.
//!
//! Une application se ferme pendant qu'un appareil lui envoie un fichier : plus
//! personne ne lit, et plus personne ne repondait. L'appareil renvoyait alors le
//! meme paquet pendant des minutes au lieu d'apprendre que c'est fini.
//!
//! Notre dernier mot (FIN ou RST) peut aussi se perdre, et la connexion n'est plus
//! la pour le renvoyer : il se redit d'ici, jusqu'a ce qu'il soit entendu.
//!
//! Rien ne s'emet ici : la reponse est rendue a l'appelant.

use alloc::vec::Vec;

pub const MAX: usize = 64;
/// Le temps que l'autre renonce de lui-meme.
const DUREE_MS: u64 = 120_000;
/// Redit apres 200 ms, puis deux fois plus tard a chaque fois : 6 s en tout.
const REDITE_MS: u64 = 200;
const REDITES: u8 = 5;

const FIN: u8 = 0x01;
const SYN: u8 = 0x02;
const RST: u8 = 0x04;

/// L'autre, son port, le notre.
pub type Qui = ([u8; 4], u16, u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reponse {
    /// Il envoie encore : que ce soit fini, tout de suite.
    Rompt { seq: u32 },
    /// Il a fini aussi : que chacun oublie.
    Acquitte { seq: u32, ack: u32 },
    /// Notre FIN, encore.
    Finit { seq: u32, ack: u32 },
}

/// Ou en etait la connexion quand elle s'est arretee.
#[derive(Clone, Copy)]
pub struct Arret {
    /// Ce que nous enverrions ensuite, notre FIN compris. Rompue : ce que l'autre
    /// attend, le seul numero qu'il accepte a coup sur.
    pub seq: u32,
    /// Ce que nous attendions de lui.
    pub ack: u32,
    pub rompue: bool,
    /// Il avait deja fini : notre FIN entendu, plus rien ne nous lie.
    pub pair_fini: bool,
}

struct Fermee { qui: Qui, arret: Arret, depuis_ms: u64, entendue: bool, redites: u8 }

pub struct Fermees(Vec<Fermee>);

impl Fermees {
    pub const fn neuves() -> Fermees { Fermees(Vec::new()) }
    pub fn vides(&self) -> bool { self.0.is_empty() }

    /// A appeler AVANT d'emettre le FIN ou le RST : sa reponse peut arriver aussitot.
    pub fn ferme(&mut self, qui: Qui, arret: Arret, maintenant_ms: u64) {
        self.0.retain(|f| f.qui != qui && maintenant_ms.saturating_sub(f.depuis_ms) < DUREE_MS);
        if self.0.len() >= MAX { self.0.remove(0); }
        self.0.push(Fermee { qui, arret, depuis_ms: maintenant_ms, entendue: false, redites: 0 });
    }

    /// Un segment de `qui`, portant `octets` de donnees.
    pub fn voit(&mut self, qui: Qui, drapeaux: u8, seq: u32, ack: u32, octets: u32, maintenant_ms: u64) -> Option<Reponse> {
        let i = self.0.iter().position(|f| f.qui == qui)?;
        // Une connexion neuve sur les memes ports, ou la sienne deja rompue.
        if drapeaux & (SYN | RST) != 0 || maintenant_ms.saturating_sub(self.0[i].depuis_ms) >= DUREE_MS {
            self.0.remove(i);
            return None;
        }
        let f = &mut self.0[i];
        f.entendue |= !f.arret.rompue && ack == f.arret.seq;
        if octets > 0 || f.arret.rompue { return Some(Reponse::Rompt { seq: ack }); }
        if drapeaux & FIN != 0 { return Some(Reponse::Acquitte { seq: f.arret.seq, ack: seq.wrapping_add(1) }); }
        if f.entendue && f.arret.pair_fini { self.0.remove(i); }
        None
    }

    /// Les derniers mots dont personne n'a accuse reception, quand leur heure est venue.
    pub fn a_redire(&mut self, maintenant_ms: u64) -> Vec<(Qui, Reponse)> {
        let mut dus = Vec::new();
        for f in &mut self.0 {
            // 200, 600, 1 400, 3 000 et 6 200 ms apres la fermeture.
            let heure = f.depuis_ms + REDITE_MS * ((2 << f.redites) - 1);
            if f.entendue || f.redites >= REDITES || maintenant_ms < heure { continue; }
            f.redites += 1;
            let Arret { seq, ack, rompue, .. } = f.arret;
            dus.push((f.qui, if rompue { Reponse::Rompt { seq } } else { Reponse::Finit { seq: seq.wrapping_sub(1), ack } }));
        }
        dus
    }
}
