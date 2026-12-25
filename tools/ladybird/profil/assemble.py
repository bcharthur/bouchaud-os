#!/usr/bin/env python3
"""BOUCHAUD_PGO_V1 : des compteurs bruts de Nautile au profil versionne.

  1. BO_PGO=genere tools/ladybird/native-browser-final.sh   (services instrumentes ;
     il faut le paquet libclang-rt-20-dev)
  2. les faire tourner avec LLVM_PROFILE_FILE=<dossier>/%m%c.profraw : la suite
     `tools/lab/nautile/suite.html`, puis de vraies pages parcourues a la molette ;
  3. tools/ladybird/profil/assemble.py <dossier> <travail>
     -> tools/ladybird/profil/nautile.profdata.xz

`%c` (compteurs projetes dans le fichier) est indispensable : le navigateur tue ses
services sans leur laisser le temps d'ecrire. Ce mode n'enregistre pas les cibles
des appels indirects, mais les annonce ; `llvm-profdata` juge alors le fichier
tronque. Une COPIE les declare absentes ; les compteurs ne sont pas touches.
"""
import lzma
import struct
import subprocess
import sys
from pathlib import Path

MAGIE, VERSION, FICHE = 0xFF6C70726F667281, 10, 64  # LLVM 20


def sans_cibles(brut: bytes) -> bytes:
    b = bytearray(brut)
    magie, version, identite, fiches = struct.unpack_from("<4Q", b)
    if magie != MAGIE or version & 0xFFFFFFFF != VERSION:
        raise SystemExit("PROFIL_ECHEC format de profil inconnu")
    for d in range(128 + identite, 128 + identite + fiches * FICHE, FICHE):
        b[d + 40:d + 48] = bytes(8)  # adresse des valeurs
        b[d + 52:d + 58] = bytes(6)  # nombre de sites par genre
    return bytes(b)


def main() -> int:
    source, travail = map(Path, sys.argv[1:3])
    travail.mkdir(parents=True, exist_ok=True)
    copies = []
    for i, f in enumerate(sorted(source.glob("*.profraw"))):
        copies.append(travail / f"{i}.profraw")
        copies[-1].write_bytes(sans_cibles(f.read_bytes()))
    profil = travail / "nautile.profdata"
    subprocess.run(["llvm-profdata-20", "merge", "-sparse", "-o", profil, *copies], check=True)
    sortie = Path(__file__).with_name("nautile.profdata.xz")
    sortie.write_bytes(lzma.compress(profil.read_bytes(), preset=9 | lzma.PRESET_EXTREME))
    print(f"PROFIL_OK {sortie} octets={sortie.stat().st_size}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
