#!/usr/bin/env python3
"""Compte les lignes et octets bruts des producteurs série observés."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re

TAGS = (b"M9_RS_START_RECU", b"M9_RS_STATE", b"[LB:FRAME]")
ANSI = re.compile(rb"\x1b\[[0-9;]*m")
HEURE = re.compile(rb"\[(\d\d):(\d\d):(\d\d)\]")


def analyse(path):
    lignes = path.read_bytes().splitlines(keepends=True)
    compte, octets, secondes = Counter(), Counter(), {}
    for ligne in lignes:
        clair = ANSI.sub(b"", ligne)
        heure = HEURE.search(clair)
        for tag in TAGS:
            if tag in clair:
                nom = tag.decode()
                compte[nom] += 1
                octets[nom] += len(ligne)
                if heure:
                    h, m, s = map(int, heure.groups())
                    secondes.setdefault(nom, []).append(h * 3600 + m * 60 + s)
                break
    total = sum(map(len, lignes))
    valeurs = {}
    for tag in TAGS:
        nom = tag.decode()
        temps = secondes.get(nom, [])
        # Durée observable dans la journée, avec passage éventuel de minuit.
        duree = 0
        for a, b in zip(temps, temps[1:]):
            duree += (b - a) % 86400
        valeurs[nom] = {
            "evenements": compte[nom], "octets_bruts": octets[nom],
            "part_octets_pct": round(octets[nom] * 100 / total, 2) if total else None,
            "duree_observee_s": duree if len(temps) > 1 else None,
            "evenements_par_s": round(compte[nom] / duree, 3) if duree else None,
        }
    return {"octets_bruts": total, "lignes": len(lignes), "producteurs": valeurs}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("journal", type=Path)
    args = parser.parse_args()
    print(json.dumps(analyse(args.journal), ensure_ascii=False, indent=2))
