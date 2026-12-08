//! BOUCHAUD_VIBEFS_V1 -- preuve HOTE de l'adaptation de vibe-fs.
//!
//! Le code de production (`src/fs/vibefs/borne.rs`, `src/fs/gpt.rs`) est
//! compile tel quel contre le vrai crate `vibe-fs`, au-dessus d'un disque en
//! memoire qui JOURNALISE chaque requete. Ce qui est prouve :
//!
//! 1. aucune requete ne sort de la partition : chaque secteur hors de
//!    `[premier, dernier]` garde son motif apres format, ecritures, sync,
//!    demontage et remontage, et le journal ne contient aucune adresse hors
//!    partition ;
//! 2. une requete hors bornes est refusee AVANT le disque ;
//! 3. le montage en ecriture est refuse sans vidange reelle, la lecture seule
//!    reste possible ;
//! 4. une vidange qui echoue fait echouer `sync`, et le disque garde le
//!    dernier commit ;
//! 5. le choix de la partition : unique, du bon type, sinon rien ;
//! 6. le type GPT concorde entre `gpt.rs` et `borne.rs`, et une table ecrite
//!    par `tools/ci/fabrique-disque-gpt.py --type vibefs` est reconnue.

#![allow(dead_code)]

extern crate alloc;

#[path = "../../../../src/fs/gpt.rs"]
mod gpt;
#[path = "../../../../src/fs/vibefs/borne.rs"]
mod borne;

use std::sync::Mutex;

use borne::{Candidate, Choix, Disque, Refus, VolumeBorne};
use vibe_fs::{BlockDevice, Error, FormatOptions, Fs, Kind, MountOptions, ROOT_INO};

/// Un disque en memoire qui journalise (genre, lba, secteurs).
struct DisqueMem {
    taille_bloc: usize,
    octets: Mutex<Vec<u8>>,
    journal: Mutex<Vec<(char, u64, usize)>>,
    vidange_reelle: bool,
    vidange_ok: Mutex<bool>,
}

impl DisqueMem {
    fn neuf(secteurs: u64, taille_bloc: usize, vidange_reelle: bool) -> Self {
        // Motif reconnaissable partout : ce qui n'est pas ecrit le garde.
        let octets = (0..secteurs as usize * taille_bloc).map(|i| (i % 251) as u8 ^ 0xA5).collect();
        Self {
            taille_bloc,
            octets: Mutex::new(octets),
            journal: Mutex::new(Vec::new()),
            vidange_reelle,
            vidange_ok: Mutex::new(true),
        }
    }
    fn motif(i: usize) -> u8 {
        (i % 251) as u8 ^ 0xA5
    }
}

impl Disque for &DisqueMem {
    fn taille_bloc(&self) -> usize {
        self.taille_bloc
    }
    fn blocs(&self) -> u64 {
        (self.octets.lock().unwrap().len() / self.taille_bloc) as u64
    }
    fn vidange_reelle(&self) -> bool {
        self.vidange_reelle
    }
    fn lit(&self, lba: u64, blocs: usize, sortie: &mut [u8]) -> bool {
        self.journal.lock().unwrap().push(('L', lba, blocs));
        let o = self.octets.lock().unwrap();
        let d = lba as usize * self.taille_bloc;
        let f = d + blocs * self.taille_bloc;
        if f > o.len() || sortie.len() != blocs * self.taille_bloc {
            return false;
        }
        sortie.copy_from_slice(&o[d..f]);
        true
    }
    fn ecrit(&self, lba: u64, blocs: usize, donnees: &[u8]) -> bool {
        self.journal.lock().unwrap().push(('E', lba, blocs));
        let mut o = self.octets.lock().unwrap();
        let d = lba as usize * self.taille_bloc;
        let f = d + blocs * self.taille_bloc;
        if f > o.len() || donnees.len() != blocs * self.taille_bloc {
            return false;
        }
        o[d..f].copy_from_slice(donnees);
        true
    }
    fn vidange(&self) -> bool {
        self.journal.lock().unwrap().push(('V', 0, 0));
        self.vidange_reelle && *self.vidange_ok.lock().unwrap()
    }
}

