#!/usr/bin/env python3
"""La cle Bouchaud OS sur des PC differents (BOUCHAUD_PC_DIVERS_V1).

  python3 tools/ci/run_pc_divers.py SORTIE_IMAGE DOSSIER [--seulement NOM...]

SORTIE_IMAGE : une sortie de tools/release/build_trigkey_ab_image.sh, jamais
modifiee. Chaque PC virtuel est juge sur ce que ferait une personne : le bureau
apparait, la souris ouvre le lanceur, le clavier y tape un nom, l'application
s'ouvre. Un disque interne deja present doit rester identique a l'octet pres.

Niveau de preuve : QEMU/KVM, jamais PHYSICAL : un micrologiciel et des puces
reels ont leurs defauts propres. Sortie : PC_DIVERS_OK, ou PC_DIVERS_ECHEC (1).
"""
import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL, Moniteur  # noqa: E402
from banc_bureau_utilisable import png_depuis_ppm  # noqa: E402

OVMF = Path(os.environ.get("BO_OVMF_DIR", "/usr/share/OVMF"))
USB = ["-device", "usb-kbd,bus=x.0", "-device", "usb-mouse,bus=x.0"]


def ecran(l, h):
    # Le chargeur prend le plus grand mode : la memoire video le borne.
    mio = next(m for m in (4, 8, 16, 32, 64) if l * h * 4 <= m << 20)
    return ["-vga", "none", "-device", f"VGA,edid=on,xres={l},yres={h},vgamem_mb={mio}"]


# nom : (ce que c'est, machine, processeur, coeurs, Mio, options, support de l'image)
PC = {
    "fixe-usb": ("PC fixe, clavier et souris USB", "q35", "host", 4, 4096, USB, "cle"),
    "portable-ps2": ("portable, clavier et pave tactile PS/2, petit ecran", "q35", "host", 4, 4096, ecran(1280, 800), "cle"),
    "disque-sata": ("demarre sur un disque SATA", "q35", "host", 4, 4096, USB, "sata"),
    "disque-nvme": ("demarre sur un disque NVMe", "q35", "host", 4, 4096, USB, "nvme"),
    "deja-occupe": ("un autre systeme est sur le disque interne", "q35", "host", 4, 4096, USB, "occupe"),
    "un-coeur": ("un seul coeur, 2 Go", "q35", "host", 1, 2048, USB, "cle"),
    "seize-coeurs": ("seize coeurs, 8 Go", "q35", "host", 16, 8192, USB, "cle"),
    "intel-2011": ("processeur Intel de 2011", "q35", "SandyBridge", 2, 4096, USB, "cle"),
    "amd-2017": ("processeur AMD de 2017", "q35", "EPYC", 4, 4096, USB, "cle"),
    "carte-inconnue": ("carte graphique sans pilote", "q35", "host", 4, 4096, ["-vga", "none", "-device", "ramfb"] + USB, "cle"),
    "ecran-4k": ("ecran 4K", "q35", "host", 4, 4096, ecran(3840, 2160) + USB, "cle"),
    "carte-mere-ancienne": ("chipset sans PCI Express", "pc", "host", 2, 4096, USB, "cle"),
}


def empreinte(p):
    h = hashlib.sha256()
    with p.open("rb") as f:
        while b := f.read(1 << 22):
            h.update(b)
    return h.hexdigest()


