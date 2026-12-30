//! BOUCHAUD_TCP_ORPHELIN_V1 : les connexions que nous venons de fermer.
//!
//! Une application se ferme pendant qu'un appareil lui envoie un fichier : plus
//! personne ne lit, et plus personne ne repondait. L'appareil renvoyait alors le
//! meme paquet pendant des minutes au lieu d'apprendre que c'est fini.
//!
//! Rien ne s'emet ici : la reponse est rendue a l'appelant.

use alloc::vec::Vec;

pub const MAX: usize = 64;
/// Le temps que l'autre renonce de lui-meme.
const DUREE_MS: u64 = 120_000;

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
}

struct Fermee { qui: Qui, seq: u32, rompue: bool, depuis_ms: u64 }

pub struct Fermees(Vec<Fermee>);

impl Fermees {
    pub const fn neuves() -> Fermees { Fermees(Vec::new()) }
    pub fn vides(&self) -> bool { self.0.is_empty() }

    /// `seq` : ce que nous enverrions ensuite, notre FIN compris. `rompue` : notre
    /// RST est parti, mais il a pu se perdre, ou tomber hors de la fenetre d'un
    /// appareil qui lit lentement ; tout ce qu'il dit encore en appelle un autre.
    pub fn ferme(&mut self, qui: Qui, seq: u32, rompue: bool, maintenant_ms: u64) {
        self.0.retain(|f| f.qui != qui && maintenant_ms.saturating_sub(f.depuis_ms) < DUREE_MS);
        if self.0.len() >= MAX { self.0.remove(0); }
        self.0.push(Fermee { qui, seq, rompue, depuis_ms: maintenant_ms });
    }

    /// Un segment de `qui`, portant `octets` de donnees.
    pub fn voit(&mut self, qui: Qui, drapeaux: u8, seq: u32, ack: u32, octets: u32, maintenant_ms: u64) -> Option<Reponse> {
        let i = self.0.iter().position(|f| f.qui == qui)?;
        // Une connexion neuve sur les memes ports, ou la sienne deja rompue.
        if drapeaux & (SYN | RST) != 0 || maintenant_ms.saturating_sub(self.0[i].depuis_ms) >= DUREE_MS {
            self.0.remove(i);
            return None;
        }
        if octets > 0 || self.0[i].rompue { return Some(Reponse::Rompt { seq: ack }); }
        if drapeaux & FIN != 0 { return Some(Reponse::Acquitte { seq: self.0[i].seq, ack: seq.wrapping_add(1) }); }
        None
    }
}
