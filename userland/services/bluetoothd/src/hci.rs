//! Couche HCI Bluetooth (BOUCHAUD_BT_HCI_V1), PURE : aucun acces materiel.
//!
//! Le Trigkey porte un Intel AX200 : sa partie Bluetooth est un peripherique
//! USB (classe 0xE0/0x01/0x01, `8087:0029`) qui parle HCI -- commandes sur le
//! point de controle, evenements sur l'interruption, donnees ACL en bulk. Ce
//! module est tout ce qui ne depend pas du transport : encodage des commandes,
//! decodage des evenements (Command Complete, Command Status, rapports
//! d'annonce LE), et l'amorcage `reset -> version -> adresse -> scan LE`
//! pilote par un `Transport`. Les formats sont ceux de la specification
//! Bluetooth Core (volume 4, partie E) ; le decoupage en trait suit l'usage de
//! `bt-hci` (MIT/Apache-2.0) et de BlueZ (documentation du protocole).
//!
//! Verifie sur l'hote contre un controleur simule (`tools/bt/test_hci.rs`).
//! Le transport USB reel n'est pas branche ici : voir la note de `Transport`.

extern crate alloc;
use alloc::vec::Vec;

/// Codes d'operation (OGF << 10 | OCF).
pub const OP_RESET: u16 = 0x0C03;
pub const OP_MASQUE_EVENEMENTS: u16 = 0x0C01;
/// Masque par defaut (bits 0 a 44) plus le bit 61, « LE Meta » : sans lui, un
/// controleur remis a zero ne remonte aucune annonce, et le scan ne voit rien.
pub const MASQUE_EVENEMENTS: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x1F, 0x00, 0x20];
pub const OP_LIRE_VERSION: u16 = 0x1001;
pub const OP_LIRE_ADRESSE: u16 = 0x1009;
pub const OP_LE_PARAMS_SCAN: u16 = 0x200B;
pub const OP_LE_ACTIVE_SCAN: u16 = 0x200C;

pub const EVT_COMMAND_COMPLETE: u8 = 0x0E;
pub const EVT_COMMAND_STATUS: u8 = 0x0F;
pub const EVT_LE_META: u8 = 0x3E;
pub const LE_ANNONCE: u8 = 0x02;

/// Un transport HCI : ce que le pilote USB (ou un simulateur) fournit.
///
/// `envoie_commande` pose une commande HCI (sans l'octet de type H4) ;
/// `lit_evenement` rend le prochain evenement brut (code, longueur, charge)
/// ou `None` s'il n'y en a pas encore. Cote USB : controle classe pour la
/// commande, point d'interruption IN pour l'evenement.
pub trait Transport {
    fn envoie_commande(&mut self, octets: &[u8]) -> bool;
    fn lit_evenement(&mut self) -> Option<Vec<u8>>;
}

/// Encode une commande : opcode (LE), longueur, parametres.
pub fn commande(opcode: u16, params: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(3 + params.len());
    v.extend_from_slice(&opcode.to_le_bytes());
    v.push(params.len() as u8);
    v.extend_from_slice(params);
    v
}

/// Recolle ce que l'USB livre par morceaux d'un paquet (16, 64 ou 512 octets
/// selon le point) : un evenement ou une trame ACL dit sa longueur en tete.
#[derive(Default)]
pub struct Remontage { partiel: Vec<u8> }

impl Remontage {
    pub const fn new() -> Self { Remontage { partiel: Vec::new() } }

    pub fn recoit(&mut self, acl: bool, morceau: &[u8], paquet: usize) -> Option<Vec<u8>> {
        self.partiel.extend_from_slice(morceau);
        let p = &self.partiel;
        let attendu = match (acl, p.len()) {
            (false, 2..) => 2 + p[1] as usize,
            (true, 4..) => 4 + u16::from_le_bytes([p[2], p[3]]) as usize,
            _ => usize::MAX,
        };
        if p.len() >= attendu {
            let mut entier = core::mem::take(&mut self.partiel);
            entier.truncate(attendu);
            return Some(entier);
        }
        // Un paquet court finit le transfert : la suite ne viendra pas.
        if morceau.len() % paquet.max(1) != 0 || attendu > 4096 { self.partiel.clear(); }
        None
    }
}

