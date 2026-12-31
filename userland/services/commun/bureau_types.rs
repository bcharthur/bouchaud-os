// SPDX-License-Identifier: MIT OR Apache-2.0
// Ce que les appels de `/bin/bureau` portent. Inclus par les deux cotes, apres
// `paquet.rs` ; les types du bureau y ont le meme chemin.

use crate::drivers::composition_gpu::R;
use crate::gui::atelier::notification::{Cible, Icone};
use crate::gui::protocole::Rect;
use crate::gui::reglage_demande::Reglage;
use crate::gui::verrou::protege::Demande;

champs!(R { x, y, l, h });
champs!(Rect { x, y, largeur, hauteur });
rangs!(Demande { MotDePasse, Chiffrer, Retirer, Deplacer });

impl Paquet for Icone {
    fn met(&self, s: &mut Vec<u8>) {
        let (n, t) = match self {
            Icone::Stockage => (0u8, ""), Icone::Clavier => (1, ""), Icone::Souris => (2, ""), Icone::Autre => (3, ""),
            Icone::Alerte => (4, ""), Icone::Fichier => (5, ""), Icone::Application(t) => (6, t.as_str()),
        };
        n.met(s);
        String::from(t).met(s);
    }
    fn lit(l: &mut Lu) -> Option<Self> {
        let (n, t) = (u8::lit(l)?, String::lit(l)?);
        Some(match n {
            0 => Icone::Stockage, 1 => Icone::Clavier, 2 => Icone::Souris, 3 => Icone::Autre, 4 => Icone::Alerte,
            5 => Icone::Fichier, 6 => Icone::Application(t), _ => return None,
        })
    }
}

