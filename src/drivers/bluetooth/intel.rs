//! Firmware Bluetooth Intel (« .sfi ») de l'AX200 : decoupage en commandes HCI
//! constructeur « secure send » (BOUCHAUD_BT_INTEL_V1). PUR.
//!
//! Format (verifie sur le vrai `ibt-20-1-3.sfi`, 801 224 octets) : un en-tete de
//! 644 octets -- CSS 128, cle publique 256 + exposant 4, signature 256 -- puis
//! une suite EXACTE de commandes HCI (3234 dans ce fichier, dont une seule
//! `0xFC0E` portant le parametre de demarrage). Chaque morceau part dans une
//! commande `0xFC09` (« secure send ») : octet de type puis au plus 252 octets.
//! Le protocole decrit ici est celui du controleur ; le code de reference du
//! noyau Linux (`btintel`, GPL-2.0) n'est PAS repris, seul le format observe
//! sur le fichier et la sequence documentee le sont.
//!
//! NIVEAU : HOST (le fichier reel est decoupe et recompose sans reste). Le
//! telechargement sur un controleur reel n'a jamais ete execute.

extern crate alloc;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::hci::{commande, decode, execute, Evenement, Transport, OP_LIRE_VERSION, OP_RESET};

pub const OP_SECURE_SEND: u16 = 0xFC09;
pub const OP_RESET_INTEL: u16 = 0xFC01;
pub const OP_PARAM_DEMARRAGE: u16 = 0xFC0E;
pub const TAILLE_ENTETE: usize = 644;
pub const MORCEAU_MAX: usize = 252;

pub const TYPE_CSS: u8 = 0x00;
pub const TYPE_DONNEES: u8 = 0x01;
pub const TYPE_SIGNATURE: u8 = 0x02;
pub const TYPE_CLE_PUBLIQUE: u8 = 0x03;

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurSfi {
    Court,
    /// Une commande deborde du fichier.
    Troncature { decalage: usize },
    /// Pas de commande de parametre de demarrage.
    SansDemarrage,
}

pub struct Sfi {
    pub octets: Vec<u8>,
    pub param_demarrage: u32,
    pub nb_commandes: usize,
}

impl Sfi {
    pub fn analyse(octets: Vec<u8>) -> Result<Sfi, ErreurSfi> {
        if octets.len() < TAILLE_ENTETE + 3 {
            return Err(ErreurSfi::Court);
        }
        let (mut o, mut n, mut demarrage) = (TAILLE_ENTETE, 0usize, None);
        while o < octets.len() {
            if o + 3 > octets.len() {
                return Err(ErreurSfi::Troncature { decalage: o });
            }
            let op = u16::from_le_bytes([octets[o], octets[o + 1]]);
            let pl = octets[o + 2] as usize;
            if o + 3 + pl > octets.len() {
                return Err(ErreurSfi::Troncature { decalage: o });
            }
            if op == OP_PARAM_DEMARRAGE && pl >= 4 {
                demarrage = Some(u32::from_le_bytes([octets[o + 3], octets[o + 4], octets[o + 5], octets[o + 6]]));
            }
            o += 3 + pl;
            n += 1;
        }
        Ok(Sfi { param_demarrage: demarrage.ok_or(ErreurSfi::SansDemarrage)?, nb_commandes: n, octets })
    }

    /// Les commandes HCI « secure send » a envoyer, dans l'ordre : CSS, cle
    /// publique, signature, puis les donnees regroupees par commandes entieres
    /// dont la longueur totale est multiple de 4, chacune coupee en morceaux de
    /// 252 octets.
    pub fn commandes_secure_send(&self) -> Vec<Vec<u8>> {
        let mut sortie = Vec::new();
        let mut envoie = |typ: u8, donnees: &[u8]| {
            for morceau in donnees.chunks(MORCEAU_MAX) {
                let mut p = Vec::with_capacity(1 + morceau.len());
                p.push(typ);
                p.extend_from_slice(morceau);
                sortie.push(commande(OP_SECURE_SEND, &p));
            }
        };
        let o = &self.octets;
        envoie(TYPE_CSS, &o[0..128]);
        envoie(TYPE_CLE_PUBLIQUE, &o[128..384]);
        envoie(TYPE_SIGNATURE, &o[388..644]);
        let (mut debut, mut frag) = (TAILLE_ENTETE, 0usize);
        while debut + frag < o.len() {
            let pl = o[debut + frag + 2] as usize;
            frag += 3 + pl;
            if frag % 4 == 0 {
                envoie(TYPE_DONNEES, &o[debut..debut + frag]);
                debut += frag;
                frag = 0;
            }
        }
        if frag > 0 {
            // Reste non aligne : envoye tel quel (le controleur tranche).
            envoie(TYPE_DONNEES, &o[debut..debut + frag]);
        }
        sortie
    }

