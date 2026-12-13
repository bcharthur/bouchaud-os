#!/usr/bin/env python3
"""Rendu indépendant des pictogrammes du dock. Dépendance de développement resvg-py."""
from pathlib import Path
import resvg_py

racine = Path(__file__).resolve().parents[2]
sortie = racine / "src/assets/atelier/dock"
sortie.mkdir(exist_ok=True)
for svg in sorted((racine / "assets/atelier/sources/dock").glob("*.svg")):
    for cote in (64, 104):
        png = resvg_py.svg_to_bytes(svg_string=svg.read_text(), width=cote, height=cote)
        (sortie / f"{svg.stem}-{cote}.png").write_bytes(bytes(png))