class Pc:
    def __init__(self, nom, image, sortie):
        self.nom, self.sortie = nom, sortie
        self.quoi, machine, cpu, coeurs, mio, options, support = PC[nom]
        self.log = sortie / f"{nom}.log"
        self.log.unlink(missing_ok=True)
        self.tmp = Path(tempfile.mkdtemp(prefix="bo-pc-"))
        shutil.copy(OVMF / "OVMF_VARS_4M.fd", self.tmp / "vars.fd")
        disque = ["-drive", f"if=none,id=c,format=raw,snapshot=on,file={image}"]
        disque += {"sata": ["-device", "ide-hd,drive=c,bootindex=0"], "nvme": ["-device", "nvme,drive=c,serial=PCDIVERS,bootindex=0"]}.get(
            support, ["-device", "usb-storage,bus=x.0,drive=c,removable=on,bootindex=0"])
        self.occupe = None
        if support == "occupe":
            self.occupe = self.tmp / "interne.img"
            with self.occupe.open("wb") as f:
                f.truncate(8 << 30)
                f.seek(1 << 20)
                f.write(os.urandom(8 << 20))
            subprocess.run(["/usr/sbin/sgdisk", "-n", "1:2048:0", "-t", "1:0700", "-c", "1:Windows", self.occupe], check=True, stdout=subprocess.DEVNULL)
            self.avant = empreinte(self.occupe)
            disque += ["-drive", f"if=none,id=i,format=raw,file={self.occupe}", "-device", "nvme,drive=i,serial=AUTRE"]
        self.q = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", machine, "-enable-kvm", "-cpu", cpu, "-smp", str(coeurs), "-m", str(mio),
             "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={OVMF / 'OVMF_CODE_4M.fd'}",
             "-drive", f"if=pflash,format=raw,unit=1,file={self.tmp / 'vars.fd'}", "-device", "qemu-xhci,id=x", *disque, *options,
             "-nic", "none", "-display", "none", "-no-reboot", "-serial", f"file:{self.log}",
             "-monitor", f"unix:{self.tmp / 'm'},server,nowait"], stdout=subprocess.DEVNULL, stderr=(sortie / f"{nom}.qemu").open("w"))
        self.mon = Moniteur(str(self.tmp / "m"))

    def texte(self):
        return re.sub(r"\x1b\[[0-9;]*m", "", self.log.read_text(errors="replace")) if self.log.exists() else ""

    def attend(self, motif, delai):
        fin = time.time() + delai
        while time.time() < fin and self.q.poll() is None:
            if m := re.search(motif, self.texte()):
                return m
            time.sleep(0.3)
        return re.search(motif, self.texte())

    def capture(self, suite):
        ppm = self.tmp / "e.ppm"
        self.mon.cmd(f"screendump {ppm}")
        time.sleep(1.5)
        if ppm.exists():
            png_depuis_ppm(ppm, self.sortie / f"{self.nom}-{suite}.png")

    def joue(self):
        """Rend la premiere chose qui manque, ou None."""
        t0 = time.time()
        if self.occupe:
            if not self.attend(r"BOUCHAUD_INSTALLATEUR_ECRAN affiche=1", 180):
                return "le choix d'installer ou d'essayer n'apparait pas"
            time.sleep(2)
            self.capture("choix")
            self.mon.cmd("sendkey e")  # Essayer sans installer
        if not self.attend(r"BOUCHAUD_ATELIER_DEMARRER fenetres=", 180):
            self.capture("echec")
            return "le bureau n'apparait pas"
        self.delai = time.time() - t0
        time.sleep(6)
        self.capture("bureau")
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.mon.va(x + l // 2, y + h // 2)
        time.sleep(0.3)
        self.mon.bouton(True)
        time.sleep(0.15)
        self.mon.bouton(False)
        time.sleep(1.5)
        for k in "cqlc":  # « calc » sur le clavier francais
            self.mon.cmd(f"sendkey {k}")
            time.sleep(0.2)
        time.sleep(0.8)
        self.capture("lanceur")
        self.mon.cmd("sendkey ret")
        ouverte = self.attend(r"FENETRE_GEOMETRIE .*titre=Calculatrice", 20)
        time.sleep(1)
        self.capture("application")
        if FATAL.search(self.texte()):
            return "panique du noyau"
        if not ouverte:
            return "souris ou clavier sans effet"
        return None

    def termine(self):
        self.q.kill()
        self.q.wait()
        intact = self.occupe is None or empreinte(self.occupe) == self.avant
        shutil.rmtree(self.tmp, ignore_errors=True)
        return intact


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("image", type=Path)
    p.add_argument("sortie", type=Path)
    p.add_argument("--seulement", nargs="+", choices=PC, default=list(PC))
    o = p.parse_args()
    o.sortie.mkdir(parents=True, exist_ok=True)
    echecs = 0
    for nom in o.seulement:
        pc = Pc(nom, (o.image / "disque-ab.img").resolve(), o.sortie.resolve())
        try:
            manque = pc.joue()
        except (OSError, ValueError) as e:
            manque = f"QEMU arrete ({e})"
        if not pc.termine():
            manque = "LE DISQUE INTERNE A CHANGE"
        echecs += manque is not None
        print(f"PC_DIVERS {'ECHEC' if manque else 'ok':5} {nom:20} {pc.quoi}" + (f" : {manque}" if manque else f" ({pc.delai:.0f} s)"), flush=True)
    print(f"PC_DIVERS_{'ECHEC' if echecs else 'OK'} joues={len(o.seulement)} echecs={echecs}")
    return bool(echecs)


if __name__ == "__main__":
    sys.exit(main())
