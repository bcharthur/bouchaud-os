#!/usr/bin/env python3
"""USTAR de développement en mémoire. Seul l'index entre dans le noyau LAB signé."""
import argparse
import concurrent.futures
import gzip
import hashlib
import ipaddress
from pathlib import Path
import struct
import tarfile
import tempfile

BLOC = 8 << 20
MAX = 2 << 30
PREFIXES = ("opt/rustrover/", "usr/lib/", "usr/share/", "etc/fonts/")
# Le chargeur musl du système fournit déjà libc. Une seconde copie
# matérialisée sous /lib peut être chargée par le compositeur de Ladybird.
FICHIERS = {"bin/sh", "bin/busybox", "usr/bin/Xvfb",
            "usr/bin/git", "usr/bin/codex", "usr/libexec/git-core/git-remote-https",
            "usr/bin/xkbcomp", "usr/bin/fc-cache", "rustrover.args"}
JAVA = "usr/lib/jvm/java-25-openjdk/"


def construit(stage, miroir, index, ip, port):
    if not 0 < port <= 65535:
        raise ValueError("port invalide")
    for chemin in ("rustrover.args", "usr/bin/Xvfb", JAVA + "bin/java",
                   JAVA + "lib/libawt_xawt.so", JAVA + "lib/security/cacerts",
                   "opt/rustrover/product-info.json"):
        if not (stage / chemin).is_file():
            raise ValueError("fichier absent " + chemin)
    miroir.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryFile(dir=index.parent) as tmp:
        with tarfile.open(fileobj=tmp, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for src in sorted(stage.rglob("*")):
                nom = src.relative_to(stage).as_posix()
                if src.is_symlink():
                    raise ValueError("matérialiser le lien " + nom)
                if not (nom.startswith(PREFIXES) or nom in FICHIERS):
                    continue
                if not src.is_file():
                    continue
                info = tarfile.TarInfo(nom)
                info.size = src.stat().st_size
                info.mode = 0o755 if src.stat().st_mode & 0o111 else 0o644
                with src.open("rb") as f:
                    tar.addfile(info, f)
        taille = tmp.tell()
        if not 0 < taille <= MAX:
            raise ValueError(f"volume hors limites {taille}")
        tmp.seek(0)

        def encode(brut):
            comp = gzip.compress(brut, compresslevel=3, mtime=0)
            h = hashlib.sha256(comp).digest()
            p = miroir / (h.hex() + ".gz")
            if not p.exists():
                with p.open("xb") as f:
                    f.write(comp)
            elif p.read_bytes() != comp:
                raise ValueError("conflit de contenu")
            return struct.pack(">I", len(comp)) + h

        entete = struct.pack(">4sHI", ip.packed, port, taille)
        with concurrent.futures.ThreadPoolExecutor(5) as pool:
            blocs = []
            while lot := [data for _ in range(5) if (data := tmp.read(BLOC))]:
                blocs.extend(pool.map(encode, lot))
    contenu = entete + b"".join(blocs)
    with index.open("xb") as f:
        f.write(contenu)
    print(f"VOLUME_RR octets={taille} blocs={len(blocs)} index_sha256={hashlib.sha256(contenu).hexdigest()}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for nom in ("stage", "miroir", "index"):
        p.add_argument(nom, type=Path)
    p.add_argument("ip", type=ipaddress.IPv4Address)
    p.add_argument("--port", type=int, default=8765)
    construit(**vars(p.parse_args()))