const MIB: u64 = 1 << 20;

fn opts() -> MountOptions {
    MountOptions { read_only: false, cache_bytes: 256 << 10, clock: Some(Box::new(|| 1_234_567)) }
}

/// Scenario complet a travers le volume borne ; verifie que rien n'a ete
/// touche hors de la partition.
fn scenario_borne(taille_bloc: usize) {
    let secteurs = 64 * MIB / taille_bloc as u64;
    let premier = MIB / taille_bloc as u64; // 1 Mio, comme un outil de partition
    let dernier = secteurs - 1 - MIB / taille_bloc as u64; // 1 Mio de garde a la fin
    let disque = DisqueMem::neuf(secteurs, taille_bloc, true);

    let dev = VolumeBorne::ouvre(&disque, premier, dernier, true).unwrap();
    assert_eq!(vibe_fs::probe(&dev).unwrap(), vibe_fs::Probe::Other, "motif = pas vierge");
    vibe_fs::format(&dev, &FormatOptions { uuid: 7, time: 1, ..Default::default() }).unwrap();
    let mut fs = Fs::mount(dev, opts()).unwrap();
    let notes = fs.mkdir(ROOT_INO, "notes").unwrap();
    let f = fs.create(notes, "a.txt", Kind::File).unwrap();
    fs.write_at(f, 0, b"bonjour vibe-fs").unwrap();
    fs.write_at(f, 8, b"VIBE").unwrap();
    // Un gros fichier : des extents de donnees, des requetes coalescees.
    let gros: Vec<u8> = (0..3 * MIB as usize).map(|i| (i * 7 % 256) as u8).collect();
    fs.write_file("/notes/gros.bin", &gros).unwrap();
    fs.sync().unwrap();
    let dev = fs.unmount().unwrap();
    assert_eq!(dev.hors_bornes(), 0);
    drop(dev);

    // Redemarrage : nouveau volume borne sur le meme disque.
    let dev = VolumeBorne::ouvre(&disque, premier, dernier, true).unwrap();
    let mut fs = Fs::mount(dev, opts()).unwrap();
    assert_eq!(fs.read_file("/notes/a.txt").unwrap(), b"bonjour VIBE-fs");
    assert_eq!(fs.read_file("/notes/gros.bin").unwrap(), gros);
    let rapport = fs.fsck().unwrap();
    assert!(rapport.is_clean(), "{:?}", rapport.errors);
    fs.unmount().unwrap();

    // Rien hors de la partition : ni dans le journal, ni dans les octets.
    for (genre, lba, n) in disque.journal.lock().unwrap().iter() {
        if *genre != 'V' {
            assert!(*lba >= premier && lba + *n as u64 <= dernier + 1, "{} {} {}", genre, lba, n);
        }
    }
    let o = disque.octets.lock().unwrap();
    let debut = premier as usize * taille_bloc;
    let fin = (dernier as usize + 1) * taille_bloc;
    for i in (0..debut).chain(fin..o.len()) {
        assert_eq!(o[i], DisqueMem::motif(i), "octet {} hors partition modifie", i);
    }
    assert!(disque.journal.lock().unwrap().iter().any(|(g, _, _)| *g == 'V'), "jamais vide");
}

#[test]
fn scenario_reste_dans_la_partition_512() {
    scenario_borne(512);
}

#[test]
fn scenario_reste_dans_la_partition_4096() {
    scenario_borne(4096);
}

