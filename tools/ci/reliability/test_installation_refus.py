"""Exerce la décision de production avant le calcul de la disposition A/B."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest


class Refus(unittest.TestCase):
    def test_decision(self):
        src = Path(__file__).resolve().parents[3] / "src"
        code = (src / "platform/pc/installation.rs").read_text()
        lecture = code[code.index("fn sans_table("):code.index("/// Regarde le disque")]
        installation = code[code.index("pub fn installe("):]
        decision = installation[installation.index("let etrangere = match"):
                                installation.index("let table = gpt::disposition")]
        gpt = json.dumps(str(src / "fs/gpt.rs"), ensure_ascii=False)
        programme = (f"#[allow(dead_code)] #[path={gpt}] mod gpt;\n"
                     + lecture + BANC.replace("/* decision */", decision))
        with tempfile.TemporaryDirectory() as dossier:
            exe = Path(dossier) / "refus"
            subprocess.run(["rustc", "--edition=2021", "--test", "-", "-o", exe],
                           input=programme, text=True, check=True)
            subprocess.run([exe], check=True)


BANC = r"""
extern crate alloc;
use gpt::Support;
#[derive(Debug, PartialEq)]
enum Erreur { DisqueIllisible, DisqueOccupe }
use Erreur::*;

struct DisqueInterne {
    taille_bloc: usize,
    blocs: u64,
    image: Vec<u8>,
    panne: Option<u64>,
    preparation: bool,
}
impl Support for DisqueInterne {
    fn taille_bloc(&self) -> usize { self.taille_bloc }
    fn blocs(&self) -> u64 { self.blocs }
    fn lit(&mut self, lba: u64, sortie: &mut [u8]) -> bool {
        let debut = lba as usize * self.taille_bloc;
        assert_eq!(sortie.len() % self.taille_bloc, 0);
        let fin = lba + (sortie.len() / self.taille_bloc) as u64;
        if self.panne.is_some_and(|p| (lba..fin).contains(&p)) { return false; }
        sortie.copy_from_slice(&self.image[debut..debut + sortie.len()]);
        true
    }
    fn ecrit(&mut self, lba: u64, donnees: &[u8]) -> bool {
        assert!(self.preparation, "tentative d'écriture au bloc {lba}");
        let debut = lba as usize * self.taille_bloc;
        self.image[debut..debut + donnees.len()].copy_from_slice(donnees);
        true
    }
    fn vidange(&mut self) -> bool { assert!(self.preparation); true }
}
fn vierge(taille_bloc: usize) -> DisqueInterne {
    DisqueInterne { taille_bloc, blocs: 4099, image: vec![0; taille_bloc * 4099],
                    panne: None, preparation: false }
}
fn controle(mut disque: DisqueInterne, ecrase: bool) -> Result<(), Erreur> {
    assert!(!disque.preparation);
    /* decision */
    Ok(())
}
fn table(t: usize, vide: bool) -> DisqueInterne {
    let mut d = vierge(t);
    let mut graine = 11;
    let esp = gpt::Partition::neuve(gpt::TYPE_ESP, gpt::guid_aleatoire(&mut graine),
                                   128, 1023, "EFI System Partition");
    d.preparation = true;
    gpt::ecrit_table(&mut d, gpt::guid_aleatoire(&mut graine),
                     if vide { &[] } else { std::slice::from_ref(&esp) }).unwrap();
    d.preparation = false;
    d
}
#[test]
fn refus_sans_accord() {
    for t in [512,4096] {
        assert_eq!(controle(vierge(t), false), Ok(()));
        assert_eq!(controle(table(t, false), false), Err(DisqueOccupe));
        let mut d = vierge(t);
        d.image[450] = 7;
        d.image[510..512].copy_from_slice(&[0x55,0xaa]);
        assert_eq!(controle(d, false), Err(DisqueOccupe));
        let mut d = vierge(t);
        d.image[t * 2049 + 1] = 1;
        assert_eq!(controle(d, false), Err(DisqueOccupe));
    }
}
#[test]
fn doute_meme_avec_accord() {
    for t in [512,4096] {
        for accord in [false,true] {
            assert_eq!(controle(table(t, true), accord), Err(DisqueIllisible));
            let mut d = table(t, false);
            d.image[t + 16] ^= 1; // CRC primaire, secours encore lisible
            assert_eq!(controle(d, accord), Err(DisqueIllisible));
            let mut d = table(t, false);
            d.image[2*t] ^= 1; // CRC du tableau
            assert_eq!(controle(d, accord), Err(DisqueIllisible));
            let mut d = vierge(t);
            d.panne = Some(2049);
            assert_eq!(controle(d, accord), Err(DisqueIllisible));
            let mut d = vierge(t);
            d.image[4098*t..4098*t+8].copy_from_slice(b"EFI PART");
            assert_eq!(controle(d, accord), Err(DisqueIllisible));
        }
    }
}
"""

if __name__ == "__main__":
    unittest.main()