/// Evenement decode.
#[derive(Debug, PartialEq, Eq)]
pub enum Evenement {
    /// Fin d'une commande : opcode, statut, parametres de retour apres le statut.
    CommandComplete { opcode: u16, statut: u8, retour: Vec<u8> },
    CommandStatus { opcode: u16, statut: u8 },
    /// Annonce LE : adresse (poids fort en premier), type d'adresse, RSSI, donnees.
    Annonce { adresse: [u8; 6], type_adresse: u8, rssi: i8, donnees: Vec<u8> },
    Autre(u8),
}

/// Decode un evenement brut `[code, longueur, charge...]`. `None` si tronque.
pub fn decode(brut: &[u8]) -> Option<Vec<Evenement>> {
    if brut.len() < 2 || brut.len() < 2 + brut[1] as usize {
        return None;
    }
    let (code, charge) = (brut[0], &brut[2..2 + brut[1] as usize]);
    let mut sortie = Vec::new();
    match code {
        EVT_COMMAND_COMPLETE if charge.len() >= 4 => {
            sortie.push(Evenement::CommandComplete {
                opcode: u16::from_le_bytes([charge[1], charge[2]]),
                statut: charge[3],
                retour: charge[4..].to_vec(),
            });
        }
        EVT_COMMAND_STATUS if charge.len() >= 4 => {
            sortie.push(Evenement::CommandStatus {
                opcode: u16::from_le_bytes([charge[2], charge[3]]),
                statut: charge[0],
            });
        }
        EVT_LE_META if charge.len() >= 2 && charge[0] == LE_ANNONCE => {
            let n = charge[1] as usize;
            let mut i = 2;
            for _ in 0..n {
                // type evt, type adresse, adresse (6), longueur donnees, donnees, rssi
                if charge.len() < i + 9 {
                    return None;
                }
                let type_adresse = charge[i + 1];
                let mut adresse = [0u8; 6];
                for k in 0..6 {
                    adresse[k] = charge[i + 2 + 5 - k]; // transmis octet de poids faible d'abord
                }
                let ld = charge[i + 8] as usize;
                if charge.len() < i + 9 + ld + 1 {
                    return None;
                }
                let donnees = charge[i + 9..i + 9 + ld].to_vec();
                let rssi = charge[i + 9 + ld] as i8;
                sortie.push(Evenement::Annonce { adresse, type_adresse, rssi, donnees });
                i += 9 + ld + 1;
            }
        }
        autre => sortie.push(Evenement::Autre(autre)),
    }
    Some(sortie)
}

/// Un peripherique vu pendant le scan : adresse, meilleur RSSI, nom annonce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vu {
    pub adresse: [u8; 6],
    /// 0 : publique ; 1 : aleatoire. La connexion doit le savoir.
    pub type_adresse: u8,
    pub rssi: i8,
    pub nom: Option<Vec<u8>>,
}

/// Nom annonce (types AD 0x08 raccourci / 0x09 complet) dans les donnees.
pub fn nom_annonce(donnees: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0;
    while i < donnees.len() {
        let l = donnees[i] as usize;
        if l == 0 || i + 1 + l > donnees.len() {
            break;
        }
        if matches!(donnees[i + 1], 0x08 | 0x09) {
            return Some(donnees[i + 2..i + 1 + l].to_vec());
        }
        i += 1 + l;
    }
    None
}

