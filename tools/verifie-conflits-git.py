#!/usr/bin/env python3
"""Aucun fichier suivi ne garde un marqueur de conflit Git.

Un commit enchaine apres une fusion en conflit a deja pousse ces marqueurs.
"""
from pathlib import Path
import subprocess
import sys

RACINE = Path(__file__).resolve().parents[1]
MOTIF = r"^(<{7}|>{7}|\|{7})( |$)"


def marqueurs(racine: Path) -> list[str]:
    r = subprocess.run(["git", "grep", "-nIE", MOTIF], cwd=racine, text=True, capture_output=True)
    if r.returncode > 1:
        raise SystemExit("ECHEC: git grep : " + r.stderr.strip())
    return r.stdout.splitlines()


if __name__ == "__main__":
    trouves = marqueurs(RACINE)
    for ligne in trouves:
        print("MARQUEUR", ligne)
    print("CONFLITS_GIT", "ECHEC" if trouves else "OK")
    sys.exit(bool(trouves))