    /// Reset vers le firmware telecharge : type 0, correctifs actives, DDC non
    /// recharge, option de demarrage 1, adresse de demarrage.
    pub fn commande_demarrage(&self) -> Vec<u8> {
        let mut p = alloc::vec![0x00, 0x01, 0x00, 0x01];
        p.extend_from_slice(&self.param_demarrage.to_le_bytes());
        commande(OP_RESET_INTEL, &p)
    }
}

/// Mode du controleur (`fw_variant`) : 0x06 boot loader, 0x23 firmware operationnel.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Mode { BootLoader, Operationnel, Inconnu(u8) }

pub const OP_LIRE_VERSION_INTEL: u16 = 0xFC05;
/// Valeur fixe de `hw_platform` : signe le format de version d'origine.
pub const PLATEFORME_INTEL: u8 = 0x37;
/// Sous-evenements constructeur (evenement HCI 0xFF) emis pendant l'amorcage.
pub const EVT_CONSTRUCTEUR: u8 = 0xFF;
pub const SOUS_EVT_DEMARRE: u8 = 0x02;
pub const SOUS_EVT_FIN_CHARGEMENT: u8 = 0x06;

/// Ce que dit la version, au format d'origine (l'AX200 du Trigkey au demarrage)
/// ou en champs « type, longueur, valeur » (le meme, son micrologiciel lance).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Version {
    pub variante: u8,
    pub revision_materiel: u8,
    pub mode: Mode,
    pub revision_firmware: u8,
}

