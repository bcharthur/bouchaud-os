#!/usr/bin/env python3
"""Repetition KVM du bureau en direct (BOUCHAUD_LAB_VUE_DIRECTE_V1).

Demarre l'image Stage 2 UEFI (chemin d'affichage du Trigkey : GOP) et joue le
relais de `bplab.py direct` contre elle. Echoue si une seule epreuve echoue.

  BO_ELF=noyau.elf python3 tools/lab/repetition_direct.py SORTIE
Le jeton ephemere de la construction du noyau doit etre dans l'environnement.
"""
import importlib.util
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
JETON = os.environ.get("BOUCHAUD_DEBUG_TOKEN", "")


def module(chemin, nom):
    s = importlib.util.spec_from_file_location(nom, RACINE / chemin)
    m = importlib.util.module_from_spec(s)
    sys.modules[nom] = m
    s.loader.exec_module(m)
    return m


def port_libre() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main() -> int:
    sortie = Path(sys.argv[1]).resolve()
    shutil.rmtree(sortie, ignore_errors=True)
    sortie.mkdir(parents=True)
    direct = module("tools/lab/direct.py", "direct")
    obs = module("tools/lab/observation.py", "observation")
    lab = module("tools/remote/bouchaud-lab.py", "bouchaud_lab")
    # Hors du depot : son .cargo/config.toml vise le noyau, pas l'hote.
    constructeur = Path(tempfile.mkdtemp()) / "b"
    shutil.copytree(RACINE / "tools/reference/uefi-image-builder", constructeur)
    canal = tomllib.loads((RACINE / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    subprocess.run(["cargo", f"+{canal}", "build", "--release", "-q"], cwd=constructeur, check=True)
    subprocess.run([constructeur / "target/release/bouchaud-reference-uefi-image-builder", os.environ["BO_ELF"],
                    sortie / "stage2.img"], check=True, stdout=subprocess.DEVNULL)
    ovmf = Path("/usr/share/OVMF")
    shutil.copy(ovmf / "OVMF_VARS_4M.fd", sortie / "vars.fd")
    brdp, vue, page = port_libre(), port_libre(), port_libre()
    q = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "pc", "-m", "4096", "-smp", "2", "-accel", "kvm", "-cpu", "host",
        "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={ovmf}/OVMF_CODE_4M.fd",
        "-drive", f"if=pflash,format=raw,unit=1,file={sortie}/vars.fd",
        "-drive", f"if=ide,index=0,media=disk,format=raw,file={sortie}/stage2.img,snapshot=on",
        "-netdev", f"user,id=n,hostfwd=tcp:127.0.0.1:{brdp}-:2222,hostfwd=tcp:127.0.0.1:{vue}-:2224",
        "-device", "e1000,netdev=n", "-vga", "std", "-serial", f"file:{sortie}/serie.log",
        "-display", "none", "-monitor", "none", "-no-reboot"])
    echecs = []

    def epreuve(nom, ok, detail=""):
        print(f"{'PASS' if ok else 'ECHEC'} {nom} {detail}", flush=True)
        if not ok:
            echecs.append(nom)

    try:
        def connecte():
            c = lab.ClientBrdp("127.0.0.1", JETON, port=vue, delai=5)
            c.ouvre()
            return c

        bureau = direct.Bureau()
        serveur = direct.page(bureau, obs, page)
        threading.Thread(target=serveur.serve_forever, daemon=True).start()
        threading.Thread(target=direct.suit, args=(connecte, bureau), daemon=True).start()
        relais = direct.Relais(page)
        fin = time.monotonic() + 120
        while time.monotonic() < fin and q.poll() is None and not relais.present():
            time.sleep(0.5)
        epreuve("connexion", relais.present())
        if echecs:
            return 1
        bureau.stable(0.5, 60)
        l, h, rvb = relais.image()
        obs.ecrit_png(sortie / "bureau.png", l, h, rvb)
        epreuve("image_complete", len(bureau.tuiles) == -(-l // 64) * -(-h // 64) and len(set(rvb)) > 50, f"{l}x{h}")

        with lab.ClientBrdp("127.0.0.1", JETON, port=brdp, delai=10) as c:
            epreuve("brdp_en_parallele", c.commande("status").get("ok") is True)
            obs.capture(c, sortie / "capture.png", 1)
            epreuve("identique_a_la_capture", (sortie / "capture.png").read_bytes() == (sortie / "bureau.png").read_bytes()
                    or relais.image()[2] != rvb, "(ou le bureau a change entre-temps)")

        delais = []
        for i in range(20):
            avant = bureau.change
            t = time.monotonic()
            obs.pointeur(relais, 200 + 20 * i, 300)
            while bureau.change == avant and time.monotonic() - t < 2:
                time.sleep(0.001)
            delais.append((time.monotonic() - t) * 1000)
        delais.sort()
        epreuve("curseur_suivi", delais[-1] < 1000, f"median={delais[10]:.0f}ms max={delais[-1]:.0f}ms")

        obs.clic(relais, 20, 14)
        bureau.stable(0.4, 5)
        epreuve("clic_visible", relais.image()[2] != rvb)
        obs.ecrit_png(sortie / "menu.png", *relais.image())

        try:
            lab.ClientBrdp("127.0.0.1", JETON, port=vue, delai=1).ouvre()
            epreuve("un_seul_client", False)
        except (lab.ErreurLab, OSError):
            epreuve("un_seul_client", True)

        bureau.envoie.__self__._sock.shutdown(socket.SHUT_RDWR)
        time.sleep(0.5)
        fin = time.monotonic() + 15
        while not relais.present() and time.monotonic() < fin:
            time.sleep(0.2)
        epreuve("reconnexion", relais.present())
        epreuve("console", b"BOUCHAUD_LAB_VUE ouverte" in relais.demande("/console"))
        import urllib.error
        import urllib.request
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{page}/image", timeout=5)
            epreuve("page_etrangere_refusee", False)
        except urllib.error.HTTPError as e:
            epreuve("page_etrangere_refusee", e.code == 403)
        s = (sortie / "serie.log").read_text(errors="replace")
        epreuve("sans_panique", "KERNEL PANIC" not in s and "PAGE FAULT" not in s)
    finally:
        q.kill()
        q.wait()
    print("DIRECT_ECHEC " + ",".join(echecs) if echecs else "DIRECT_VERT")
    return 1 if echecs else 0


if __name__ == "__main__":
    sys.exit(main())
