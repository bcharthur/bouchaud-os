#!/usr/bin/env python3
"""Exécute le point de perte et le producteur différé du noyau en HOST.
Avec --historique, vérifie que chacun des deux scénarios distingue le driver
avant correction (75ff9956). Aucun code témoin dans l'image de production.
"""
import argparse
from pathlib import Path
import subprocess
import tempfile

RACINE = Path(__file__).resolve().parents[2]
AVANT = "75ff99566c8b364ca3d79e19a0ba6f4d3df86baf"


def source(nom, historique):
    chemin = "src/drivers/serial/" + nom + ".rs"
    if historique:
        return subprocess.check_output(["git", "show", f"{AVANT}:{chemin}"], cwd=RACINE, text=True)
    return (RACINE / chemin).read_text()


def fonction(texte, nom):
    debut = texte.index(f"fn {nom}(")
    return texte[debut:texte.index("\n}", debut) + 2]


# CPU unique, horloge déterministe et port indisponible. Les vrais anneaux,
# la prise d'ordre, la décision de perte et le code de publication sont liés.
PLATEFORME = """
mod differees;
mod arch {pub mod x86_64 {pub mod smp {pub fn cpu_index() -> usize {0}}}}
mod kernel {pub mod timer {pub fn monotonic_ns() -> u64 {1}}}
use core::sync::atomic::{AtomicU64, AtomicBool, Ordering};
use differees::Anneau;
const DIFFEREES_OCTETS: usize = 4096;
const DIFFEREE_REPERE: usize = 16;
static DIFFEREES: [Anneau<DIFFEREES_OCTETS>; 1] = [Anneau::neuf()];
static CONSOLE: Anneau<4096> = Anneau::neuf();
fn fait_place_differee(_: u64) -> bool {false}
"""
SCENARIOS = r"""
fn sorties() -> Vec<Vec<u8>> {
    let a = &DIFFEREES[0];
    let mut sorties = Vec::new();
    while let Some((t, n)) = a.premier() {
        let mut ligne = Vec::new();
        a.lis(t, DIFFEREE_REPERE, n, |m| ligne.extend_from_slice(m));
        a.retire(t, n);
        sorties.push(ligne);
    }
    sorties
}
pub fn rejoue(court: bool) {
    retiens_perte(0, b"perdue\n");
    if court {
        // Il reste 22 octets : en-tête + ligne courte tiennent, le marqueur non.
        assert!(DIFFEREES[0].range(&vec![0; DIFFEREES_OCTETS - 24]));
        emet(b"i\n");
        let lignes = sorties();
        assert_eq!(lignes.len(), 1, "COURTE_AVANT_MARQUEUR");
        emet(b"fin\n");
        let suite = sorties();
        assert!(suite[0].starts_with(b"[CONSOLE-PERTE] cpu=0 lignes=2 "));
        assert_eq!(suite[1], b"fin\n");
    } else {
        interruption_avant_commit();
        let lignes = sorties();
        assert!(lignes[0].starts_with(b"[CONSOLE-PERTE]"), "IRQ_AVANT_MARQUEUR");
        assert!(lignes[1].starts_with(b"[CONSOLE-PERTE] cpu=0 lignes=1 "));
        assert_eq!(lignes[2], b"fin\n");
    }
}
"""


def rejoue(dossier, historique):
    uart = source("uart16550", historique)
    (dossier / "differees.rs").write_text(source("differees", historique))
    fonctions = ["differe", "retiens_perte"]
    compteurs = ["LIGNES_PERDUES", "DIFFEREE_NUMERO", "LIGNES_DIFFEREES",
                 "DIFFEREES_PLACE_FAITE", "DIFFEREES_PLACE_PIRE_NS"]
    if historique:
        fonctions += ["ajoute_perte", "signale_pertes_du_coeur"]
        compteurs.append("PERTES_SIGNALEES")
        raccord = r"""
static PERTES_EN_ATTENTE: [AtomicU64; 1] = [AtomicU64::new(0)];
static IRQ: AtomicBool = AtomicBool::new(false);
fn emet(ligne: &[u8]) {
    if ligne.starts_with(b"[CONSOLE-PERTE]") && IRQ.swap(false, Ordering::SeqCst) {
        emet(b"irq\n"); // après le retrait, avant la publication dans le driver historique
    }
    signale_pertes_du_coeur();
    differe(ligne);
}
fn interruption_avant_commit() { IRQ.store(true, Ordering::SeqCst); emet(b"fin\n"); }
"""
    else:
        fonctions += ["range_differee", "publie_marqueur"]
        raccord = r"""
static PERTES_EN_ATTENTE: [differees::Pertes; 1] = [differees::Pertes::neuf()];
fn emet(ligne: &[u8]) { differe(ligne); }
fn interruption_avant_commit() {
    assert!(publie_marqueur(0, |m| {
        emet(b"irq\n"); // producteur concurrent pendant la publication
        range_differee(0, m)
    }));
    emet(b"fin\n");
}
"""
    corps = "\n".join(fonction(uart, f) for f in fonctions)
    statiques = "\n".join(f"static {c}: AtomicU64 = AtomicU64::new(0);" for c in compteurs)
    pilote = PLATEFORME + "\nmod uart {use super::*;\n" + statiques + raccord + corps + SCENARIOS
    pilote += '} fn main() {uart::rejoue(std::env::args().nth(1).unwrap() == "courte");}'
    (dossier / "main.rs").write_text(pilote)
    subprocess.run(["rustc", "--edition=2021", "-Awarnings", "main.rs", "-o", "banc"],
                   cwd=dossier, check=True)
    for scenario, diagnostic in [("irq", "IRQ_AVANT_MARQUEUR"), ("courte", "COURTE_AVANT_MARQUEUR")]:
        p = subprocess.run([dossier / "banc", scenario], capture_output=True, text=True)
        if historique and p.returncode and diagnostic in p.stderr:
            print(f"{AVANT[:8]} {scenario}: {diagnostic}")
        elif not historique and p.returncode == 0:
            print(f"driver courant {scenario}: OK")
        else:
            raise SystemExit(f"verdict inattendu ({scenario}, {p.returncode}): {p.stderr}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--historique", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temporaire:
        if args.historique:
            rejoue(Path(temporaire), True)
        rejoue(Path(temporaire), False)
