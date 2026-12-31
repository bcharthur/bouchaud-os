#!/usr/bin/env python3
"""Exercer le Terminal graphique avec l'image BIOS LAB et le stage du banc run.sh.

Le succès du processus Java atteste les assertions de PtyRR. Vérifier en plus
le SHA affiché dans git.png. Ce banc ne navigue pas dans la fenêtre de l'IDE.
"""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

CI = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(CI))
from qemu_gestes import Moniteur, bouge


def saisir(mon, texte):
    azerty = {"/": "shift-dot", ".": "shift-comma", " ": "spc", "a": "q",
              "m": "semicolon", "-": "6", "A": "shift-q", "C": "shift-c",
              "H": "shift-h", "E": "shift-e", "D": "shift-d", "\n": "ret"}
    for c in texte + "\n":
        mon.cmd(f"sendkey {azerty.get(c, c)} 55")
        time.sleep(0.13)


def parcours(vm, sortie):
    def attendre(motif, delai):
        fin = time.monotonic() + delai
        while vm.poll() is None and time.monotonic() < fin:
            if (sortie / "serie.log").exists():
                s = (sortie / "serie.log").read_bytes()
                if re.search(rb"KERNEL PANIC|panicked at|PROCESS_FAULT pid=", s):
                    raise SystemExit("Faute, consulter serie.log")
                if motif(s):
                    return
            time.sleep(0.3)
        raise SystemExit("Arrêt ou expiration, consulter serie.log")

    attendre(lambda s: b"BOUCHAUD_ATELIER_FENETRE_OUVERTE titre=Bouchaud Commande" in s, 60)
    time.sleep(2)
    mon = Moniteur(str(sortie / "mon.sock"))
    bouge(mon, -4000, -4000)
    bouge(mon, 92, 46)
    time.sleep(0.3)
    mon.cmd("mouse_button 1")
    time.sleep(0.25)
    mon.cmd("mouse_button 0")
    time.sleep(1)

    commandes = [
        ("java", "exec /bin/sh /usr/share/bouchaud/pty/test.sh", 0),
        ("git", "exec /usr/bin/git -C /home/atelier/projet rev-parse HEAD", 0),
        ("erreur", "exec /usr/bin/git badcmd", 1),
    ]
    for n, (nom, cmd, attendu) in enumerate(commandes, 1):
        saisir(mon, cmd)
        def termine(s):
            codes = re.findall(rb"TERMINAL_EXEC_FIN pid=\d+ code=(-?\d+)", s)
            if len(codes) < n:
                return False
            if len(codes) != n or int(codes[-1]) != attendu:
                mon.cmd("screendump echec.png -f png")
                raise SystemExit(f"Échec de {nom}, codes {codes}")
            return True

        attendre(termine, 210 if n == 1 else 15)
        time.sleep(1)
        mon.cmd(f"screendump {nom}.png -f png")
        image = sortie / (nom + ".png")
        if not image.is_file() or image.stat().st_size == 0:
            raise SystemExit("Capture manquante")
        print("TERMINAL_CAPTURE_A_INSPECTER", image, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("boot", type=Path, help="bootimage BIOS compilée avec BO_RR_INDEX")
    parser.add_argument("stage", type=Path, help="sous-répertoire scen issu de run.sh")
    parser.add_argument("sortie", type=Path, help="nouveau répertoire de résultats")
    args = parser.parse_args()
    os.umask(0o077)
    out = args.sortie.resolve()
    out.mkdir()
    scen = out / "scen"
    shutil.copytree(args.stage, scen, ignore=shutil.ignore_patterns("autorun"))
    subprocess.run([str(CI.parent / "release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True)
    (scen / "autorun").write_text("console-async off\nifup\nexport BO_ATELIER_OUVRE=0\ndesktop\n")
    with (out / "image.log").open("w") as log:
        subprocess.run([CI.parent / "userland/mkdisk.sh", scen], check=True,
                       stdout=log, env=dict(os.environ, TMPDIR=str(out), IMAGE=str(out / "gui.img")))
    with subprocess.Popen([
        "qemu-system-x86_64", "-accel", "kvm", "-cpu", "host", "-smp", "2",
        "-m", "6144", "-display", "none", "-nic", "user,model=e1000", "-no-reboot",
        "-drive", f"format=raw,snapshot=on,file={args.boot.resolve()}",
        "-drive", "format=raw,file=gui.img", "-serial", "file:serie.log",
        "-monitor", "unix:mon.sock,server=on,wait=off"], cwd=out) as vm:
        try:
            parcours(vm, out)
        finally:
            vm.terminate()


if __name__ == "__main__":
    main()
