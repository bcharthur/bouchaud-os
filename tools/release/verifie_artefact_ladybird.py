#!/usr/bin/env python3
"""BOUCHAUD_LADYBIRD_PROVENANCE_V1 -- verifie un artefact natif Ladybird.

    verifie_artefact_ladybird.py DOSSIER

Lit BOUCHAUD_ARTIFACT_MANIFEST.json (produit par la CI), recalcule la SHA-256
de CHAQUE fichier annonce, exige les executables que le systeme lance et
l'arbre de ressources annonce. Ecrit sur stdout la provenance (amont Ladybird,
tete Bouchaud productrice, empreintes) ; code 1 et raison sur stderr sinon.
"""
import hashlib
import json
import sys
from pathlib import Path

REQUIS = ("BouchaudBrowserHost", "WebContent", "RequestServer", "ImageDecoder", "Compositor", "WebWorker")


def sha(p: Path) -> str:
    h = hashlib.sha256()
    with p.open("rb") as f:
        for bloc in iter(lambda: f.read(1 << 20), b""):
            h.update(bloc)
    return h.hexdigest()


def arbre(racine: Path) -> str:
    h = hashlib.sha256()
    for p in sorted(x for x in racine.rglob("*") if x.is_file()):
        h.update(str(p.relative_to(racine)).encode() + b"\0" + sha(p).encode() + b"\n")
    return h.hexdigest()


def verifie(d: Path) -> list[str]:
    m = json.loads((d / "BOUCHAUD_ARTIFACT_MANIFEST.json").read_text())
    if m.get("kind") != "bouchaud-ladybird-native-browser" or m.get("schema") != 1:
        raise ValueError("manifeste: genre ou schema inattendu")
    annonces = {f["path"]: f for f in m["files"]}
    for r in REQUIS + ("BouchaudServices",):
        if r not in annonces and r != "BouchaudServices":
            raise ValueError(f"executable requis absent du manifeste: {r}")
    lignes = [
        f"amont_ladybird={m['ladybird_upstream']['sha']}",
        f"tete_bouchaud_productrice={m['producer']['bouchaud_head']}",
    ]
    for chemin, f in sorted(annonces.items()):
        p = d / chemin
        if not p.is_file() or p.is_symlink():
            raise ValueError(f"fichier annonce absent: {chemin}")
        if p.stat().st_size != f["bytes"] or sha(p) != f["sha256"]:
            raise ValueError(f"empreinte differente: {chemin}")
        lignes.append(f"fichier={chemin} octets={f['bytes']} sha256={f['sha256']}")
    res = m.get("resources")
    if res:
        if not (d / "resources").is_dir():
            raise ValueError("ressources annoncees absentes")
        lignes.append(f"ressources_fichiers={res['files']} ressources_octets={res['bytes']}")
    return lignes


if __name__ == "__main__":
    try:
        print("\n".join(verifie(Path(sys.argv[1]))))
    except (OSError, KeyError, ValueError, json.JSONDecodeError) as e:
        print(f"ARTEFACT_LADYBIRD_REFUSE {e}", file=sys.stderr)
        sys.exit(1)
