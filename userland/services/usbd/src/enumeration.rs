// SPDX-License-Identifier: MIT OR Apache-2.0
//! Faire connaissance avec ce qui est branche : adresser, lire les descripteurs,
//! descendre dans les concentrateurs, dire au noyau quoi ecouter.
//!
//! Tout passe par un `Bus` : le tube vers le noyau, ou un appareil de papier dans
//! les bancs (`tools/usb/test_usbd.rs`).

use std::collections::VecDeque;

use crate::concentrateur;
use crate::descripteurs::{self, Hid};
use crate::inventaire::{self, Genre, Nom};
use crate::protocole::{de, Chemin, Point, DONNEES_MAX, POINTS_MAX};
use crate::stockage;

/// Une reinitialisation de port depasse rarement 50 ms ; au-dela de celle-ci, il est mort.
const REINITIALISATION_MAX_MS: u32 = 800;
/// Ce qu'un port racine peut faire naitre, concentrateurs compris.
const APPAREILS_MAX: usize = 32;

pub trait Bus {
    /// `None` : le noyau a refuse, ou l'appareil n'a pas repondu.
    fn demande(&mut self, genre: u8, morceaux: &[&[u8]]) -> Option<Vec<u8>>;
    fn attends(&mut self, ms: u64);
    fn journal(&mut self, ligne: &str);
}

/// Un appareil adresse.
pub struct Appareil<'a, B: Bus> { bus: &'a mut B, ic: u8, slot: u8 }

