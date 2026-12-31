// SPDX-License-Identifier: MIT OR Apache-2.0
//! Security Manager Protocol, appairage LE « legacy » en « Just Works »
//! (BOUCHAUD_BT_SMP_V1), cote initiateur. Fonctions de confirmation `c1` et de
//! generation de cle `s1` : Bluetooth Core, volume 3 partie H, 2.2.3 et 2.2.4 ;
//! AES-128 par la crate RustCrypto `aes` (MIT OR Apache-2.0).
//!
//! Toutes les valeurs sont gardees dans l'ordre du FIL (octet de poids faible
//! en premier) ; AES travaille en gros-boutiste, d'ou les inversions de `e`.
//! NIVEAU : HOST (vecteurs de l'annexe D de la specification). Aucun appairage
//! n'a ete execute avec un vrai peripherique. Pas de LE Secure Connections.

extern crate alloc;
use alloc::vec::Vec;

use aes::cipher::{BlockEncrypt, KeyInit};
use aes::cipher::generic_array::GenericArray;
use aes::Aes128;

pub const OP_DEMANDE: u8 = 0x01;
pub const OP_REPONSE: u8 = 0x02;
pub const OP_CONFIRMATION: u8 = 0x03;
pub const OP_ALEA: u8 = 0x04;
pub const OP_ECHEC: u8 = 0x05;
pub const OP_INFO_CHIFFREMENT: u8 = 0x06;
pub const OP_IDENT_MAITRE: u8 = 0x07;

pub const ECHEC_CONFIRMATION: u8 = 0x04;
pub const ECHEC_TAILLE_CLE: u8 = 0x06;
pub const ECHEC_NON_SUPPORTE: u8 = 0x05;
pub const ECHEC_INATTENDU: u8 = 0x08;

fn inverse<const N: usize>(a: [u8; N]) -> [u8; N] { let mut o = a; o.reverse(); o }

/// `e(k, d)` : AES-128, entree et sortie dans l'ordre du fil.
fn e(k: &[u8; 16], d: &[u8; 16]) -> [u8; 16] {
    let c = Aes128::new(GenericArray::from_slice(&inverse(*k)));
    let mut b = inverse(*d);
    c.encrypt_block(GenericArray::from_mut_slice(&mut b));
    inverse(b)
}

fn xor(a: &[u8; 16], b: &[u8; 16]) -> [u8; 16] { let mut o = [0u8; 16]; for i in 0..16 { o[i] = a[i] ^ b[i]; } o }

/// `c1(k, r, preq, pres, iat, ia, rat, ra)`.
pub fn c1(k: &[u8; 16], r: &[u8; 16], preq: &[u8; 7], pres: &[u8; 7], iat: u8, ia: &[u8; 6], rat: u8, ra: &[u8; 6]) -> [u8; 16] {
    // p1 = pres || preq || rat' || iat' (gauche = poids fort) ; sur le fil : iat, rat, preq, pres.
    let mut p1 = [0u8; 16];
    p1[0] = iat; p1[1] = rat;
    p1[2..9].copy_from_slice(preq);
    p1[9..16].copy_from_slice(pres);
    // p2 = 0 (32 bits) || ia || ra ; sur le fil : ra, ia, quatre zeros.
    let mut p2 = [0u8; 16];
    p2[0..6].copy_from_slice(ra);
    p2[6..12].copy_from_slice(ia);
    e(k, &xor(&e(k, &xor(r, &p1)), &p2))
}

/// `s1(k, r1, r2)` : cle de court terme. `r'` = 64 bits bas de r1 (poids fort) puis ceux de r2.
pub fn s1(k: &[u8; 16], r1: &[u8; 16], r2: &[u8; 16]) -> [u8; 16] {
    let mut r = [0u8; 16];
    r[0..8].copy_from_slice(&r2[0..8]);
    r[8..16].copy_from_slice(&r1[0..8]);
    e(k, &r)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Etape { Repos, DemandeEnvoyee, ConfirmationEnvoyee, AleaEnvoye, Chiffrement, Echec(u8) }

/// Ce que la machine demande de faire apres un PDU.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sortie {
    pub envoyer: Vec<Vec<u8>>,
    /// STK a passer a `LE Start Encryption` (Rand = 0, EDIV = 0).
    pub stk: Option<[u8; 16]>,
}