impl Paquet for Cible {
    fn met(&self, s: &mut Vec<u8>) {
        match self {
            Cible::Aucune => 0u8.met(s), Cible::Usb => 1u8.met(s), Cible::Permissions => 2u8.met(s), Cible::Moniteur => 3u8.met(s),
            Cible::Dossier(d) => { 4u8.met(s); d.met(s); }
            Cible::Application { chemin, titre, zone } => { 5u8.met(s); chemin.met(s); titre.met(s); zone.met(s); }
            Cible::Fenetre(n) => { 6u8.met(s); n.met(s); }
            Cible::Installation(c) => { 7u8.met(s); c.met(s); }
        }
    }
    fn lit(l: &mut Lu) -> Option<Self> {
        Some(match u8::lit(l)? {
            0 => Cible::Aucune, 1 => Cible::Usb, 2 => Cible::Permissions, 3 => Cible::Moniteur,
            4 => Cible::Dossier(Paquet::lit(l)?),
            5 => Cible::Application { chemin: Paquet::lit(l)?, titre: Paquet::lit(l)?, zone: Paquet::lit(l)? },
            6 => Cible::Fenetre(Paquet::lit(l)?),
            7 => Cible::Installation(Paquet::lit(l)?),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub struct Cadre { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
champs!(Cadre { x, y, w, h });
impl From<crate::gui::atelier::question::Cadre> for Cadre {
    fn from(c: crate::gui::atelier::question::Cadre) -> Self { Cadre { x: c.x, y: c.y, w: c.w, h: c.h } }
}
impl From<crate::gui::atelier::notification::Cadre> for Cadre {
    fn from(c: crate::gui::atelier::notification::Cadre) -> Self { Cadre { x: c.x, y: c.y, w: c.w, h: c.h } }
}

/// La decoupe en cours : le noyau dessine ses propres panneaux dans le meme tampon.
#[derive(Clone, Copy)]
pub struct Clip { pub x0: usize, pub y0: usize, pub x1: usize, pub y1: usize }
champs!(Clip { x0, y0, x1, y1 });

/// Une fenetre que la carte graphique compose. Ses pixels sont ceux du client que le
/// noyau connait : le bureau ne donne jamais une adresse.
pub struct Couche { pub pid: u32, pub face: u32, pub sale: R, pub origine: (i32, i32), pub visibles: Vec<R> }
champs!(Couche { pid, face, sale, origine, visibles });

/// Une touche decodee par le noyau.
#[derive(Clone, PartialEq)]
pub struct Touche { pub scancode: u8, pub etendue: bool, pub touche: (u8, u8), pub unicode: u32, pub avec: (bool, bool, bool, bool), pub appui: bool, pub repeat: bool }
champs!(Touche { scancode, etendue, touche, unicode, avec, appui, repeat });

const TOUCHES: [crate::drivers::keyboard::Key; 19] = {
    use crate::drivers::keyboard::Key::*;
    [Enter, Backspace, Tab, Up, Down, Left, Right, Home, End, PageUp, PageDown, Delete, Insert, Menu, Super, Impression, Pause, ArretDefil, Other]
};

impl Touche {
    #[allow(dead_code)]
    pub fn de(e: crate::drivers::keyboard::KeyEvent) -> Self {
        use crate::drivers::keyboard::Key;
        let touche = match e.logique {
            Key::Char(c) => (100, c),
            Key::Fonction(n) => (101, n),
            k => (TOUCHES.iter().position(|t| *t == k).unwrap_or(18) as u8, 0),
        };
        let m = e.modificateurs;
        Touche { scancode: e.scancode, etendue: e.etendue, touche, unicode: e.unicode, avec: (m.shift, m.ctrl, m.alt, m.altgr), appui: e.appui, repeat: e.repeat }
    }
    pub fn vers(&self) -> crate::drivers::keyboard::KeyEvent {
        use crate::drivers::keyboard::{Key, KeyEvent, Modificateurs};
        let logique = match self.touche {
            (100, c) => Key::Char(c),
            (101, n) => Key::Fonction(n),
            (n, _) => TOUCHES.get(n as usize).copied().unwrap_or(Key::Other),
        };
        let (shift, ctrl, alt, altgr) = self.avec;
        KeyEvent { scancode: self.scancode, etendue: self.etendue, logique, unicode: self.unicode, modificateurs: Modificateurs { shift, ctrl, alt, altgr }, appui: self.appui, repeat: self.repeat }
    }
}

/// Un client lance. `prise` : sa surface, en lecture seule, a projeter puis fermer.
pub struct Fiche { pub pid: u32, pub noeud: usize, pub prise: i32, pub largeur: usize, pub hauteur: usize, pub pas: usize, pub tampons: usize, pub mesure: bool }
champs!(Fiche { pid, noeud, prise, largeur, hauteur, pas, tampons, mesure });

/// Ou etait la fenetre d'une application.
#[derive(Clone)]
pub struct Place { pub titre: String, pub x: i32, pub y: i32, pub l: i32, pub h: i32, pub reduite: bool }
champs!(Place { titre, x, y, l, h, reduite });

/// Une application que le bureau d'avant avait ouverte ; sans place, elle n'etait pas
/// une fenetre (la barre, les widgets).
pub struct Gardee { pub fiche: Fiche, pub chemin: String, pub place: Option<Place> }
champs!(Gardee { fiche, chemin, place });

/// Ce qu'un client a dit depuis la derniere lecture, et ou il en est.
pub struct EtatClient {
    /// 0 il demarre, 1 il peint, 2 il est parti.
    pub etat: u8,
    pub sorti: bool,
    pub titre: Option<String>,
    pub taille_demandee: Option<(u32, u32)>,
    pub plein_ecran_demande: Option<bool>,
    pub avis: Vec<String>,
    pub ilots: Option<Vec<u8>>,
    pub degat: Rect,
    pub degat_gpu: Rect,
    pub fermeture_demandee: bool,
    pub trames: u64,
    pub evenements_perdus: u64,
    pub face: usize,
    /// (tampons rendus, protocole actif, recomposer a l'aveugle)
    pub drapeaux: (bool, bool, bool),
    pub composable: (usize, usize),
    pub jauge: [u64; 7],
}
champs!(EtatClient { etat, sorti, titre, taille_demandee, plein_ecran_demande, avis, ilots, degat, degat_gpu, fermeture_demandee, trames,
    evenements_perdus, face, drapeaux, composable, jauge });

/// Ce que devient la demande d'ouvrir une application native.
pub enum Ouverture { Lance, Ailleurs(String), Demandee, Refusee(String) }
impl Paquet for Ouverture {
    fn met(&self, s: &mut Vec<u8>) {
        let (n, t) = match self { Ouverture::Lance => (0u8, ""), Ouverture::Ailleurs(t) => (1, t.as_str()), Ouverture::Demandee => (2, ""), Ouverture::Refusee(t) => (3, t.as_str()) };
        n.met(s);
        String::from(t).met(s);
    }
    fn lit(l: &mut Lu) -> Option<Self> {
        let (n, t) = (u8::lit(l)?, String::lit(l)?);
        Some(match n { 0 => Ouverture::Lance, 1 => Ouverture::Ailleurs(t), 2 => Ouverture::Demandee, 3 => Ouverture::Refusee(t), _ => return None })
    }
}

/// Ce que le noyau, ou une application par lui, demande au bureau.
#[derive(Default)]
pub struct Demandes {
    /// (identifiant, nom, executable)
    pub application: Option<(String, String, String)>,
    pub par_nom: Option<usize>,
    pub fermeture: Option<String>,
    pub dossier: Option<String>,
    pub notes: Option<String>,
    pub native: Option<String>,
    pub document: Option<String>,
    /// (le reglage, demande par une annulation plutot qu'au terminal)
    pub reglages: Vec<(Reglage, bool)>,
    pub connexion: Option<(String, String)>,
}
champs!(Demandes { application, par_nom, fermeture, dossier, notes, native, document, reglages, connexion });

impl Paquet for Reglage {
    fn met(&self, s: &mut Vec<u8>) {
        match self {
            Reglage::Volume(v) => (0u8, *v).met(s), Reglage::Muet(v) => (1u8, *v).met(s), Reglage::Sortie(v) => (2u8, *v).met(s),
            Reglage::Luminosite(v) => (3u8, *v).met(s), Reglage::Sombre(v) => (4u8, *v).met(s), Reglage::Radio(v) => (5u8, *v).met(s),
            Reglage::Personnalise(v) => { 6u8.met(s); v.met(s) }
            Reglage::Fonds => 7u8.met(s), Reglage::Annule(v) => (8u8, *v).met(s),
            Reglage::Panneau { bluetooth } => (9u8, *bluetooth).met(s), Reglage::Protege(d) => (10u8, *d).met(s),
        }
    }
    fn lit(l: &mut Lu) -> Option<Self> {
        Some(match u8::lit(l)? {
            0 => Reglage::Volume(Paquet::lit(l)?), 1 => Reglage::Muet(Paquet::lit(l)?), 2 => Reglage::Sortie(Paquet::lit(l)?),
            3 => Reglage::Luminosite(Paquet::lit(l)?), 4 => Reglage::Sombre(Paquet::lit(l)?), 5 => Reglage::Radio(Paquet::lit(l)?),
            6 => Reglage::Personnalise(Paquet::lit(l)?), 7 => Reglage::Fonds, 8 => Reglage::Annule(Paquet::lit(l)?),
            9 => Reglage::Panneau { bluetooth: Paquet::lit(l)? }, 10 => Reglage::Protege(Paquet::lit(l)?),
            _ => return None,
        })
    }
}

/// Ce que le noyau publie du bureau : ses images, ses tours, sa derniere entree.
#[derive(Clone, Default)]
pub struct Vu {
    pub actif: bool, pub ips_x10: u16, pub utiles: u64, pub ecart_max_ms: u64, pub depuis_ms: u64,
    pub presentations: (u64, [Option<u64>; 3]), pub compose_gpu: String,
    pub tours: u64, pub entrees: u64, pub trames: u64, pub inactif_ms: u64,
}
champs!(Vu { actif, ips_x10, utiles, ecart_max_ms, depuis_ms, presentations, compose_gpu, tours, entrees, trames, inactif_ms });

/// Le reseau, tel que la barre le dit.
#[derive(Clone, Default)]
pub struct Reseau {
    pub etape: u8,
    pub carte: bool,
    pub connecte: bool,
    pub bail: bool,
    pub ipv4: bool,
    pub par_wifi: bool,
    pub lien: bool,
    pub pilote: String,
    pub nom: String,
    pub adresse: [u8; 4],
    pub qualite: (u32, bool, u32),
}
champs!(Reseau { etape, carte, connecte, bail, ipv4, par_wifi, lien, pilote, nom, adresse, qualite });

#[derive(Clone, Copy, Default)]
pub struct Mesures { pub cpu: Option<u8>, pub ram_utilisee: u64, pub ram_totale: u64, pub charge: u8 }
champs!(Mesures { cpu, ram_utilisee, ram_totale, charge });

pub struct Installee { pub id: String, pub nom: String, pub exec: String, pub icone: Option<Vec<u8>>, pub image: String }
champs!(Installee { id, nom, exec, icone, image });
