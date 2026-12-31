// SPDX-License-Identifier: MIT OR Apache-2.0
//! `bluetoothd`, vu du noyau : le lancer, lui donner un ordre, faire ce qu'il
//! demande jusqu'a sa reponse. Tout ce qu'il dit est juge ici : une frappe ne
//! compte que pendant la connexion d'un clavier, un secret pendant celle d'une
//! enceinte, un fichier que si c'est un firmware Bluetooth.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::protocole::{de, vers, SECRET_MAX, TIC_MS, TRAMES_SBC};
use super::{choix, entree::Peripherique, pilote, transport};
use crate::drivers::{ac97, hda, xhci_active};
pub use crate::kernel::service_confine::Service;
use crate::kernel::service_confine::{texte, CHARGE_MAX};
use crate::kernel::{task, timer};

pub const PROGRAMME: &str = "/bin/bluetoothd";
pub const SECRET: &str = "bluetooth";
pub const TOMBE: &str = "Le Bluetooth s'est arr\u{ea}t\u{e9} ; il repart";
/// Delai laisse a un ordre qu'on arrete pour finir proprement.
const ARRET_MS: u64 = 3_000;

/// Ce qu'un ordre fait durer.
#[derive(Default)]
struct Cours {
    firmware: Option<(Vec<u8>, usize)>,
    peripherique: Option<Peripherique>,
    evenements: usize,
    /// Trames SBC par paquet ; 0 : pas de son.
    son: usize,
}

impl Drop for Cours {
    fn drop(&mut self) { if self.son > 0 { hda::vers_enceinte(false); } }
}

/// Donne un ordre et sert le service jusqu'a sa reponse. `garde(actif)` : faux,
/// on arrete. `Err((raison, tombe))`.
pub fn ordre(s: &mut Service, genre: u8, charge: &[u8], max_ms: u64, garde: &mut dyn FnMut(bool) -> bool) -> Result<String, (String, bool)> {
    let tombe = || (TOMBE.to_string(), true);
    transport::vide();
    if !s.dit(genre, &[charge]) { return Err(tombe()); }
    let clavier = genre == vers::CONNECTE && charge[0] != 2;
    let enceinte = genre == vers::CONNECTE && charge[0] == 2;
    let mut c = Cours::default();
    let (mut attente, mut pcm, mut actif, mut arret, mut rate) = (None, Vec::new(), false, None, false);
    let debut = timer::monotonic_ms();
    let mut tic = debut;
    loop {
        // Avant de lire : ce qu'il a dit juste avant de finir compte.
        let vivant = s.vivant();
        xhci_active::poll();
        while let Some((point, paquet, octets)) = attente.take().or_else(transport::prend) {
            if !s.dit(vers::RECU, &[&[point], &u16::to_le_bytes(paquet), &octets]) { attente = Some((point, paquet, octets)); break; }
        }
        if let Some((octets, lus)) = &mut c.firmware {
            while *lus < octets.len() {
                let fin = (*lus + CHARGE_MAX).min(octets.len());
                if !s.dit(vers::FIRMWARE, &[&octets[*lus..fin]]) { break; }
                *lus = fin;
            }
            if *lus == octets.len() && s.dit(vers::FIRMWARE_FIN, &[&[!octets.is_empty() as u8]]) { c.firmware = None; }
        }
        // Un paquet qui n'a pas sa place est saute : la musique n'attend pas.
        while c.son > 0 && hda::prend_pour_enceinte(&mut pcm, c.son * TRAMES_SBC) {
            let octets: Vec<u8> = pcm.iter().flat_map(|e| e.to_le_bytes()).collect();
            s.dit(vers::PCM, &[&octets]);
        }
        let maintenant = timer::monotonic_ms();
        if maintenant - tic >= TIC_MS && s.dit(vers::TIC, &[]) { tic = maintenant; }
        if rate && s.dit(vers::ENVOI_RATE, &[]) { rate = false; }

        s.ecoute();
        loop {
            let (genre, m) = match s.prend() {
                Ok(Some(m)) => m,
                Ok(None) => break,
                Err(()) => return Err(tombe()),
            };
            match (genre, m.as_slice()) {
                (de::COMMANDE, m) if (3..=258).contains(&m.len()) => rate |= !xhci_active::bt_envoie_commande(m),
                (de::ACL, m) => rate |= !xhci_active::bt_envoie_acl(m),
                (de::JOURNAL, m) => crate::serial_println!("BOUCHAUD_BT {}", texte(&m[..m.len().min(300)]).replace('\n', " ")),
                (de::ETAT, [etape, remarque @ ..]) => pilote::etape_atteinte(*etape, texte(&remarque[..remarque.len().min(400)])),
                (de::ACTIF, [a]) => actif = *a == 1,
                (de::RAPPORT, [g @ 0..=1, octets @ ..]) if clavier => {
                    c.evenements += c.peripherique.get_or_insert_with(Peripherique::new).injecte(*g == 1, octets);
                }
                (de::SECRET, m) if enceinte && m.len() <= SECRET_MAX => {
                    crate::serial_println!("BOUCHAUD_BT cle={}", if crate::fs::secrets::garde(SECRET, m).is_ok() { "memorisee" } else { "non-memorisee" });
                }
                (de::DEMANDE_FIRMWARE, nom) if c.firmware.is_none() => {
                    let lu = choix::firmware_permis(nom).then(|| crate::drivers::iwx::pilote::lit_firmware(&alloc::format!("/lib/firmware/intel/{}", texte(nom))));
                    c.firmware = Some((lu.flatten().unwrap_or_default(), 0));
                }
                (de::SON, [n]) if enceinte && c.son == 0 => {
                    let n = (*n as usize).clamp(1, CHARGE_MAX / (4 * TRAMES_SBC));
                    if (ac97::pret() || ac97::init()) && hda::vers_enceinte(true) { c.son = n; } else { s.dit(vers::SANS_SON, &[]); }
                }
                (de::RESULTAT, [reussi, reste @ ..]) => {
                    let mut t = texte(reste);
                    if clavier { t += &alloc::format!(" evenements_d_entree={}", c.evenements); }
                    return if *reussi == 1 { Ok(t) } else { Err((t, false)) };
                }
                _ => {
                    crate::serial_println!("BOUCHAUD_BLUETOOTHD_REFUS genre={} octets={}", genre, m.len());
                }
            }
        }
        if !vivant { return Err(tombe()); }
        match arret {
            None if !garde(actif) || maintenant - debut > max_ms => {
                s.dit(vers::ARRETE, &[]);
                arret = Some(maintenant);
            }
            Some(depuis) if maintenant - depuis > ARRET_MS => return Err(tombe()),
            _ => {}
        }
        task::sleep_ticks(timer::ms_to_ticks(1).max(1));
    }
}

