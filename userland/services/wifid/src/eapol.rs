// SPDX-License-Identifier: MIT OR Apache-2.0
//! Demandeur WPA2-PSK (BOUCHAUD_WIFI_EAPOL_V1) : poignee de main a quatre messages et echange de
//! cle de groupe, IEEE 802.11-2016 12.7. PUR (octets contre octets) : le pilote lui passe les
//! trames EAPOL recues et envoie celles qu'il rend. Chiffrement : CCMP (descripteur de cle 2,
//! HMAC-SHA1-96 et AES Key Wrap).

extern crate alloc;
use alloc::vec::Vec;

use super::wpa;

pub const TYPE_CLE: u8 = 3;
pub const DESCRIPTEUR_RSN: u8 = 2;
const KI_VERSION_AES: u16 = 2;
const KI_PAIRWISE: u16 = 1 << 3;
const KI_INSTALL: u16 = 1 << 6;
const KI_ACK: u16 = 1 << 7;
const KI_MIC: u16 = 1 << 8;
const KI_SECURE: u16 = 1 << 9;
const KI_ERROR: u16 = 1 << 10;
const KI_ENCRYPTED: u16 = 1 << 12;
const ENTETE_CLE: usize = 4 + 95; // en-tete EAPOL + corps jusqu'a la longueur des donnees
const OFFSET_MIC: usize = 4 + 77;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Erreur {
    Trame,
    Mic,
    Rejeu,
    Nonce,
    DonneesCle,
    Sequence,
    RsnDifferent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ptk {
    pub kck: [u8; 16],
    pub kek: [u8; 16],
    pub tk: [u8; 16],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gtk {
    pub index: u8,
    pub cle: Vec<u8>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sortie {
    /// Trame EAPOL complete a envoyer a l'AP (en-tete EAPOL compris).
    pub envoyer: Option<Vec<u8>>,
    /// Cle pairwise, a installer APRES l'envoi du message 4 (le firmware doit chiffrer la suite).
    pub ptk: Option<Ptk>,
    pub gtk: Option<Gtk>,
    /// Poignee de main a quatre messages terminee.
    pub termine: bool,
}

struct Cle<'a> {
    info: u16,
    longueur_cle: u16,
    rejeu: u64,
    nonce: [u8; 32],
    iv: [u8; 16],
    rsc: [u8; 8],
    mic: [u8; 16],
    donnees: &'a [u8],
}

fn decode(t: &[u8]) -> Result<Cle<'_>, Erreur> {
    if t.len() < ENTETE_CLE || t[1] != TYPE_CLE || t[4] != DESCRIPTEUR_RSN {
        return Err(Erreur::Trame);
    }
    let corps = u16::from_be_bytes([t[2], t[3]]) as usize;
    if 4 + corps > t.len() {
        return Err(Erreur::Trame);
    }
    let dl = u16::from_be_bytes([t[97], t[98]]) as usize;
    if ENTETE_CLE + dl > 4 + corps {
        return Err(Erreur::Trame);
    }
    let mut c = Cle {
        info: u16::from_be_bytes([t[5], t[6]]),
        longueur_cle: u16::from_be_bytes([t[7], t[8]]),
        rejeu: u64::from_be_bytes(t[9..17].try_into().unwrap()),
        nonce: [0; 32],
        iv: [0; 16],
        rsc: [0; 8],
        mic: [0; 16],
        donnees: &t[ENTETE_CLE..ENTETE_CLE + dl],
    };
    c.nonce.copy_from_slice(&t[17..49]);
    c.iv.copy_from_slice(&t[49..65]);
    c.rsc.copy_from_slice(&t[65..73]);
    c.mic.copy_from_slice(&t[81..97]);
    Ok(c)
}

fn encode(info: u16, longueur_cle: u16, rejeu: u64, nonce: &[u8; 32], donnees: &[u8]) -> Vec<u8> {
    let mut t = alloc::vec![0u8; ENTETE_CLE];
    t[0] = 2; // EAPOL version 2
    t[1] = TYPE_CLE;
    t[2..4].copy_from_slice(&((ENTETE_CLE - 4 + donnees.len()) as u16).to_be_bytes());
    t[4] = DESCRIPTEUR_RSN;
    t[5..7].copy_from_slice(&info.to_be_bytes());
    t[7..9].copy_from_slice(&longueur_cle.to_be_bytes());
    t[9..17].copy_from_slice(&rejeu.to_be_bytes());
    t[17..49].copy_from_slice(nonce);
    t[97..99].copy_from_slice(&(donnees.len() as u16).to_be_bytes());
    t.extend_from_slice(donnees);
    t
}

fn signe(kck: &[u8; 16], t: &mut [u8]) {
    t[OFFSET_MIC..OFFSET_MIC + 16].fill(0);
    let m = wpa::mic(kck, t);
    t[OFFSET_MIC..OFFSET_MIC + 16].copy_from_slice(&m);
}

fn mic_valide(kck: &[u8; 16], t: &[u8]) -> bool {
    let mut copie = t.to_vec();
    copie[OFFSET_MIC..OFFSET_MIC + 16].fill(0);
    let attendu = wpa::mic(kck, &copie);
    // Comparaison en temps constant.
    let mut d = 0u8;
    for i in 0..16 {
        d |= attendu[i] ^ t[OFFSET_MIC + i];
    }
    d == 0
}

/// Extrait la GTK d'un KDE (type 0xdd, OUI 00-0F-AC, type 1) des donnees de cle dechiffrees.
pub fn trouve_gtk(donnees: &[u8]) -> Option<Gtk> {
    let mut i = 0;
    while i + 2 <= donnees.len() {
        let (id, l) = (donnees[i], donnees[i + 1] as usize);
        if id == 0 && l == 0 {
            break; // bourrage
        }
        if i + 2 + l > donnees.len() {
            return None;
        }
        let v = &donnees[i + 2..i + 2 + l];
        if id == 0xdd && l >= 6 + 2 && v[..4] == [0x00, 0x0f, 0xac, 0x01] {
            return Some(Gtk { index: v[4] & 3, cle: v[6..].to_vec() });
        }
        i += 2 + l;
    }
    None
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Etat {
    Attente1,
    Msg2Envoye,
    Etabli,
}

pub struct Demandeur {
    pmk: [u8; 32],
    sta: [u8; 6],
    ap: [u8; 6],
    /// IE RSN de la requete d'association (octets, balise 48 comprise) : repete dans le message 2.
    rsn_sta: Vec<u8>,
    /// IE RSN que l'AP a annonce (balise) : le message 3 doit le repeter a l'identique.
    rsn_ap: Vec<u8>,
    snonce: [u8; 32],
    anonce: [u8; 32],
    ptk: Option<Ptk>,
    rejeu: u64,
    a_rejeu: bool,
    etat: Etat,
}

impl Demandeur {
    pub fn new(pmk: [u8; 32], sta: [u8; 6], ap: [u8; 6], rsn_sta: Vec<u8>, rsn_ap: Vec<u8>, snonce: [u8; 32]) -> Self {
        Demandeur { pmk, sta, ap, rsn_sta, rsn_ap, snonce, anonce: [0; 32], ptk: None, rejeu: 0, a_rejeu: false, etat: Etat::Attente1 }
    }

    pub fn etabli(&self) -> bool { self.etat == Etat::Etabli }

    /// Consomme une trame EAPOL recue de l'AP.
    pub fn recoit(&mut self, t: &[u8]) -> Result<Sortie, Erreur> {
        let c = decode(t)?;
        if c.info & 7 != KI_VERSION_AES || c.info & KI_ACK == 0 {
            return Err(Erreur::Trame);
        }
        if self.a_rejeu && c.rejeu <= self.rejeu {
            return Err(Erreur::Rejeu);
        }
        if c.info & KI_PAIRWISE != 0 {
            if c.info & KI_MIC == 0 { self.message1(c) } else { self.message3(t, c) }
        } else {
            self.groupe(t, c)
        }
    }

    fn message1(&mut self, c: Cle<'_>) -> Result<Sortie, Erreur> {
        if self.etat == Etat::Etabli {
            return Err(Erreur::Sequence);
        }
        self.anonce = c.nonce;
        let ptk = wpa::ptk(&self.pmk, &self.ap, &self.sta, &self.anonce, &self.snonce);
        let mut p = Ptk { kck: [0; 16], kek: [0; 16], tk: [0; 16] };
        p.kck.copy_from_slice(&ptk[0..16]);
        p.kek.copy_from_slice(&ptk[16..32]);
        p.tk.copy_from_slice(&ptk[32..48]);
        self.rejeu = c.rejeu;
        self.a_rejeu = true;
        let mut m2 = encode(KI_VERSION_AES | KI_PAIRWISE | KI_MIC, 0, c.rejeu, &self.snonce, &self.rsn_sta);
        signe(&p.kck, &mut m2);
        self.ptk = Some(p);
        self.etat = Etat::Msg2Envoye;
        Ok(Sortie { envoyer: Some(m2), ..Default::default() })
    }

    fn message3(&mut self, t: &[u8], c: Cle<'_>) -> Result<Sortie, Erreur> {
        if self.etat == Etat::Attente1 {
            return Err(Erreur::Sequence);
        }
        let ptk = self.ptk.clone().ok_or(Erreur::Sequence)?;
        if c.nonce != self.anonce {
            return Err(Erreur::Nonce);
        }
        if !mic_valide(&ptk.kck, t) {
            return Err(Erreur::Mic);
        }
        if c.info & KI_ENCRYPTED == 0 || c.info & KI_INSTALL == 0 {
            return Err(Erreur::Trame);
        }
        let clair = desenveloppe_cle(&ptk.kek, c.donnees).ok_or(Erreur::DonneesCle)?;
        // L'IE RSN du message 3 doit etre celui de la balise (contre un AP clone qui rejouerait un autre).
        if !self.rsn_ap.is_empty() && !contient(&clair, &self.rsn_ap) {
            return Err(Erreur::RsnDifferent);
        }
        let gtk = trouve_gtk(&clair);
        self.rejeu = c.rejeu;
        let mut m4 = encode(KI_VERSION_AES | KI_PAIRWISE | KI_MIC | KI_SECURE, 0, c.rejeu, &[0; 32], &[]);
        signe(&ptk.kck, &mut m4);
        self.etat = Etat::Etabli;
        Ok(Sortie { envoyer: Some(m4), ptk: Some(ptk), gtk, termine: true })
    }

    fn groupe(&mut self, t: &[u8], c: Cle<'_>) -> Result<Sortie, Erreur> {
        let ptk = match (&self.ptk, self.etat) {
            (Some(p), Etat::Etabli) => p.clone(),
            _ => return Err(Erreur::Sequence),
        };
        if c.info & KI_MIC == 0 || c.info & KI_ENCRYPTED == 0 || !mic_valide(&ptk.kck, t) {
            return Err(Erreur::Mic);
        }
        let clair = desenveloppe_cle(&ptk.kek, c.donnees).ok_or(Erreur::DonneesCle)?;
        let gtk = trouve_gtk(&clair).ok_or(Erreur::DonneesCle)?;
        self.rejeu = c.rejeu;
        let mut r = encode(KI_VERSION_AES | KI_MIC | KI_SECURE, 0, c.rejeu, &[0; 32], &[]);
        signe(&ptk.kck, &mut r);
        Ok(Sortie { envoyer: Some(r), gtk: Some(gtk), ..Default::default() })
    }
}

fn contient(grand: &[u8], petit: &[u8]) -> bool {
    petit.is_empty() || grand.windows(petit.len()).any(|w| w == petit)
}

/// IE RSN de la requete d'association : WPA2-PSK / CCMP / groupe CCMP, sans PMKID, capacites 0.
pub fn ie_rsn_wpa2_psk() -> Vec<u8> {
    alloc::vec![
        48, 20, 1, 0, // element RSN, longueur 20, version 1
        0x00, 0x0f, 0xac, 4, // groupe : CCMP
        1, 0, 0x00, 0x0f, 0xac, 4, // une suite pairwise : CCMP
        1, 0, 0x00, 0x0f, 0xac, 2, // une suite AKM : PSK
        0, 0, // capacites RSN
    ]
}

/// Construit un message EAPOL-Key (cote AP, pour les bancs) ; exposee pour les tests.
pub fn construit_pour_banc(info: u16, rejeu: u64, nonce: &[u8; 32], donnees: &[u8], kck: Option<&[u8; 16]>) -> Vec<u8> {
    let mut m = encode(info, 16, rejeu, nonce, donnees);
    if let Some(k) = kck {
        signe(k, &mut m);
    }
    m
}

pub const INFO_MSG1: u16 = KI_VERSION_AES | KI_PAIRWISE | KI_ACK;
pub const INFO_MSG3: u16 = KI_VERSION_AES | KI_PAIRWISE | KI_INSTALL | KI_ACK | KI_MIC | KI_SECURE | KI_ENCRYPTED;
pub const INFO_GROUPE: u16 = KI_VERSION_AES | KI_ACK | KI_MIC | KI_SECURE | KI_ENCRYPTED;
pub const INFO_ERREUR: u16 = KI_ERROR;

/// Defait l'enveloppe AES Key Wrap (RFC 3394) des donnees de cle EAPOL
/// (GTK, 4e message). `kek` : 16 octets de la PTK.
pub fn desenveloppe_cle(kek: &[u8; 16], enveloppe: &[u8]) -> Option<Vec<u8>> {
    use aes_kw::KekAes128;
    let k = KekAes128::from(*kek);
    if enveloppe.len() < 24 || enveloppe.len() % 8 != 0 {
        return None;
    }
    let mut sortie = alloc::vec![0u8; enveloppe.len() - 8];
    k.unwrap(enveloppe, &mut sortie).ok()?;
    Some(sortie)
}