/// Un controleur amorce.
#[derive(Debug, PartialEq, Eq)]
pub struct Infos {
    pub version_hci: u8,
    pub fabricant: u16,
    pub adresse: [u8; 6],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Erreur {
    Transport,
    /// Pas de reponse apres `tentatives` lectures.
    Delai(u16),
    /// Le controleur a refuse la commande (code d'erreur HCI).
    Refus(u16, u8),
}

/// Lit les evenements jusqu'a `silences` attentes vides. Un evenement n'use pas
/// l'attente : la ou beaucoup d'appareils s'annoncent, la reponse attendue passe
/// apres des centaines d'annonces. `RECUS_MAX` borne un controleur qui n'arrete plus.
pub fn lit_jusqu_au_silence<T: Transport + ?Sized, R>(t: &mut T, silences: u32, mut vu: impl FnMut(&[u8]) -> Option<R>) -> Option<R> {
    const RECUS_MAX: u32 = 20_000;
    let (mut vides, mut recus) = (0, 0);
    while vides < silences && recus < RECUS_MAX {
        let Some(brut) = t.lit_evenement() else { vides += 1; continue };
        recus += 1;
        if let Some(r) = vu(&brut) { return Some(r); }
    }
    None
}

/// Envoie `opcode` et attend son Command Complete ; rend les parametres de retour.
pub fn execute<T: Transport>(t: &mut T, opcode: u16, params: &[u8], tentatives: u32) -> Result<Vec<u8>, Erreur> {
    if !t.envoie_commande(&commande(opcode, params)) {
        return Err(Erreur::Transport);
    }
    lit_jusqu_au_silence(t, tentatives, |brut| {
        decode(brut)?.into_iter().find_map(|e| match e {
            Evenement::CommandComplete { opcode: o, statut, retour } if o == opcode => {
                Some(if statut == 0 { Ok(retour) } else { Err(Erreur::Refus(opcode, statut)) })
            }
            Evenement::CommandStatus { opcode: o, statut } if o == opcode && statut != 0 => {
                Some(Err(Erreur::Refus(opcode, statut)))
            }
            _ => None,
        })
    })
    .unwrap_or(Err(Erreur::Delai(opcode)))
}

/// Amorce : reset, masque d'evenements, version locale, adresse.
pub fn amorce<T: Transport>(t: &mut T, tentatives: u32) -> Result<Infos, Erreur> {
    execute(t, OP_RESET, &[], tentatives)?;
    execute(t, OP_MASQUE_EVENEMENTS, &MASQUE_EVENEMENTS, tentatives)?;
    let v = execute(t, OP_LIRE_VERSION, &[], tentatives)?;
    if v.len() < 8 {
        return Err(Erreur::Transport);
    }
    let a = execute(t, OP_LIRE_ADRESSE, &[], tentatives)?;
    if a.len() < 6 {
        return Err(Erreur::Transport);
    }
    let mut adresse = [0u8; 6];
    for k in 0..6 {
        adresse[k] = a[5 - k];
    }
    Ok(Infos { version_hci: v[0], fabricant: u16::from_le_bytes([v[4], v[5]]), adresse })
}

/// Scan LE actif pendant `tentatives` lectures ; rend les peripheriques vus.
/// `encore` dit si l'ecoute continue : elle dure un temps, pas un nombre de lectures.
pub fn scanne<T: Transport>(t: &mut T, tentatives: u32, encore: impl Fn() -> bool) -> Result<Vec<Vu>, Erreur> {
    // Actif, intervalle et fenetre 0x0010 (10 ms), adresse publique, sans filtre.
    execute(t, OP_LE_PARAMS_SCAN, &[0x01, 0x10, 0x00, 0x10, 0x00, 0x00, 0x00], tentatives)?;
    execute(t, OP_LE_ACTIVE_SCAN, &[0x01, 0x00], tentatives)?;
    let mut vus: Vec<Vu> = Vec::new();
    let mut vides = 0;
    while vides < tentatives && encore() {
        let Some(brut) = t.lit_evenement() else { vides += 1; continue };
        for e in decode(&brut).unwrap_or_default() {
            if let Evenement::Annonce { adresse, type_adresse, rssi, donnees } = e {
                let nom = nom_annonce(&donnees);
                match vus.iter_mut().find(|v| v.adresse == adresse) {
                    Some(v) => {
                        v.rssi = v.rssi.max(rssi);
                        if v.nom.is_none() { v.nom = nom; }
                    }
                    None => vus.push(Vu { adresse, type_adresse, rssi, nom }),
                }
            }
        }
    }
    execute(t, OP_LE_ACTIVE_SCAN, &[0x00, 0x00], tentatives)?;
    Ok(vus)
}
