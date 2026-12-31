#!/usr/bin/env python3
"""Compose et signe le catalogue des applications (BOUCHAUD_CATALOGUE_V1).

  publie_catalogue.py --cle CLE.pem [--dossier catalogue]
  publie_catalogue.py --cle-rs CLE.pem > userland/apps/catalogue/src/cle.rs

`catalogue/applications.txt` dit l'auteur et le resume ; tout le reste vient des
fichiers `.bo` eux-memes : nom, version, acces demandes, taille, empreinte. Un
auteur ne peut donc pas annoncer moins que ce que son application demandera. Une
application sans signature d'editeur est refusee. Le numero monte a chaque
publication, et Catalogue refuse une liste plus ancienne que la sienne.
"""
import argparse
import hashlib
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cryptography.hazmat.primitives import serialization as s  # noqa: E402
from fabrique_release import publique_pq_de  # noqa: E402
from signe_application import MAGIE, MAGIE_PQ, OCTETS, cle_pq, publique, signe  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]


class Refus(SystemExit):
    def __init__(self, raison: str):
        super().__init__(f"CATALOGUE_REFUS {raison}")


def manifeste(contenu: bytes) -> dict[str, list[str]]:
    m = re.search(rb"api=\d+\.\d+\nnom=[^\0]*?\n(?=\0|[^a-z])", contenu)
    if not m:
        raise Refus("manifeste introuvable")
    champs: dict[str, list[str]] = {}
    for ligne in m.group().decode().splitlines():
        cle, _, valeur = ligne.partition("=")
        champs.setdefault(cle, []).append(valeur)
    return champs


def acces(m: dict[str, list[str]]) -> str:
    dit = [f"Internet ({', '.join(d.rsplit(':', 1)[0] for d in m['reseau'])})"] if "reseau" in m else []
    dit += [mot for cle, mot in (("ecoute", "votre réseau local"), ("documents", "vos documents"), ("cles", "vos clés USB")) if cle in m]
    return ", ".join(dit) or "aucun"


def fiches(dossier: Path) -> list[str]:
    lignes = []
    for bloc in (dossier / "applications.txt").read_text().split("\n\n"):
        d = dict(l.split(" ", 1) for l in bloc.splitlines() if l and not l.startswith("#"))
        if not d:
            continue
        o = (dossier / d["chemin"]).read_bytes()
        if o[-16:] not in (MAGIE, MAGIE_PQ):
            raise Refus(f"{d['chemin']} n'est pas signe par son editeur")
        m = manifeste(o)
        lignes += ["", f"nom {m['nom'][0]}", f"version {m['version'][0]}", f"auteur {d['auteur']}", f"resume {d['resume']}",
                   f"acces {acces(m)}", f"chemin {d['chemin']}", f"octets {len(o)}", f"sha512 {hashlib.sha512(o).hexdigest()}"]
    if not lignes:
        raise Refus("aucune application")
    return lignes


def numero(fichier: Path) -> int:
    m = re.search(rb"^numero (\d+)$", fichier.read_bytes(), re.M) if fichier.exists() else None
    return int(m.group(1)) if m else 0


def compose(dossier: Path) -> bytes:
    return "\n".join(["bouchaud-catalogue 1", f"numero {numero(dossier / 'catalogue.txt') + 1}", *fiches(dossier), ""]).encode()


def main() -> int:
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--cle", type=Path)
    a.add_argument("--cle-rs", type=Path)
    a.add_argument("--dossier", type=Path, default=RACINE / "catalogue")
    o = a.parse_args()
    chemin = o.cle or o.cle_rs
    if not chemin:
        a.error("--cle ou --cle-rs")
    cle = s.load_pem_private_key(chemin.read_bytes(), None)
    if o.cle_rs:
        pq = hashlib.sha512(publique_pq_de(cle_pq(chemin))).digest()[:32]
        print("// Ecrit par tools/release/publie_catalogue.py --cle-rs : les moities PUBLIQUES.\n"
              f"pub fn cle() -> Signataire {{\n    Signataire::Double(\n        {list(publique(cle))},\n        {list(pq)},\n    )\n}}")
        return 0
    cible = o.dossier / "catalogue.txt"
    texte = compose(o.dossier)
    cible.write_bytes(signe(texte, cle, cle_pq(chemin)))
    print(f"CATALOGUE_OK numero={numero(cible)} octets={cible.stat().st_size} applications={texte.count(b'nom ')}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
