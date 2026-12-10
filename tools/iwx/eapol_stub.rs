//! Substitut de `net::wifi::eapol` pour le banc iwx autonome (sans crates de chiffrement) : le banc
//! n'exerce que les reseaux ouverts ; la poignee de main WPA2 est testee dans `tools/wifi/hote`.
extern crate alloc;
use alloc::vec::Vec;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ptk { pub kck: [u8; 16], pub kek: [u8; 16], pub tk: [u8; 16] }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gtk { pub index: u8, pub cle: Vec<u8> }
#[derive(Default)]
pub struct Sortie { pub envoyer: Option<Vec<u8>>, pub ptk: Option<Ptk>, pub gtk: Option<Gtk>, pub termine: bool }
pub struct Demandeur;
impl Demandeur {
    pub fn new(_: [u8; 32], _: [u8; 6], _: [u8; 6], _: Vec<u8>, _: Vec<u8>, _: [u8; 32]) -> Self { Demandeur }
    pub fn recoit(&mut self, _: &[u8]) -> Result<Sortie, ()> { Err(()) }
}
pub fn ie_rsn_wpa2_psk() -> Vec<u8> { vec![48, 20] }
