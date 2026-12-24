#!/usr/bin/env python3
"""BOUCHAUD_ANIMATION_ANNULEE_V1 -- une animation annulee ne reclame plus d'image.

Une transition annulee n'a plus ni heure de debut ni heure courante : elle ne
finit jamais. Restee attachee a l'horloge du document, elle etait mise a jour a
chaque image et demandait a chaque fois l'image suivante : la page immobile
occupait un coeur et prenait 3 Mo/s (application Fonds d'ecran, 2026-12-24).

    prepare-animation-annulee.py <arbre-ladybird>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-animation-annulee.py <arbre-ladybird>")

MARQUE = "BOUCHAUD_ANIMATION_ANNULEE_V1"
FICHIER = Path(sys.argv[1]) / "Libraries/LibWeb/Animations/Animation.cpp"
ANCRE = ("    // Prevent unnecessary work if the animation is already finished and can't exit the finished state due to timeline\n"
         "    // changes\n")

texte = FICHIER.read_text(encoding="utf-8")
if MARQUE not in texte:
    if texte.count(ANCRE) != 1:
        raise SystemExit("animation-annulee : ancre absente ou multiple")
    texte = texte.replace(ANCRE, "    // " + MARQUE + " : sans heure ni tache en attente, l'horloge n'y change rien.\n"
                          "    if (!m_is_finished && is_idle())\n        return;\n\n" + ANCRE)
    FICHIER.write_text(texte, encoding="utf-8")
print("Animations : une animation annulee ne reclame plus d'image")