/// `Read Version`, sous les formes qu'un controleur peut accepter. Linux envoie
/// le parametre 0xFF ; l'AX200 du Trigkey le refuse (statut 0x01, « commande
/// inconnue », physique 2026-12-10). On essaie alors la forme historique sans
/// parametre, puis la meme apres un `HCI Reset`. L'erreur rapporte chaque essai.
pub fn demande_version<T: Transport>(t: &mut T, tentatives: u32) -> Result<Vec<u8>, String> {
    let avec = match execute(t, OP_LIRE_VERSION_INTEL, &[0xFF], tentatives) {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    let sans = match execute(t, OP_LIRE_VERSION_INTEL, &[], tentatives) {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    let reset = execute(t, OP_RESET, &[], tentatives).map(|_| ());
    execute(t, OP_LIRE_VERSION_INTEL, &[], tentatives)
        .map_err(|e| format!("avec 0xFF : {:?} ; sans parametre : {:?} ; HCI reset : {:?} ; apres reset : {:?}", avec, sans, reset, e))
}

/// Entre deux controleurs (`vid << 16 | pid`, 0 = aucun), faut-il passer au
/// nouveau ? L'Intel integre a la priorite : c'est celui dont on a le firmware.
pub fn preferer(actuel: u32, nouveau: u32) -> bool {
    actuel == 0 || nouveau >> 16 == 0x8087 || actuel >> 16 != 0x8087
}

/// Ce que le controleur a bien voulu dire de lui.
pub enum Sonde {
    /// Reponse a `Read Version` d'Intel.
    Intel(Vec<u8>),
    /// `Read Version` refusee, mais le HCI standard repond : fabricant (2 = Intel)
    /// et les refus, pour le diagnostic.
    Standard { fabricant: u16, refus_intel: String },
}

pub fn sonde<T: Transport>(t: &mut T, tentatives: u32) -> Result<Sonde, String> {
    let refus_intel = match demande_version(t, tentatives) {
        Ok(v) => return Ok(Sonde::Intel(v)),
        Err(e) => e,
    };
    match execute(t, OP_LIRE_VERSION, &[], tentatives) {
        Ok(v) if v.len() >= 8 => Ok(Sonde::Standard { fabricant: u16::from_le_bytes([v[4], v[5]]), refus_intel }),
        autre => Err(format!("{} ; version HCI standard : {:?}", refus_intel, autre)),
    }
}

/// `retour` : parametres de la reponse a `0xFC05`, octet de statut deja retire.
pub fn lit_version(retour: &[u8]) -> Option<Version> {
    if retour.len() != 9 || retour[0] != PLATEFORME_INTEL {
        return lit_version_en_champs(retour);
    }
    Some(Version {
        variante: retour[1],
        revision_materiel: retour[2],
        mode: match retour[3] { 0x06 => Mode::BootLoader, 0x23 => Mode::Operationnel, o => Mode::Inconnu(o) },
        revision_firmware: retour[4],
    })
}

/// Les deux champs utiles : 0x12 dit la puce (`f0 37 14 00` : plateforme 0x37,
/// variante 0x14), 0x1c l'image qui tourne (3 : operationnelle).
fn lit_version_en_champs(retour: &[u8]) -> Option<Version> {
    let (mut variante, mut mode, mut o) = (None, None, 0);
    while o + 2 <= retour.len() {
        let valeur = retour.get(o + 2..o + 2 + retour[o + 1] as usize)?;
        match (retour[o], valeur) {
            (0x12, [_, PLATEFORME_INTEL, v, _]) => variante = Some(v & 0x3f),
            (0x1c, [3]) => mode = Some(Mode::Operationnel),
            // Un boot loader qui repond ainsi attend un fichier nomme autrement.
            (0x1c, [m]) => mode = Some(Mode::Inconnu(*m)),
            _ => {}
        }
        o += 2 + valeur.len();
    }
    Some(Version { variante: variante?, revision_materiel: 0, mode: mode?, revision_firmware: 0 })
}

impl Version {
    /// Fichier que ce boot loader attend (`ibt-20-1-3.sfi` sur l'AX200 du Trigkey).
    pub fn chemin_sfi(&self) -> String {
        format!("/lib/firmware/intel/ibt-{}-{}-{}.sfi", self.variante, self.revision_materiel, self.revision_firmware)
    }
}

/// Transport d'un boot loader : les commandes partent par le controle, sauf le
/// « secure send » qui part par le point bulk OUT ; les evenements reviennent
/// par l'interruption OU le bulk IN.
pub trait TransportAmorce: Transport {
    fn envoie_secure_send(&mut self, commande: &[u8]) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurChargement {
    Envoi { morceau: usize },
    /// Le morceau n'a pas ete acquitte.
    SansAccuse { morceau: usize },
    Refus { morceau: usize, statut: u8 },
    /// Pas d'evenement de fin de chargement.
    SansVerdict,
    /// Le boot loader rejette l'image (signature, version).
    Rejete { resultat: u8 },
    EnvoiDemarrage,
    /// Le firmware charge n'a pas annonce son demarrage.
    PasDeDemarrage,
}

/// Envoie l'image morceau par morceau (chacun acquitte), attend le verdict du
/// boot loader, demarre le firmware et attend qu'il s'annonce. Chaque attente
/// est bornee a `tentatives` lectures.
pub fn charge<T: TransportAmorce>(t: &mut T, sfi: &Sfi, tentatives: u32) -> Result<usize, ErreurChargement> {
    let morceaux = sfi.commandes_secure_send();
    let mut verdict: Option<u8> = None;
    for (i, c) in morceaux.iter().enumerate() {
        if !t.envoie_secure_send(c) {
            return Err(ErreurChargement::Envoi { morceau: i });
        }
        let mut accuse = false;
        for _ in 0..tentatives {
            let Some(brut) = t.lit_evenement() else { continue };
            if let Some(r) = resultat_chargement(&brut) {
                verdict = Some(r);
            }
            for e in decode(&brut).unwrap_or_default() {
                if let Evenement::CommandComplete { opcode: OP_SECURE_SEND, statut, .. } = e {
                    if statut != 0 {
                        return Err(ErreurChargement::Refus { morceau: i, statut });
                    }
                    accuse = true;
                }
            }
            if accuse || verdict.is_some_and(|r| r != 0) {
                break;
            }
        }
        if let Some(r) = verdict.filter(|&r| r != 0) {
            return Err(ErreurChargement::Rejete { resultat: r });
        }
        if !accuse {
            return Err(ErreurChargement::SansAccuse { morceau: i });
        }
    }
    for _ in 0..tentatives {
        if verdict.is_some() {
            break;
        }
        if let Some(brut) = t.lit_evenement() {
            verdict = resultat_chargement(&brut);
        }
    }
    match verdict {
        None => return Err(ErreurChargement::SansVerdict),
        Some(0) => {}
        Some(r) => return Err(ErreurChargement::Rejete { resultat: r }),
    }
    // Le reset de demarrage n'a PAS de Command Complete : seul l'evenement
    // « demarre » du firmware confirme.
    if !t.envoie_commande(&sfi.commande_demarrage()) {
        return Err(ErreurChargement::EnvoiDemarrage);
    }
    for _ in 0..tentatives {
        if let Some(brut) = t.lit_evenement() {
            if brut.len() >= 3 && brut[0] == EVT_CONSTRUCTEUR && brut[2] == SOUS_EVT_DEMARRE {
                return Ok(morceaux.len());
            }
        }
    }
    Err(ErreurChargement::PasDeDemarrage)
}

/// Octet « resultat » d'un evenement de fin de chargement (0 = accepte).
fn resultat_chargement(brut: &[u8]) -> Option<u8> {
    (brut.len() >= 4 && brut[0] == EVT_CONSTRUCTEUR && brut[2] == SOUS_EVT_FIN_CHARGEMENT).then(|| brut[3])
}
