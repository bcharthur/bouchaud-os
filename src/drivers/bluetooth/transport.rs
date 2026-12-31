// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ce que le controleur Bluetooth envoie par l'USB, tel quel : `bluetoothd` le
//! recolle et le lit. Depose par le pilote xHCI, retire par `service`.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::kernel::sync::SpinLock;

const PROFONDEUR: usize = 256;

/// Un transfert : point (9 : evenements, 10 : donnees), taille de paquet, octets.
pub type Transfert = (u8, u16, Vec<u8>);

static FILE: SpinLock<(VecDeque<Transfert>, u32)> = SpinLock::new((VecDeque::new(), 0));

pub fn recu(point: u8, octets: &[u8], paquet: usize) {
    if octets.is_empty() { return; }
    let mut f = FILE.lock();
    if f.0.len() >= PROFONDEUR { f.0.pop_front(); f.1 += 1; }
    f.0.push_back((point, paquet as u16, octets.to_vec()));
}

pub fn prend() -> Option<Transfert> { FILE.lock().0.pop_front() }
pub fn vide() { FILE.lock().0.clear(); }
pub fn perdus() -> u32 { FILE.lock().1 }