#[test]
fn requete_hors_bornes_refusee_avant_le_disque() {
    let disque = DisqueMem::neuf(4096, 512, true);
    let dev = VolumeBorne::ouvre(&disque, 100, 199, true).unwrap();
    assert_eq!(dev.num_blocks(), 100);
    let mut tampon = vec![0u8; 1024];
    assert_eq!(dev.read_blocks(99, &mut tampon), Err(Error::Io)); // 99..101 > 100
    assert_eq!(dev.write_blocks(99, &tampon), Err(Error::Io));
    assert_eq!(dev.read_blocks(u64::MAX - 1, &mut tampon), Err(Error::Io)); // debordement
    let mut impair = vec![0u8; 700];
    assert_eq!(dev.read_blocks(0, &mut impair), Err(Error::Io)); // pas un nombre de secteurs
    assert_eq!(dev.hors_bornes(), 4);
    assert!(disque.journal.lock().unwrap().is_empty(), "une requete hors bornes a atteint le disque");
    // Le dernier secteur, lui, est permis -- et c'est 199 sur le disque.
    assert!(dev.read_blocks(98, &mut tampon).is_ok());
    assert_eq!(disque.journal.lock().unwrap()[0], ('L', 198, 2));
}

#[test]
fn partition_invalide_refusee() {
    let disque = DisqueMem::neuf(1000, 512, true);
    assert_eq!(VolumeBorne::ouvre(&disque, 0, 10, false).err(), Some(Refus::PartitionHorsDisque));
    assert_eq!(VolumeBorne::ouvre(&disque, 10, 9, false).err(), Some(Refus::PartitionHorsDisque));
    assert_eq!(VolumeBorne::ouvre(&disque, 10, 1000, false).err(), Some(Refus::PartitionHorsDisque));
    assert!(VolumeBorne::ouvre(&disque, 10, 999, false).is_ok());
    let bizarre = DisqueMem::neuf(1000, 520, true);
    assert_eq!(VolumeBorne::ouvre(&bizarre, 10, 20, false).err(), Some(Refus::TailleBlocNonGeree));
}

#[test]
fn pas_de_montage_en_ecriture_sans_vidange_reelle() {
    // Un volume formate sur un disque qui sait vider...
    let disque = DisqueMem::neuf(16 * MIB / 512, 512, true);
    let dev = VolumeBorne::ouvre(&disque, 2048, 16 * MIB / 512 - 1, true).unwrap();
    vibe_fs::format(&dev, &FormatOptions::default()).unwrap();
    let mut fs = Fs::mount(dev, opts()).unwrap();
    fs.write_file("/f", b"x").unwrap();
    fs.unmount().unwrap();
    let image = disque.octets.lock().unwrap().clone();

    // ... puis presente par un peripherique qui ne sait pas vider.
    let sans = DisqueMem::neuf(16 * MIB / 512, 512, false);
    *sans.octets.lock().unwrap() = image;
    let refus = VolumeBorne::ouvre(&sans, 2048, 16 * MIB / 512 - 1, true).err();
    assert_eq!(refus, Some(Refus::SansVidangeReelle));
    // La lecture seule reste permise, et n'ecrit rien.
    let dev = VolumeBorne::ouvre(&sans, 2048, 16 * MIB / 512 - 1, false).unwrap();
    assert!(dev.read_only());
    let mut fs = Fs::mount(dev, MountOptions { read_only: true, ..opts() }).unwrap();
    assert!(fs.is_read_only());
    assert_eq!(fs.read_file("/f").unwrap(), b"x");
    assert_eq!(fs.mkdir(ROOT_INO, "d"), Err(Error::ReadOnly));
    assert!(fs.fsck().unwrap().is_clean());
    drop(fs);
    assert!(sans.journal.lock().unwrap().iter().all(|(g, _, _)| *g == 'L'));
}

