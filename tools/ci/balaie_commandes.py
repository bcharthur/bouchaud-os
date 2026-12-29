#!/usr/bin/env python3
"""Aucune commande du terminal n'arrete la machine (BOUCHAUD_COMMANDES_BALAYEES_V1).

    tools/ci/balaie_commandes.py --boot BOOTIMAGE [--sortie DOSSIER] [--accel kvm]

Chaque commande interne du registre `INTERNES` est lancee avec des arguments
absents, justes, faux et demesures, depuis l'autorun d'une vraie machine. Une
panique ou un silence de 40 s est note, puis la suite reprend au demarrage
suivant : un seul passage donne la liste entiere. Une commande nouvelle est
essayee d'office ; en retirer une demande une raison dans `HORS`.

Sortie : BALAYAGE_OK, ou BALAYAGE_ECHEC et les commandes fautives (code 1).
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
HORS = {
    "elles arretent la machine, c'est leur role": "halt exit reboot poweroff shutdown logout panic-test breakpoint",
    "elles ouvrent un ecran ou attendent une personne":
        "desktop gui gui-surface installer nano edit su passwd session launch rustrover useradd userdel pybrowser",
    "elles injectent une panne ou occupent la machine expres":
        "usbfault compta-injection serie-banc-attend serie-detenteur-suspendu serie-dormeur-masque serie-lente "
        "serie-minuteur-perdu serie-rafale-masquee serie-verrou-suspendu ordo-cession ordo-rejet-injecte "
        "ordo-variante reveil-precis sched-latence safe-mode banc-present banc-trame continuation-banc "
        "contexte-banc netbanc-dhcp netbanc-rx alloctest",
    "elle mesure le reseau pendant une duree fixe": "netdiag",
}
LISENT_LE_CLAVIER = {"python", "python3", "cat", "grep"}  # sans argument seulement
FORMES = ["", "/essai/f.txt", "/essai", "/absent", "-x", "99999999999999999999",
          "/essai/f.txt /essai/g.txt", '"" ""', "-1 -1", "5"]
SILENCE_S = 40
LOT = 250


def commandes() -> list[str]:
    source = (RACINE / "src/shell/mod.rs").read_text(encoding="utf-8")
    bloc = re.search(r"pub const INTERNES: &\[&str\] = &\[(.*?)\];", source, re.S)
    if not bloc:
        sys.exit("balayage : registre INTERNES introuvable")
    hors = {nom for noms in HORS.values() for nom in noms.split()}
    toutes = re.findall(r'"([^"]+)"', bloc.group(1))
    if inconnues := hors - set(toutes):
        sys.exit(f"balayage : exclusions sans commande : {sorted(inconnues)}")
    return [c for c in toutes if c not in hors]


def passe(o, lot: list[str], numero: int) -> tuple[int, str | None]:
    """Joue `lot` ; rend le rang de la derniere commande lancee et sa panne."""
    scen = o.sortie / "scen"
    shutil.rmtree(scen, ignore_errors=True)
    (scen / "essai").mkdir(parents=True)
    # Les fichiers sont reposes a chaque fois : `rm` et `mv` font partie du lot.
    (scen / "autorun").write_text("".join(
        f"mkdir /essai\nwrite /essai/f.txt bonjour\nwrite /essai/g.txt salut\necho BALAI_{i}\n{c}\ncd /\n"
        for i, c in enumerate(lot)) + "echo BALAI_FIN\n")
    disque, journal = o.sortie / "disque.img", o.sortie / f"serie-{numero:03d}.log"
    subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland", check=True,
                   env=dict(os.environ, IMAGE=str(disque)), stdout=subprocess.DEVNULL)
    journal.write_bytes(b"")
    accel = ["-enable-kvm", "-cpu", "host"] if o.accel == "kvm" else ["-cpu", "max"]
    vm = subprocess.Popen(["qemu-system-x86_64", *accel, "-m", "2048", "-smp", "4", "-display", "none", "-no-reboot",
                           "-drive", f"format=raw,snapshot=on,file={o.boot}", "-drive", f"format=raw,file={disque}",
                           "-serial", f"file:{journal}"])
    rang, depuis = 0, time.monotonic()
    try:
        while True:
            time.sleep(1)
            texte = re.sub(rb"\x1b\[[0-9;]*m", b"", journal.read_bytes()).decode("utf-8", "replace")
            if vus := re.findall(r"\] BALAI_(\d+)", texte):
                if int(vus[-1]) != rang:
                    rang, depuis = int(vus[-1]), time.monotonic()
            if re.search(r"KERNEL PANIC|DOUBLE FAULT", texte):
                raison = re.search(r"panicked at[^\n]*\n[^\n]*", texte)
                return rang, "PANIQUE " + (raison.group(0).replace("\n", " | ") if raison else "")
            if "] BALAI_FIN" in texte:
                return rang, None
            if vm.poll() is not None:
                return rang, "ARRET de la machine"
            if time.monotonic() - depuis > SILENCE_S * (1 if o.accel == "kvm" else 4):
                return rang, "SILENCE"
    finally:
        vm.kill()
        vm.wait()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--boot", type=Path, required=True)
    ap.add_argument("--sortie", type=Path, default=RACINE / "target/balayage")
    ap.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    ap.add_argument("--seulement", nargs="*", help="n'essayer que ces commandes")
    o = ap.parse_args()
    o.boot, o.sortie = o.boot.resolve(), o.sortie.resolve()
    noms = o.seulement or commandes()
    essais = [f"{c} {f}".strip() for c in noms for f in FORMES if f or c not in LISENT_LE_CLAVIER]
    fautes, fait, numero = [], 0, 0
    while fait < len(essais):
        lot = essais[fait:fait + LOT]
        rang, panne = passe(o, lot, numero)
        numero += 1
        if panne is None:
            fait += len(lot)
            continue
        fautes.append(lot[rang])
        print(f"  ECHEC   {lot[rang]} : {panne[:300]}", flush=True)
        fait += rang + 1
    print(f"BALAYAGE commandes={len(noms)} essais={len(essais)} fautes={len(fautes)}")
    print("BALAYAGE_ECHEC" if fautes else "BALAYAGE_OK")
    return 1 if fautes else 0


if __name__ == "__main__":
    sys.exit(main())
