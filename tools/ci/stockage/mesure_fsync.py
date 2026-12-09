#!/usr/bin/env python3
"""Comparaison ABBA de huit fsync sur un fichier modifié de 3 Mio + 1 octet."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess

from test_barrieres import ROOT, demarre


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidat", type=Path)
    parser.add_argument("sortie", type=Path)
    args = parser.parse_args()
    out = args.sortie.resolve()
    out.mkdir(parents=True, exist_ok=False)
    scenario = out / "scenario"
    (scenario / "bin").mkdir(parents=True)
    subprocess.run(["musl-gcc", "-O2", "-Wall", "-Werror", "-static-pie",
                    ROOT / "tools/userland/persist-repetition-probe.c", "-o",
                    scenario / "bin/persist-repetition-probe"], check=True)
    (scenario / "autorun").write_text("console-async off\n/bin/persist-repetition-probe non-aligne\n")
    source = out / "source.img"
    subprocess.run(["bash", ROOT / "tools/userland/mkdisk.sh", scenario], check=True,
                   env={**os.environ, "IMAGE": str(source)}, stdout=subprocess.DEVNULL)
    with (out / "mesures.tsv").open("x", buffering=1) as mesures:
        print("tour\tbras\tcycle\tus", file=mesures)
        for numero, bras in enumerate(("reference", "candidat", "candidat", "reference"), 1):
            nom = f"{numero}-{bras}"
            boot = out / "noyau.bin"
            image = out / "disque.img"
            shutil.copyfile(getattr(args, bras), boot)
            shutil.copyfile(source, image)
            demarre(boot, image, out, nom, rb"PERSIST_REPETITION_OK[\r\n]", b"PERSIST_REPETITION_OK")
            releves = re.findall(rb"PERSIST_REPETITION cycle=(\d+) elapsed_us=(\d+)", (out / (nom+".serial")).read_bytes())
            if [int(i) for i, _ in releves] != list(range(8)):
                raise ValueError(f"relevé incomplet: {nom}")
            for i, us in releves:
                print(numero, bras, int(i), int(us), sep="\t", file=mesures)


if __name__ == "__main__":
    main()