#[test]
fn vidange_echouee_fait_echouer_sync_et_garde_le_dernier_commit() {
    let secteurs = 16 * MIB / 512;
    let disque = DisqueMem::neuf(secteurs, 512, true);
    let dev = VolumeBorne::ouvre(&disque, 2048, secteurs - 1, true).unwrap();
    vibe_fs::format(&dev, &FormatOptions::default()).unwrap();
    let mut fs = Fs::mount(dev, opts()).unwrap();
    fs.write_file("/stable", b"commit 1").unwrap();
    fs.sync().unwrap();
    *disque.vidange_ok.lock().unwrap() = false;
    fs.write_file("/perdu", b"jamais durable").unwrap();
    assert_eq!(fs.sync(), Err(Error::Io));
    assert!(fs.device().vidanges_echouees() >= 1);
    drop(fs);
    *disque.vidange_ok.lock().unwrap() = true;
    // La premiere vidange a echoue : le superbloc suivant n'a pas ete ecrit.
    let dev = VolumeBorne::ouvre(&disque, 2048, secteurs - 1, true).unwrap();
    let mut fs = Fs::mount(dev, opts()).unwrap();
    assert_eq!(fs.read_file("/stable").unwrap(), b"commit 1");
    assert_eq!(fs.resolve("/perdu"), Err(Error::NotFound));
    assert!(fs.fsck().unwrap().is_clean());
}

fn c(type_guid: [u8; 16], premier: u64) -> Candidate {
    Candidate { type_guid, premier, dernier: premier + 100 }
}

#[test]
fn choix_de_la_partition() {
    let vibe = borne::TYPE_VIBEFS_OCTETS;
    let systeme = gpt::TYPE_SYSTEME_BOUCHAUD.octets();
    let esp = gpt::TYPE_ESP.octets();
    assert_eq!(borne::choisit(&[]), Err(Choix::Aucune));
    assert_eq!(borne::choisit(&[c(esp, 34), c(systeme, 200)]), Err(Choix::Aucune));
    assert_eq!(borne::choisit(&[c(esp, 34), c(vibe, 200), c(systeme, 400)]), Ok(1));
    assert_eq!(borne::choisit(&[c(vibe, 34), c(vibe, 200)]), Err(Choix::Ambigue(2)));
}

#[test]
fn le_type_gpt_concorde() {
    assert_eq!(gpt::TYPE_VIBEFS_BOUCHAUD.octets(), borne::TYPE_VIBEFS_OCTETS);
    assert_ne!(gpt::TYPE_VIBEFS_BOUCHAUD, gpt::TYPE_SYSTEME_BOUCHAUD);
}

/// Une table ecrite par l'outil INDEPENDANT du banc QEMU
/// (`fabrique-disque-gpt.py --type vibefs`, chemin dans `BO_DISQUE_VIBEFS`).
#[test]
fn table_du_banc_reconnue() {
    let Ok(chemin) = std::env::var("BO_DISQUE_VIBEFS") else {
        eprintln!("BO_DISQUE_VIBEFS absent : epreuve sautee");
        return;
    };
    struct Image(Vec<u8>);
    impl gpt::Support for Image {
        fn taille_bloc(&self) -> usize {
            512
        }
        fn blocs(&self) -> u64 {
            (self.0.len() / 512) as u64
        }
        fn lit(&mut self, lba: u64, sortie: &mut [u8]) -> bool {
            let d = lba as usize * 512;
            sortie.copy_from_slice(&self.0[d..d + sortie.len()]);
            true
        }
        fn ecrit(&mut self, _: u64, _: &[u8]) -> bool {
            false
        }
    }
    let mut image = Image(std::fs::read(chemin).unwrap());
    let (table, degradee) = gpt::lit_table(&mut image).unwrap();
    assert!(!degradee);
    let candidates: Vec<Candidate> = table
        .iter()
        .map(|p| Candidate { type_guid: p.type_guid.octets(), premier: p.premier, dernier: p.dernier })
        .collect();
    let i = borne::choisit(&candidates).unwrap();
    assert_eq!(table[i].type_guid, gpt::TYPE_VIBEFS_BOUCHAUD);
}

#[test]
fn empreinte_fnv() {
    assert_eq!(borne::fnv1a(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(borne::fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
}
