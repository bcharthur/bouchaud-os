#!/usr/bin/env python3
"""Garde BOUCHAUD_INVENTAIRE_TIERS_V1 : l'inventaire du code tiers
(`docs/current/DEPENDENCIES_AND_LICENSES.md`) dit vrai.

 1. chaque chemin du depot cite dans le tableau existe ;
 2. chaque texte de licence cite (`THIRD_PARTY_LICENSES/...`) existe ;
 3. chaque fichier .rs d'un repertoire liste porte un `SPDX-License-Identifier` ;
 4. aucun firmware binaire n'est versionne (`.ucode`, `.sfi`, `.ddc`, `.bin` iwlwifi ou amdgpu).
Une garde permanente encode un invariant, pas le perimetre d'un commit.
"""
import re, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOC = ROOT / "docs/current/DEPENDENCIES_AND_LICENSES.md"
erreurs = []

texte = DOC.read_text(encoding="utf-8")
m = re.search(r"<!-- INVENTAIRE:DEBUT -->(.*?)<!-- INVENTAIRE:FIN -->", texte, re.S)
if not m:
    print("verifie-inventaire-tiers: marqueurs INVENTAIRE absents"); sys.exit(1)
lignes = [l for l in m.group(1).splitlines() if l.startswith("|") and not l.startswith("|---") and "Composant" not in l.split("|")[1]]
if not lignes:
    erreurs.append("tableau vide")
for l in lignes:
    cases = [c.strip() for c in l.strip().strip("|").split("|")]
    if len(cases) != 6:
        erreurs.append(f"ligne mal formee : {l[:60]}")
        continue
    nom, source, spdx, fichiers, nature, oblig = cases
    if not spdx or spdx == "?":
        erreurs.append(f"{nom} : SPDX absent")
    chemins = re.findall(r"`([^`]+)`", fichiers) if "non versionn" not in fichiers else []
    for c in chemins:
        if not (ROOT / c).exists():
            erreurs.append(f"{nom} : chemin absent : {c}")
        elif (ROOT / c).suffix == ".rs" and "SPDX-License-Identifier" not in (ROOT / c).read_text(encoding="utf-8", errors="replace")[:600]:
            erreurs.append(f"{nom} : {c} sans SPDX-License-Identifier en tete")
    for c in re.findall(r"`(THIRD_PARTY_LICENSES/[^`]+)`", oblig):
        if not (ROOT / c).exists():
            erreurs.append(f"{nom} : texte de licence absent : {c}")
    if "non versionn" in fichiers and "LicenseRef" not in spdx and "propri" not in nature:
        erreurs.append(f"{nom} : un binaire non versionne doit etre qualifie (LicenseRef, propriétaire)")

suivis = subprocess.check_output(["git", "ls-files"], cwd=ROOT, text=True).splitlines()
for f in suivis:
    if f.endswith((".ucode", ".sfi", ".ddc")) or re.search(r"(iwlwifi|amdgpu|microcode|firmware|sardine).*\.bin$", f):
        erreurs.append(f"firmware binaire versionne : {f}")

if erreurs:
    print("verifie-inventaire-tiers: ECHEC")
    for e in erreurs: print("  -", e)
    sys.exit(1)
print(f"verifie-inventaire-tiers: OK ({len(lignes)} composants, firmwares hors depot)")
