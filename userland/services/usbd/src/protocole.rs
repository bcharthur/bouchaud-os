// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ce que se disent le noyau et `usbd`. PUR, le meme fichier des deux cotes.
//!
//! Le noyau tient le controleur, ses anneaux et sa memoire : il execute des demandes
//! qu'il a jugees. `usbd` lit tout ce que les appareils disent d'eux-memes. Chaque
//! demande numerotee sous `FINI` recoit une `REPONSE` : un octet (1 : faite), puis
//! ce qui a ete lu.

#![allow(dead_code)]

use alloc::vec::Vec;

/// Ce qu'une demande transporte au plus : la reponse tient dans un message.
pub const DONNEES_MAX: usize = 4000;
/// Points de terminaison qu'un appareil peut faire armer.
pub const POINTS_MAX: usize = 16;

/// Du noyau vers `usbd`.
pub mod vers {
    /// controleur, port, vitesse : un appareil attend sur ce port racine.
    pub const PORT: u8 = 1;
    pub const REPONSE: u8 = 2;
    /// controleur, slot, point, octets : un rapport de clavier ou de souris.
    pub const RAPPORT: u8 = 3;
    /// controleur, slot, point, genre, identifiant de rapport, source de souris.
    pub const POINT: u8 = 4;
    /// controleur, slot : l'appareil n'est plus la.
    pub const RETIRE: u8 = 5;
}

/// De `usbd` vers le noyau.
pub mod de {
    /// controleur, puis un `Chemin`. Rend le slot.
    pub const ADRESSE: u8 = 1;
    /// controleur, slot, sens (1 : lecture), longueur, requete (8 octets), donnees.
    pub const CONTROLE: u8 = 2;
    /// controleur, slot, taille de paquet du point zero.
    pub const PAQUET: u8 = 3;
    /// controleur, slot, ports, temps de reflexion.
    pub const CONCENTRATEUR: u8 = 4;
    /// controleur, slot, vendeur, produit, classe, genre HID, genre, nom.
    pub const NOEUD: u8 = 5;
    /// controleur, slot, interface, entree, sortie, paquets, rafales.
    pub const STOCKAGE: u8 = 6;
    /// controleur, slot, puis des `Point`.
    pub const POINTS: u8 = 7;
    pub const ABANDONNE: u8 = 8;
    /// controleur, port : tout ce qui pend a ce port a ete vu. Sans reponse.
    pub const FINI: u8 = 9;
    /// code, etendu, appui.
    pub const TOUCHE: u8 = 10;
    /// source, boutons, dx, dy, roue.
    pub const SOURIS: u8 = 11;
    pub const JOURNAL: u8 = 12;
}

/// Ou se trouve un appareil, depuis la racine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chemin {
    pub port_racine: u8,
    pub route: u32,
    pub profondeur: u8,
    pub vitesse: u8,
    pub tt_slot: u8,
    pub tt_port: u8,
}

impl Chemin {
    pub const OCTETS: usize = 9;

    pub const fn racine(port: u8, vitesse: u8) -> Self {
        Self { port_racine: port, route: 0, profondeur: 0, vitesse, tt_slot: 0, tt_port: 0 }
    }

    pub fn ecrit(&self) -> [u8; Self::OCTETS] {
        let r = self.route.to_le_bytes();
        [self.port_racine, r[0], r[1], r[2], r[3], self.profondeur, self.vitesse, self.tt_slot, self.tt_port]
    }

    pub fn lit(m: &[u8]) -> Option<Self> {
        let &[port_racine, a, b, c, d, profondeur, vitesse, tt_slot, tt_port] = m else { return None };
        let s = Self { port_racine, route: u32::from_le_bytes([a, b, c, d]), profondeur, vitesse, tt_slot, tt_port };
        s.coherent().then_some(s)
    }

    /// Une route xHCI : vingt bits, un quartet par etage, aucun quartet nul avant la fin.
    fn coherent(&self) -> bool {
        self.port_racine != 0 && (1..=5).contains(&self.vitesse) && self.profondeur <= 5
            && (0..8).all(|e| (self.route >> (4 * e)) & 0xf != 0 || e >= self.profondeur as u32)
            && self.route >> (4 * self.profondeur as u32) == 0
            && (self.tt_slot == 0) == (self.tt_port == 0)
    }
}

/// Un point de terminaison que le noyau doit ecouter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Point {
    pub interface: u8,
    pub protocole: u8,
    /// 1 clavier, 2 souris ; 9, 10, 11 : evenements, reception et emission Bluetooth.
    pub genre: u8,
    pub rapport: u8,
    pub adresse: u8,
    pub paquet: u16,
    pub intervalle: u8,
}

impl Point {
    pub const OCTETS: usize = 8;

    pub fn ecrit(&self) -> [u8; Self::OCTETS] {
        let p = self.paquet.to_le_bytes();
        [self.interface, self.protocole, self.genre, self.rapport, self.adresse, p[0], p[1], self.intervalle]
    }

    /// Le sens de l'adresse doit etre celui du genre.
    pub fn lit(m: &[u8]) -> Option<Self> {
        let &[interface, protocole, genre, rapport, adresse, a, b, intervalle] = m else { return None };
        let paquet = u16::from_le_bytes([a, b]);
        let sortant = genre == 11;
        (matches!(genre, 1 | 2 | 9 | 10 | 11) && (1..=1024).contains(&paquet)
            && adresse & 0x70 == 0 && adresse & 0x0f != 0 && (adresse & 0x80 == 0) == sortant)
            .then_some(Self { interface, protocole, genre, rapport, adresse, paquet, intervalle })
    }

    pub fn liste(m: &[u8]) -> Option<Vec<Self>> {
        if m.is_empty() || m.len() % Self::OCTETS != 0 || m.len() / Self::OCTETS > POINTS_MAX { return None; }
        let v: Vec<Self> = m.chunks_exact(Self::OCTETS).map(Self::lit).collect::<Option<_>>()?;
        // Deux anneaux pour un seul point : le second effacerait le premier.
        (0..v.len()).all(|i| v[..i].iter().all(|p| p.adresse != v[i].adresse)).then_some(v)
    }
}
