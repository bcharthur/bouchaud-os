//! Lecture du noyau dans le volume FAT16 d'un slot (`src/fs/fat16.rs`).
//!
//! Le volume d'essai est fabrique par `mkfs.fat` et `mcopy`, qui ne partagent
//! aucune ligne avec le lecteur. `BO_SLOT` et `BO_SLOT_NOYAU` ajoutent la preuve
//! sur une vraie image de slot.
extern crate alloc;
#[path = "../../src/fs/gpt.rs"]
#[allow(dead_code)]
mod gpt;
#[path = "../../src/fs/fat16.rs"]
mod fat16;
use fat16::{lit_fichier, Refus};
use gpt::Support;
use std::process::Command;

struct Image(Vec<u8>);
impl Support for Image {
    fn taille_bloc(&self) -> usize { 512 }
    fn blocs(&self) -> u64 { self.0.len() as u64 / 512 }
    fn lit(&mut self, lba: u64, s: &mut [u8]) -> bool {
        let d = lba as usize * 512;
        match self.0.get(d..d + s.len()) { Some(o) => { s.copy_from_slice(o); true } None => false }
    }
    fn ecrit(&mut self, _: u64, _: &[u8]) -> bool { panic!("le lecteur n'ecrit jamais") }
}
const NOM: &str = "kernel-x86_64";
fn lit(i: &mut Image, nom: &str) -> Result<Vec<u8>, Refus> { let b = i.blocs(); lit_fichier(i, 0, b, nom, 64 << 20) }
fn donnees(n: usize) -> Vec<u8> { (0..n).map(|i| (i * 7 + i / 251) as u8).collect() }

/// 32 Mio en FAT16, un voisin efface pour que le noyau soit en morceaux.
fn volume(nom: &str, contenu: &[u8]) -> Image {
    let d = std::env::temp_dir().join(format!("bo-fat16-{}-{nom}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let (v, f, g) = (d.join("v"), d.join("f"), d.join("g"));
    std::fs::write(&v, vec![0u8; 32 << 20]).unwrap();
    std::fs::write(&f, contenu).unwrap();
    std::fs::write(&g, donnees(9000)).unwrap();
    let fait = |c: &mut Command| assert!(c.status().expect("mkfs.fat et mtools sont requis").success());
    fait(Command::new("mkfs.fat").args(["-F", "16", "-s", "4"]).arg(&v).stdout(std::process::Stdio::null()));
    let copie = |src: &std::path::Path, vers: &str| fait(Command::new("mcopy").arg("-i").arg(&v).arg(src).arg(format!("::{vers}")));
    copie(&g, "premier.bin"); copie(&g, "boot-voisin.json");
    fait(Command::new("mdel").arg("-i").arg(&v).arg("::premier.bin"));
    copie(&f, NOM);
    let i = Image(std::fs::read(&v).unwrap());
    std::fs::remove_dir_all(&d).unwrap();
    i
}

#[test]
fn le_noyau_se_relit_a_l_octet() {
    for (k, n) in [0usize, 1, 2048, 2049, 3_000_000].into_iter().enumerate() {
        let c = donnees(n);
        assert_eq!(lit(&mut volume(&format!("n{k}"), &c), NOM).unwrap(), c, "{n} octets");
    }
}
#[test]
fn un_nom_absent_ou_approchant_est_refuse() {
    let mut i = volume("absent", &donnees(5000));
    for n in ["kernel-x86_65", "KERNEL-X", "kernel", ""] { assert_eq!(lit(&mut i, n), Err(Refus::Absent), "{n}"); }
}
#[test]
fn la_taille_maximale_est_tenue() {
    let mut i = volume("max", &donnees(5000));
    let b = i.blocs();
    assert_eq!(lit_fichier(&mut i, 0, b, NOM, 4999), Err(Refus::TropGros));
    assert_eq!(lit_fichier(&mut i, 0, b - 1, NOM, 5000), Err(Refus::PasFat16), "volume plus grand que sa partition");
}
#[test]
fn une_chaine_coupee_est_refusee() {
    let mut i = volume("chaine", &donnees(3_000_000));
    let res = u16::from_le_bytes([i.0[14], i.0[15]]) as usize * 512;
    // Tout amas au-dela du centieme devient libre : la chaine s'y arrete.
    for o in &mut i.0[res + 200..res + 8000] { *o = 0; }
    assert_eq!(lit(&mut i, NOM), Err(Refus::Chaine));
}
#[test]
fn aucun_en_tete_abime_ne_fait_paniquer() {
    let i = volume("abime", &donnees(5000));
    for o in 11..40 { for v in [0u8, 1, 3, 0x7F, 0x80, 0xFF] {
        let mut a = Image(i.0.clone()); a.0[o] = v; let _ = lit(&mut a, NOM);
    } }
    assert_eq!(lit(&mut Image(vec![0; 1 << 20]), NOM), Err(Refus::PasFat16));
}
#[test]
fn le_noyau_d_un_vrai_slot() {
    let (Ok(s), Ok(n)) = (std::env::var("BO_SLOT"), std::env::var("BO_SLOT_NOYAU")) else { return };
    assert!(lit(&mut Image(std::fs::read(s).unwrap()), NOM).unwrap() == std::fs::read(n).unwrap());
}
