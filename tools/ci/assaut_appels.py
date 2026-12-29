#!/usr/bin/env python3
"""Aucun programme n'arrete la machine par ses appels systeme (BOUCHAUD_ASSAUT_APPELS_V1).

    tools/ci/assaut_appels.py --boot BOOTIMAGE [--manches 1500] [--ensemble 4] [--accel kvm]
    tools/ci/assaut_appels.py --boot BOOTIMAGE --rejoue GRAINE     # chaque appel ecrit avant d'etre lance

`--famille fichiers` : programmes aux en-tetes abimes. `--famille cadres` : cadres de
signal, gestionnaires et piles absurdes.

Lance `tools/userland/assaut.c` dans une vraie machine. Panique, machine muette
ou processus impossible a tuer : la graine est notee et la suite reprend a la
graine suivante sur une machine neuve.

Sortie : ASSAUT_OK, ou ASSAUT_ECHEC et les graines fautives (code 1).
Niveau de preuve : QEMU.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
SILENCE_S = 40


def passe(o, graine: int, manches: int, bavard: bool) -> tuple[int, str | None, str]:
    """Rend la derniere graine lancee, sa panne, et le bilan du programme."""
    scen = o.sortie / "scen"
    shutil.rmtree(scen, ignore_errors=True)
    (scen / "bin").mkdir(parents=True)
    programme = f"/bin/assaut-{o.famille}"
    shutil.copy(o.sortie / "assaut", scen / programme[1:])
    (scen / "autorun").write_text(f"{programme} {graine} {manches} {o.appels} {1 if bavard else o.ensemble}{' -v' if bavard else ''}\n")
    disque, journal = o.sortie / "disque.img", o.sortie / f"serie-{graine}.log"
    subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland", check=True,
                   env=dict(os.environ, IMAGE=str(disque)), stdout=subprocess.DEVNULL)
    journal.write_bytes(b"")
    accel = ["-enable-kvm", "-cpu", "host"] if o.accel == "kvm" else ["-cpu", "max"]
    vm = subprocess.Popen(["qemu-system-x86_64", *accel, "-m", "2048", "-smp", str(o.smp), "-display", "none", "-no-reboot",
                           "-drive", f"format=raw,snapshot=on,file={o.boot}", "-drive", f"format=raw,file={disque}",
                           "-serial", f"file:{journal}"])
    vue, depuis = graine, time.monotonic()
    try:
        while True:
            time.sleep(1)
            texte = re.sub(rb"\x1b\[[0-9;]*m", b"", journal.read_bytes()).decode("utf-8", "replace")
            if (vues := re.findall(r"ASSAUT_MANCHE graine=(\d+)", texte)) and int(vues[-1]) != vue:
                vue, depuis = int(vues[-1]), time.monotonic()
            if re.search(r"KERNEL PANIC|DOUBLE FAULT|panicked at src", texte):
                time.sleep(1)
                raison = re.search(r"panicked at[^\n]*\n[^\n]*", texte)
                return vue, "PANIQUE " + (raison.group(0).replace("\n", " | ") if raison else ""), ""
            if fin := re.search(r"ASSAUT_FIN[^\n]*", texte):
                intuables = re.findall(r"ASSAUT_INTUABLE graine=(\d+)", texte)
                return vue, f"INTUABLE graines={','.join(intuables)}" if intuables else None, fin.group(0)
            if vm.poll() is not None:
                return vue, "ARRET de la machine", ""
            if time.monotonic() - depuis > SILENCE_S * (1 if o.accel == "kvm" else 4):
                return vue, "SILENCE", ""
    finally:
        vm.kill()
        vm.wait()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--boot", type=Path, required=True)
    ap.add_argument("--sortie", type=Path, default=RACINE / "target/assaut")
    ap.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    ap.add_argument("--smp", type=int, default=4)
    ap.add_argument("--graine", type=int, default=1)
    ap.add_argument("--manches", type=int, default=1500)
    ap.add_argument("--appels", type=int, default=400)
    ap.add_argument("--ensemble", type=int, default=1, help="manches simultanees : courses entre coeurs")
    ap.add_argument("--famille", choices=("appels", "fichiers", "cadres"), default="appels",
                    help="appels au hasard, programmes au format abime, registres absurdes")
    ap.add_argument("--rejoue", type=int, help="une seule graine, chaque appel ecrit au journal")
    o = ap.parse_args()
    o.boot, o.sortie = o.boot.resolve(), o.sortie.resolve()
    o.sortie.mkdir(parents=True, exist_ok=True)
    subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(o.sortie / "assaut"),
                    str(RACINE / "tools/userland/assaut.c")], check=True)
    graine, reste = (o.rejoue, 1) if o.rejoue is not None else (o.graine, o.manches)
    fin, fautes = graine + reste, 0
    while graine < fin:
        # Une machine neuve toutes les 500 manches : une panne reste rejouable.
        vue, panne, bilan = passe(o, graine, min(500, fin - graine), o.rejoue is not None)
        if bilan:
            print(f"  {bilan}", flush=True)
        if panne:
            fautes += 1
            print(f"  ECHEC   graine={vue} : {panne[:300]}", flush=True)
        graine = vue + o.ensemble
    print(f"ASSAUT manches={reste} appels={reste * o.appels} fautes={fautes}")
    print("ASSAUT_ECHEC" if fautes else "ASSAUT_OK")
    return 1 if fautes else 0


if __name__ == "__main__":
    sys.exit(main())
