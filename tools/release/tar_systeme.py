#!/usr/bin/env python3
"""BOUCHAUD_LIVRAISON_V1 -- archive USTAR DETERMINISTE d'un systeme assemble.

    tar_systeme.py SYSTEME SORTIE.tar [SORTIE2.tar ...]

Ordre trie, mtime 0, uid/gid 0, droits conserves : deux constructions du meme
commit donnent le meme ramdisk. Utilise par build_trigkey_ab_image.sh (slots
A/B) et par la cle USB de validation (Prepare-TrigkeyUSB.ps1) : le MEME
systeme dans les deux.
"""
import gzip
import subprocess
import sys
import tarfile
from pathlib import Path


def en_clair(brut: bytes) -> bytes:
    """L'archive d'un ramdisk de slot, compresse (zstd, ou gzip avant le
    22/12/2026) ou non. L'outil `zstd` verifie la somme de controle."""
    if brut[:4] == b"\x28\xb5\x2f\xfd":
        r = subprocess.run(["zstd", "-q", "-dc", "--long=24"], input=brut, capture_output=True)
        if r.returncode:
            raise ValueError(f"ramdisk zstd illisible : {r.stderr.decode(errors='replace').strip()}")
        return r.stdout
    return gzip.decompress(brut) if brut[:2] == b"\x1f\x8b" else brut


def archive(racine: Path, sortie: Path) -> None:
    chemins = sorted(racine.rglob("*"))
    with tarfile.open(sortie, "w", format=tarfile.USTAR_FORMAT) as a:
        for p in chemins:
            info = a.gettarinfo(str(p), arcname=str(p.relative_to(racine)))
            info.mtime = 0
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            if p.is_file():
                with p.open("rb") as f:
                    a.addfile(info, f)
            else:
                a.addfile(info)


if __name__ == "__main__":
    if len(sys.argv) < 3:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    for s in sys.argv[2:]:
        archive(Path(sys.argv[1]), Path(s))