impl<B: Bus> Appareil<'_, B> {
    fn demande(&mut self, genre: u8, reste: &[u8]) -> Option<Vec<u8>> {
        self.bus.demande(genre, &[&[self.ic, self.slot], reste])
    }

    fn controle(&mut self, lecture: bool, setup: u64, longueur: usize) -> Option<Vec<u8>> {
        let l = longueur.min(DONNEES_MAX) as u16;
        self.bus.demande(de::CONTROLE, &[&[self.ic, self.slot, lecture as u8], &l.to_le_bytes(), &setup.to_le_bytes()])
    }

    fn lis(&mut self, setup: u64, longueur: usize) -> Option<Vec<u8>> { self.controle(true, setup, longueur) }
    fn ordonne(&mut self, setup: u64) -> bool { self.controle(false, setup, 0).is_some() }

    fn descripteur(&mut self, genre: u8, index: u8, langue: u16, longueur: usize) -> Option<Vec<u8>> {
        self.lis(concentrateur::paquet_setup(0x80, 6, (genre as u16) << 8 | index as u16, langue, longueur as u16), longueur)
    }

    fn set_configuration(&mut self, valeur: u8) -> bool {
        self.ordonne(concentrateur::paquet_setup(0, 9, valeur as u16, 0, 0))
    }

    /// Fabricant et modele, dans la premiere langue annoncee.
    fn noms(&mut self, fabricant: u8, modele: u8) -> (Nom, Nom) {
        if (fabricant, modele) == (0, 0) { return (Nom::VIDE, Nom::VIDE); }
        let langue = match self.descripteur(3, 0, 0, 4).as_deref() {
            Some(&[l, 3, a, b]) if l >= 4 => u16::from_le_bytes([a, b]),
            _ => return (Nom::VIDE, Nom::VIDE),
        };
        let mut nom = |i: u8| if i == 0 { Nom::VIDE } else {
            self.descripteur(3, i, langue, 255).map_or(Nom::VIDE, |d| Nom::du_descripteur(&d))
        };
        (nom(fabricant), nom(modele))
    }

    fn note_noeud(&mut self, identite: [u8; 4], classe: u8, genre_hid: u8, genre: Genre, noms: (Nom, Nom)) {
        let nom = inventaire::nom_affiche(noms.0.texte(), noms.1.texte(), genre);
        self.bus.demande(de::NOEUD, &[&[self.ic, self.slot], &identite, &[classe, genre_hid, genre as u8], nom.as_bytes()]);
    }

    /// `bConfigurationValue` : un concentrateur non configure se comporte comme s'il
    /// n'avait aucun port occupe.
    fn valeur_de_configuration(&mut self) -> Option<u8> {
        self.descripteur(2, 0, 0, 9)?.get(5).copied().filter(|v| *v != 0)
    }

    fn etat_port_concentrateur(&mut self, port: u8, superspeed: bool) -> Option<concentrateur::EtatPort> {
        concentrateur::etat_port(&self.lis(concentrateur::requete_etat_port(port), 4)?, superspeed)
    }

    /// Un changement laisse pose est re-signale sans fin.
    fn efface_changements(&mut self, port: u8, changements: u16) {
        for (bit, fonctionnalite) in concentrateur::CHANGEMENTS {
            if changements & bit != 0 { self.ordonne(concentrateur::requete_efface_port(fonctionnalite, port)); }
        }
    }

    /// Reinitialise un port et rend la vitesse negociee.
    fn reinitialise_port_concentrateur(&mut self, port: u8, superspeed: bool) -> Option<u8> {
        if !self.ordonne(concentrateur::requete_pose_port(concentrateur::PORT_REINITIALISATION, port)) { return None; }
        for _ in 0..REINITIALISATION_MAX_MS / 10 {
            self.bus.attends(10);
            let etat = self.etat_port_concentrateur(port, superspeed)?;
            let pret = !etat.en_reinitialisation && etat.active;
            if pret || !etat.connecte {
                self.efface_changements(port, etat.changements);
                // Intervalle de reprise, USB 2.0 7.1.7.5.
                self.bus.attends(10);
                return pret.then_some(etat.vitesse);
            }
        }
        let slot = self.slot;
        self.bus.journal(&format!("BOUCHAUD_USB_CONCENTRATEUR_PORT_TIMEOUT slot={slot} port={port}"));
        None
    }

    /// Descend d'un etage. Ce qui repond va dans `file`, et sera enumere a plat.
    fn traverse_concentrateur(&mut self, chemin: &Chemin, file: &mut VecDeque<Chemin>) -> Result<(), &'static str> {
        let superspeed = chemin.vitesse >= concentrateur::VITESSE_SUPER;
        let longueur = if superspeed { 12 } else { 9 };
        let octets = self.lis(concentrateur::requete_descripteur(superspeed, longueur), longueur as usize).ok_or("descripteur-illisible")?;
        let d = concentrateur::descripteur(&octets).ok_or("descripteur-concentrateur-invalide")?;
        // Le controleur refuse d'adresser derriere un slot qu'il ne sait pas concentrateur.
        self.demande(de::CONCENTRATEUR, &[d.ports, d.temps_reflexion]).ok_or("declaration-refusee")?;
        // Alimenter TOUS les ports d'abord, puis attendre UNE fois.
        for port in 1..=d.ports { self.ordonne(concentrateur::requete_pose_port(concentrateur::PORT_ALIMENTATION, port)); }
        self.bus.attends(d.delai_alimentation_ms.clamp(20, 600) as u64);
        let mut occupes = 0;
        for port in 1..=d.ports {
            let Some(etat) = self.etat_port_concentrateur(port, superspeed) else { continue };
            self.efface_changements(port, etat.changements);
            if !etat.connecte { continue; }
            let Some(vitesse) = self.reinitialise_port_concentrateur(port, superspeed) else { continue };
            let Some(route) = concentrateur::route_enfant(chemin.route, chemin.profondeur as usize, port) else {
                self.bus.journal("BOUCHAUD_USB_CONCENTRATEUR_TROP_PROFOND cause=la-chaine-de-route-xhci-ne-compte-que-cinq-etages");
                continue;
            };
            // Le transactionneur s'HERITE : le recalculer plus bas rendrait un appareil muet.
            let (tt_slot, tt_port) = if chemin.tt_slot != 0 {
                (chemin.tt_slot, chemin.tt_port)
            } else if concentrateur::requiert_transactionneur(chemin.vitesse, vitesse) {
                (self.slot, port)
            } else {
                (0, 0)
            };
            file.push_back(Chemin { port_racine: chemin.port_racine, route, profondeur: chemin.profondeur + 1, vitesse, tt_slot, tt_port });
            occupes += 1;
        }
        let slot = self.slot;
        self.bus.journal(&format!("BOUCHAUD_USB_CONCENTRATEUR_TRAVERSE slot={slot} ports={} occupes={occupes}", d.ports));
        Ok(())
    }

    /// Les interfaces qui ne disent pas ce qu'elles sont le disent dans leur descripteur de rapport.
    fn enrichit(&mut self, h: Hid) -> Option<Point> {
        let mut p = h.point;
        if p.genre == 0 && h.rapport_octets != 0 {
            let lu = self.lis(concentrateur::paquet_setup(0x81, 6, 0x2200, p.interface as u16, h.rapport_octets.min(DONNEES_MAX as u16)), h.rapport_octets as usize);
            if let Some(octets) = lu.filter(|o| !o.is_empty()) {
                (p.genre, p.rapport) = descripteurs::classe_le_rapport(&octets);
                let slot = self.slot;
                self.bus.journal(&format!("BOUCHAUD_HID_REPORT_DESC slot={slot} if={} genre={} rapport={} octets={}", p.interface, p.genre, p.rapport, octets.len()));
                // Les octets, et pas seulement le verdict : un mauvais classement se rejoue sur l'hote.
                let hexa: String = octets.iter().take(96).map(|o| format!("{o:02x}")).collect();
                self.bus.journal(&format!("BOUCHAUD_HID_REPORT_OCTETS slot={slot} if={} {hexa}", p.interface));
                return (p.genre != 0).then_some(p);
            }
        }
        // Rapport illisible : trois octets et plus, et pas un clavier, c'est une souris.
        if p.genre == 0 && p.paquet >= 3 && p.protocole != 1 { p.genre = 2; }
        (p.genre != 0).then_some(p)
    }

    /// `false` : l'appareil n'a pas voulu se presenter.
    fn enumerate_device(&mut self, chemin: &Chemin, file: &mut VecDeque<Chemin>) -> bool {
        // En vitesse basse ou pleine, la taille de paquet se lit dans les 8 premiers octets.
        if chemin.vitesse <= 2 {
            let Some(d) = self.descripteur(1, 0, 0, 8).filter(|d| d.len() >= 8) else { return false };
            if matches!(d[7], 8 | 16 | 32 | 64) && self.demande(de::PAQUET, &u16::to_le_bytes(d[7] as u16)).is_none() { return false; }
        }
        let Some(d) = self.descripteur(1, 0, 0, 18).filter(|d| d.len() >= 18) else { return false };
        let (classe, identite, noms) = (d[4], [d[8], d[9], d[10], d[11]], (d[14], d[15]));

        if classe == concentrateur::CLASSE_CONCENTRATEUR {
            let slot = self.slot;
            self.bus.journal(&format!("BOUCHAUD_USB_CONCENTRATEUR port={} route={:#07x} profondeur={} slot={slot} vid={:04x} pid={:04x}", chemin.port_racine,
                chemin.route, chemin.profondeur, u16::from_le_bytes([d[8], d[9]]), u16::from_le_bytes([d[10], d[11]])));
            let vu = self.valeur_de_configuration().ok_or("configuration-introuvable").and_then(|valeur| {
                if !self.set_configuration(valeur) { return Err("configuration-refusee"); }
                self.bus.attends(10);
                self.traverse_concentrateur(chemin, file)
            });
            if let Err(e) = vu {
                self.bus.journal(&format!("BOUCHAUD_USB_CONCENTRATEUR_ECHEC port={} slot={slot} error={e}", chemin.port_racine));
            }
            self.note_noeud(identite, classe, 0, Genre::Concentrateur, (Nom::VIDE, Nom::VIDE));
            return true;
        }

        let Some(tete) = self.descripteur(2, 0, 0, 9).filter(|d| d.len() >= 9) else { return false };
        let total = (u16::from_le_bytes([tete[2], tete[3]]) as usize).clamp(9, DONNEES_MAX);
        let Some(config) = self.descripteur(2, 0, 0, total).filter(|d| d.len() >= 9) else { return false };

        let (valeur, hids) = descripteurs::interfaces_hid(&config);
        let radio = descripteurs::points_bluetooth(&config);
        let disque = stockage::trouve_interface_stockage(&config);
        let mut points: Vec<Point> = hids.into_iter().take(POINTS_MAX).filter_map(|h| self.enrichit(h)).collect();
        points.extend(radio);
        points.truncate(POINTS_MAX);
        let genre_hid = points.iter().map(|p| p.genre).find(|g| *g < 9).unwrap_or(0);
        let noms = self.noms(noms.0, noms.1);
        self.note_noeud(identite, classe, genre_hid, inventaire::genre(classe, &config), noms);
        // Rien a piloter ici : l'appareil est connu, et c'est tout.
        if valeur == 0 || (points.is_empty() && disque.is_none()) { return true; }

        if !self.set_configuration(valeur) {
            let slot = self.slot;
            self.bus.journal(&format!("BOUCHAUD_HID_CONFIG_FAIL slot={slot} phase=set-configuration"));
            return true;
        }
        self.bus.attends(10);
        if let Some(d) = disque {
            let (e, s) = (d.entree_mps.to_le_bytes(), d.sortie_mps.to_le_bytes());
            self.demande(de::STOCKAGE, &[d.interface, d.entree, d.sortie, e[0], e[1], s[0], s[1], d.entree_rafale, d.sortie_rafale]);
        }
        if !points.is_empty() {
            let octets: Vec<u8> = points.iter().flat_map(|p| p.ecrit()).collect();
            let pris = self.demande(de::POINTS, &octets).is_some();
            let slot = self.slot;
            self.bus.journal(&format!("BOUCHAUD_HID_CONFIG_{} slot={slot} endpoints={}", if pris { "OK" } else { "FAIL" }, points.len()));
        }
        true
    }
}

/// Tout ce qui pend a un port racine.
pub fn port(bus: &mut impl Bus, ic: u8, port: u8, vitesse: u8) {
    let mut file = VecDeque::from([Chemin::racine(port, vitesse)]);
    let mut vus = 0;
    while let Some(chemin) = file.pop_front() {
        vus += 1;
        if vus > APPAREILS_MAX {
            bus.journal("BOUCHAUD_USB_ARBRE_TRONQUE consequence=des-peripheriques-derriere-un-concentrateur-ne-sont-pas-enumeres");
            break;
        }
        let Some(&[slot]) = bus.demande(de::ADRESSE, &[&[ic], &chemin.ecrit()]).as_deref() else {
            bus.journal(&format!("BOUCHAUD_USB_ENUM_FAIL port={port} route={:#07x} phase=address", chemin.route));
            continue;
        };
        let mut appareil = Appareil { bus, ic, slot };
        if !appareil.enumerate_device(&chemin, &mut file) {
            appareil.demande(de::ABANDONNE, &[]);
            bus.journal(&format!("BOUCHAUD_USB_ENUM_FAIL port={port} route={:#07x} phase=descripteurs", chemin.route));
        }
    }
}
