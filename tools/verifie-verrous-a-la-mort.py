#!/usr/bin/env python3
"""Un processus qui meurt rend ses verrous de fichiers, quelle que soit la mort.

Il y a deux morts : la sortie volontaire (dernier fil) et la fin imposee
(`tue_processus`, la croix d'une fenetre). La seconde oubliait les verrous :
le navigateur ferme ne pouvait plus jamais se rouvrir (« database is locked »).
"""
import re
import sys
from pathlib import Path

source = (Path(__file__).resolve().parent.parent
          / "src/kernel/process/thread/lifecycle.rs").read_text(encoding="utf-8")

APPEL = "verrous::libere_processus("


def corps(texte: str, debut: str) -> str:
    i = texte.index(debut)
    return texte[i:texte.index("\n}\n", i)]


def erreurs(texte: str) -> list[str]:
    manque = []
    if APPEL not in corps(texte, "pub fn tue_processus("):
        manque.append("tue_processus ne libere pas les verrous")
    if len(re.findall(re.escape(APPEL), texte)) < 2:
        manque.append("une des deux morts ne libere pas les verrous")
    return manque


# Temoin negatif : sans l'appel, la garde doit rougir.
assert erreurs(source.replace(APPEL, "rien(")), "garde aveugle"
trouve = erreurs(source)
for e in trouve:
    print(f"VERROUS_A_LA_MORT : {e}", file=sys.stderr)
if trouve:
    sys.exit(1)
print("verrous a la mort : les deux chemins les liberent")
