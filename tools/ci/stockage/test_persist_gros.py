#!/usr/bin/env python3
"""Sans zone disque, un fsync avec un gros fichier dans /persist ne copie rien et ne panique pas ; un sendmsg demesure est refuse."""
import argparse
import os
from pathlib import Path
import re
import subprocess

from test_barrieres import ROOT, demarre


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bootimage", type=Path)
    parser.add_argument("sortie", type=Path)
    args = parser.parse_args()
    out = args.sortie.resolve()
    (out / "scenario/bin").mkdir(parents=True, exist_ok=False)
    subprocess.run(["musl-gcc", "-O2", "-Wall", "-Werror", "-static-pie",
                    ROOT / "tools/userland/persist-gros-probe.c", "-o",
                    out / "scenario/bin/persist-gros-probe"], check=True)
    (out / "scenario/autorun").write_text("console-async off\n/bin/persist-gros-probe\n")
    disque = out / "zone.img"
    subprocess.run(["bash", ROOT / "tools/userland/mkdisk.sh", out / "scenario"], check=True,
                   env={**os.environ, "IMAGE": str(disque)}, stdout=subprocess.DEVNULL)
    # La zone est la fin de l'image : sans elle, `/persist` vit en memoire.
    sans = out / "sans-zone.img"
    sans.write_bytes(disque.read_bytes()[:-128 * 1024 * 1024])
    demarre(args.bootimage.resolve(strict=True), sans, out, "sans-zone",
            rb"PERSIST_GROS rc=(-?\d+) errno=(\d+) justes=140/140 retire=0 ecrit=1 ensuite=\1 errno=\2[\r\n]",
            b"PERSIST_GROS ")
    if not re.search(rb"SENDMSG_GROS n=(-1 errno=12|[1-9]\d* errno=0)[\r\n]", (out / "sans-zone.serial").read_bytes()):
        raise RuntimeError("sendmsg : ni refus ENOMEM, ni ecriture partielle")
    print("PERSIST_GROS_OK")


if __name__ == "__main__":
    main()
