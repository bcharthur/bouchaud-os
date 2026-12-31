"""Rejoue le code de production sur un support sans interface d'écriture."""
import pathlib
import subprocess
import tempfile
import unittest


class Vacuite(unittest.TestCase):
    def test_support(self):
        source = (pathlib.Path(__file__).resolve().parents[2] /
                  "src/platform/pc/installation.rs").read_text()
        corps = source[source.index("fn sans_table("):source.index("/// Regarde le disque")]
        with tempfile.TemporaryDirectory() as dossier:
            binaire = pathlib.Path(dossier) / "vacuite"
            subprocess.run(["rustc", "--edition=2021", "--test", "-", "-o", binaire],
                           input=SUPPORT + corps, text=True, check=True)
            subprocess.run([binaire], check=True)


SUPPORT = r"""
extern crate alloc;
#[derive(Debug, PartialEq)]
enum Erreur { DisqueIllisible }
struct DisqueInterne {
    taille_bloc: usize,
    blocs: u64,
    marque: Option<u64>,
    panne: Option<u64>,
    prochain: u64,
    gpt: bool,
}
impl DisqueInterne {
    fn lit(&mut self, lba: u64, sortie: &mut [u8]) -> bool {
        assert_eq!(sortie.len() % self.taille_bloc, 0);
        let fin = lba + (sortie.len() / self.taille_bloc) as u64;
        assert!(fin <= self.blocs);
        self.prochain = fin;
        if self.panne.is_some_and(|p| (lba..fin).contains(&p)) { return false; }
        sortie.fill(0);
        if self.gpt && lba == 1 { sortie[..8].copy_from_slice(b"EFI PART"); }
        if let Some(p) = self.marque.filter(|p| (lba..fin).contains(p)) {
            sortie[(p-lba+1) as usize * self.taille_bloc - 1] = 1;
        }
        true
    }
}
fn disque(taille_bloc: usize) -> DisqueInterne {
    DisqueInterne { taille_bloc, blocs: 10003, marque: None, panne: None, prochain: 0, gpt: false }
}
#[test]
fn donnees_isolees() {
    for taille in [512,4096] {
        for p in [0,2047,2048,5001,10002] {
            let mut d = disque(taille);
            d.marque = Some(p);
            assert!(sans_table(&mut d).unwrap().is_some(), "bloc {p}");
        }
    }
}
#[test]
fn lecture_impossible() {
    let mut d = disque(512);
    d.panne = Some(5001);
    assert_eq!(sans_table(&mut d), Err(Erreur::DisqueIllisible));
}
#[test]
fn gpt_invalide_et_geometrie() {
    let mut d = disque(512);
    d.gpt = true;
    assert_eq!(sans_table(&mut d), Err(Erreur::DisqueIllisible));
    for taille in [0,256,513,8192] {
        assert_eq!(sans_table(&mut disque(taille)), Err(Erreur::DisqueIllisible));
    }
}
#[test]
fn tout_zero() {
    for taille in [512,4096] {
        let mut d = disque(taille);
        assert_eq!(sans_table(&mut d), Ok(None));
        assert_eq!(d.prochain,d.blocs);
    }
}
"""

if __name__ == "__main__":
    unittest.main()
