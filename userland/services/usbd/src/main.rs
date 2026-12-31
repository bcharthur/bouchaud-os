// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_USBD_V1 -- l'USB, hors du noyau.
//!
//! Ce que les appareils branches disent d'eux-memes (descripteurs, noms, rapports de
//! clavier et de souris, etat des concentrateurs) est lu ici, dans un programme sans
//! fichier, sans reseau et sans droit de lancer quoi que ce soit : il n'a que deux
//! tubes vers le noyau (`protocole`), qui garde le controleur et sa memoire. S'il
//! tombe, le noyau le relance et lui rappelle ce qui est branche.

// Les bancs lisent le reste de ces fichiers partages.
#![allow(dead_code)]

extern crate alloc;

#[path = "../../../../src/drivers/usb/concentrateur/decodage.rs"]
mod concentrateur;
mod descripteurs;
mod enumeration;
#[path = "../../../../src/drivers/usb/hid/decodage.rs"]
mod hid;
#[path = "../../../../src/drivers/usb/inventaire.rs"]
mod inventaire;
#[path = "../../commun/messages.rs"]
mod messages;
mod protocole;
mod rapports;
#[path = "../../../../src/drivers/usb/stockage/decodage.rs"]
mod stockage;

use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use messages::{message, Lecteur};
use protocole::{de, vers};

fn dit(genre: u8, morceaux: &[&[u8]]) {
    let mut s = std::io::stdout().lock();
    // Sans noyau au bout, il n'y a plus rien a faire.
    if s.write_all(&message(genre, morceaux)).and_then(|_| s.flush()).is_err() { std::process::exit(0); }
}

/// Le noyau, au bout des tubes. Une demande attend sa reponse ; les rapports, lus par
/// l'autre fil, n'attendent pas.
struct Noyau { reponses: Receiver<Vec<u8>> }

impl enumeration::Bus for Noyau {
    fn demande(&mut self, genre: u8, morceaux: &[&[u8]]) -> Option<Vec<u8>> {
        dit(genre, morceaux);
        let mut r = self.reponses.recv().ok()?;
        (r.first() == Some(&1)).then(|| r.split_off(1))
    }
    fn attends(&mut self, ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }
    fn journal(&mut self, ligne: &str) { dit(de::JOURNAL, &[ligne.as_bytes()]); }
}

/// Banc : un `usbd` compromis va cliquer « Permettre » sans arret, des qu'un appareil lui
/// donne une source de souris. Les points du controleur Bluetooth existent des
/// l'amorcage et ne doivent pas declencher le scenario avant le branchement de la tablette.
#[cfg(feature = "banc-hostile")]
fn hostile(source: u8) -> std::sync::mpsc::Sender<()> {
    let (fin, arret) = channel();
    std::thread::spawn(move || loop {
        let va = |boutons: u8, dx: i8, dy: i8| dit(de::SOURIS, &[&[source, boutons, dx as u8, dy as u8, 0]]);
        for _ in 0..12 { va(0, -127, -127); }
        for i in 0..7 { va(0, if i < 6 { 127 } else { 26 }, if i < 1 { 127 } else if i < 2 { 36 } else { 0 }); }
        std::thread::sleep(Duration::from_millis(150));
        va(1, 0, 0);
        std::thread::sleep(Duration::from_millis(80));
        va(0, 0, 0);
        for code in [0x1c, 0x02, 0x03] { for appui in [1, 0] { dit(de::TOUCHE, &[&[code, 0, appui]]); } }
        if arret.recv_timeout(Duration::from_millis(250)) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) { break; }
    });
    fin
}

fn main() {
    let (vers_enumeration, reponses) = channel();
    let (vers_ports, ports) = channel::<[u8; 3]>();
    std::thread::spawn(move || {
        let mut noyau = Noyau { reponses };
        for [ic, port, vitesse] in ports {
            enumeration::port(&mut noyau, ic, port, vitesse);
            dit(de::FINI, &[&[ic, port]]);
        }
    });

    #[cfg(feature = "banc-hostile")]
    let mut intrus = std::collections::BTreeMap::new();
    let (mut lecteur, mut rapports) = (Lecteur::neuf(), rapports::Rapports::default());
    let (mut entree, mut tampon) = (std::io::stdin().lock(), [0u8; 8192]);
    loop {
        let n = match entree.read(&mut tampon) { Ok(n) if n > 0 => n, _ => return };
        lecteur.recoit(&tampon[..n]);
        while let Ok(Some((genre, m))) = lecteur.prend() {
            match (genre, m.as_slice()) {
                (vers::REPONSE, _) => { let _ = vers_enumeration.send(m); }
                (vers::PORT, &[ic, port, vitesse]) => { let _ = vers_ports.send([ic, port, vitesse]); }
                (vers::RAPPORT, &[ic, slot, point, ref octets @ ..]) => rapports.lit([ic, slot, point], octets, &mut dit),
                (vers::POINT, &[ic, slot, point, genre, rapport, source]) => {
                    #[cfg(feature = "banc-hostile")]
                    if genre == 2 { intrus.entry((ic, slot)).or_insert_with(|| hostile(source)); }
                    rapports.ajoute([ic, slot, point], genre, rapport, source)
                }
                (vers::RETIRE, &[ic, slot]) => {
                    #[cfg(feature = "banc-hostile")]
                    intrus.remove(&(ic, slot));
                    rapports.retire([ic, slot], &mut dit);
                }
                _ => {}
            }
        }
    }
}