pub struct Smp {
    pub etape: Etape,
    ia: [u8; 6], iat: u8, ra: [u8; 6], rat: u8,
    preq: [u8; 7], pres: [u8; 7],
    alea: [u8; 16],
    confirm_pair: [u8; 16],
    /// LTK distribuee par le peripherique (apres chiffrement).
    pub ltk: Option<[u8; 16]>,
}

impl Smp {
    /// `ia`/`ra` : adresses (ordre du fil) locale et distante ; `alea` : 16 octets aleatoires.
    pub fn new(ia: [u8; 6], iat: u8, ra: [u8; 6], rat: u8, alea: [u8; 16]) -> Self {
        Smp { etape: Etape::Repos, ia, iat, ra, rat, preq: [0; 7], pres: [0; 7], alea, confirm_pair: [0; 16], ltk: None }
    }

    /// Premier PDU : demande d'appairage (NoInputNoOutput, bonding, pas de MITM, cles 16 octets).
    pub fn demarre(&mut self) -> Vec<u8> {
        self.preq = [OP_DEMANDE, 0x03, 0x00, 0x01, 16, 0x00, 0x01];
        self.etape = Etape::DemandeEnvoyee;
        self.preq.to_vec()
    }

    fn echoue(&mut self, raison: u8) -> Sortie {
        self.etape = Etape::Echec(raison);
        Sortie { envoyer: alloc::vec![alloc::vec![OP_ECHEC, raison]], stk: None }
    }

    pub fn recoit(&mut self, pdu: &[u8]) -> Sortie {
        let Some(&op) = pdu.first() else { return Sortie::default() };
        if op == OP_ECHEC {
            self.etape = Etape::Echec(pdu.get(1).copied().unwrap_or(0));
            return Sortie::default();
        }
        let tk = [0u8; 16]; // Just Works
        match (self.etape, op) {
            (Etape::DemandeEnvoyee, OP_REPONSE) if pdu.len() == 7 => {
                // La cle de session fait 16 octets ; une plus courte se devine.
                if pdu[4] < 16 { return self.echoue(ECHEC_TAILLE_CLE); }
                // Le pair doit rester sans MITM ni SC : on ne soutient que le legacy Just Works.
                if pdu[2] != 0 && pdu[1] != 0x03 { /* OOB ou capacites interactives : tout de meme Just Works cote initiateur */ }
                self.pres.copy_from_slice(pdu);
                let conf = c1(&tk, &self.alea, &self.preq, &self.pres, self.iat, &self.ia, self.rat, &self.ra);
                self.etape = Etape::ConfirmationEnvoyee;
                let mut p = alloc::vec![OP_CONFIRMATION];
                p.extend_from_slice(&conf);
                Sortie { envoyer: alloc::vec![p], stk: None }
            }
            (Etape::ConfirmationEnvoyee, OP_CONFIRMATION) if pdu.len() == 17 => {
                self.confirm_pair.copy_from_slice(&pdu[1..]);
                self.etape = Etape::AleaEnvoye;
                let mut p = alloc::vec![OP_ALEA];
                p.extend_from_slice(&self.alea);
                Sortie { envoyer: alloc::vec![p], stk: None }
            }
            (Etape::AleaEnvoye, OP_ALEA) if pdu.len() == 17 => {
                let mut srand = [0u8; 16];
                srand.copy_from_slice(&pdu[1..]);
                let attendu = c1(&tk, &srand, &self.preq, &self.pres, self.iat, &self.ia, self.rat, &self.ra);
                if attendu != self.confirm_pair {
                    return self.echoue(ECHEC_CONFIRMATION);
                }
                self.etape = Etape::Chiffrement;
                // STK = s1(TK, Srand, Mrand) : r1 = alea du repondeur, r2 = alea de l'initiateur.
                Sortie { envoyer: Vec::new(), stk: Some(s1(&tk, &srand, &self.alea)) }
            }
            (Etape::Chiffrement, OP_INFO_CHIFFREMENT) if pdu.len() == 17 => {
                let mut l = [0u8; 16];
                l.copy_from_slice(&pdu[1..]);
                self.ltk = Some(l);
                Sortie::default()
            }
            (Etape::Chiffrement, OP_IDENT_MAITRE) => Sortie::default(),
            (Etape::Chiffrement, 0x08) | (Etape::Chiffrement, 0x09) => Sortie::default(), // IRK, adresse d'identite : ignores
            _ => self.echoue(ECHEC_INATTENDU),
        }
    }
}
