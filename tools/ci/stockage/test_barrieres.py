#!/usr/bin/env python3
"""Injecte des EIO sur le disque ATA virtuel et redémarre sur ses octets durables."""
import argparse
import contextlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[3]


def attend(process, condition, secondes=150, fin_normale=False):
    limite = time.monotonic() + secondes
    while process.poll() is None and time.monotonic() < limite:
        if condition():
            return
        time.sleep(0.1)
    if not (fin_normale and process.poll() == 0 and condition()):
        raise RuntimeError(f"attente expirée ou processus arrêté ({process.poll()})")


@contextlib.contextmanager
def lance(cmd, journal):
    with journal.open("wb") as log, subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT) as process:
        try:
            yield process
        finally:
            if process.poll() is None:
                process.kill()
            process.wait()


def demarre(boot, disque, dossier, nom, attendu, repere):
    serie = dossier / (nom + ".serial")
    serie.touch(exist_ok=False)
    def verdict():
        texte = serie.read_bytes().replace(b"\r\n", b"\n")
        if re.search(rb"BARRIERE_ECHEC|KERNEL PANIC|panicked at", texte):
            raise RuntimeError(f"échec invité dans {serie}")
        ligne = re.search(repere + rb"[^\n]*\n", texte)
        if ligne and not re.fullmatch(attendu, ligne.group()):
            raise RuntimeError(f"résultat inattendu dans {serie}: {ligne.group()!r}")
        return ligne is not None
    with lance(["qemu-system-x86_64", "-accel", "tcg", "-cpu", "max", "-smp", "2",
                "-m", "1024", "-display", "none", "-no-reboot", "-serial", "file:" + str(serie),
                "-drive", f"format=raw,file={boot}",
                "-drive", f"format=raw,file={disque},cache=writeback,werror=report,rerror=report"],
               dossier / (nom + ".qemu")) as qemu:
        attend(qemu, verdict, fin_normale=True)
    print(nom, re.search(attendu, serie.read_bytes()).group().decode().strip(), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bootimage", type=Path)
    parser.add_argument("sortie", type=Path)
    args = parser.parse_args()
    out = args.sortie.resolve()
    out.mkdir(parents=True, exist_ok=False)
    boot = out / "noyau.bin"
    shutil.copyfile(args.bootimage.resolve(strict=True), boot)
    scenario = out / "scenario"
    (scenario / "bin").mkdir(parents=True)
    subprocess.run(["musl-gcc", "-O2", "-Wall", "-Werror", "-static-pie",
                    ROOT / "tools/userland/persist-barrieres-probe.c", "-o",
                    scenario / "bin/persist-barrieres-probe"], check=True)
    (scenario / "autorun").write_text("console-async off\n/bin/persist-barrieres-probe\n")
    base = out / "temoin.img"
    subprocess.run(["bash", ROOT / "tools/userland/mkdisk.sh", scenario], check=True,
                   env={**os.environ, "IMAGE": str(base)}, stdout=subprocess.DEVNULL)
    demarre(boot, base, out, "preparation", rb"BARRIERE_FSYNC version=0 rc=0 errno=0[\r\n]", b"BARRIERE_FSYNC ")
    for point in ("aucune", "ecriture-contenu", "barriere-contenu", "ecriture-superbloc", "barriere-superbloc"):
        dossier = out / point
        dossier.mkdir()
        image = dossier / "disque.img"
        shutil.copyfile(base, image)
        journal = dossier / "nbdkit.log"
        with tempfile.TemporaryDirectory(prefix="bo-nbd-") as tmp:
            sock = Path(tmp) / "disque"
            cmd = [os.getenv("NBDKIT", "nbdkit"), "-f", "-U", str(sock), os.getenv("NBDKIT_PYTHON", "python"),
                   str(Path(__file__).with_name("disque_barrieres.py")), "image=" + str(image), "faute=" + point]
            with lance(cmd, journal) as serveur:
                attend(serveur, sock.exists, 15)
                attendu = b"0 errno=0" if point == "aucune" else b"-1 errno=5"
                demarre(boot, "nbd:unix:" + str(sock), dossier, "injection", rb"BARRIERE_FSYNC version=1 rc=" + attendu + rb"[\r\n]", b"BARRIERE_FSYNC ")
        trace = journal.read_text()
        ecritures_durables = re.findall(r"^DISQUE_DURABLE (contenu|superbloc)$", trace, re.M)
        phases = ["contenu", "superbloc"] if point == "aucune" else (
            ["contenu"] if point.endswith("superbloc") else []
        )
        if ecritures_durables != phases:
            raise RuntimeError(f"ordre des barrières incorrect dans {journal}: {ecritures_durables}")
        if point != "aucune" and "DISQUE_EIO " + point not in trace:
            raise RuntimeError(f"injection absente de {journal}")
        version = b"1" if point == "aucune" else b"0"
        demarre(boot, image, dossier, "relecture", rb"BARRIERE_RELUE version=" + version + rb" octets=8197[\r\n]", b"BARRIERE_RELUE ")
        print(f"BARRIERE_OK phase={point}", flush=True)


if __name__ == "__main__":
    main()
