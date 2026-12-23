#!/usr/bin/env python3
"""BOUCHAUD_SAISIE_MISE_EN_PAGE_V1 -- changer la taille d'un champ ne tue plus la page.

Ladybird demande une nouvelle mise en page quand `size`, `rows` ou `cols`
change, mais par l'acces qui exige une mise en page a jour : si la page l'avait
deja perimee, l'assertion fermait l'onglet (PeerTube, 2026-12-23). On passe par
le meme acces que les images (`HTMLImageElement`) : il s'agit d'invalider.

    prepare-saisie-mise-en-page.py <arbre-ladybird>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-saisie-mise-en-page.py <arbre-ladybird>")

MARQUE = "BOUCHAUD_SAISIE_MISE_EN_PAGE_V1"
ANCIEN = "            if (auto* layout_node = this->layout_node())\n"
NOUVEAU = ("            // " + MARQUE + " : la mise en page peut deja etre perimee.\n"
           "            if (auto* layout_node = this->unsafe_layout_node())\n")

for nom in ("HTMLTextAreaElement.cpp", "HTMLInputElement.cpp"):
    fichier = Path(sys.argv[1]) / "Libraries/LibWeb/HTML" / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    if texte.count(ANCIEN) != 1:
        raise SystemExit("saisie-mise-en-page : ancre absente ou multiple dans " + nom)
    fichier.write_text(texte.replace(ANCIEN, NOUVEAU), encoding="utf-8")
print("Champs de saisie : taille changee sans exiger une mise en page a jour")
