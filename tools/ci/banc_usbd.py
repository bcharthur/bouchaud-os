#!/usr/bin/env python3
"""`/bin/usbd` tombe : la machine garde ses appareils (BOUCHAUD_USBD_V1).

Le pilote USB lit ce que les appareils disent dans un programme. Ce banc le tue, au
clavier USB (la machine n'a pas d'autre clavier : le 8042 est retire) :

  1. clavier, souris et cle branches au demarrage sont connus ;
  2. le programme est tue, touche Entree encore enfoncee : le noyau le releve, la
     touche ne se repete pas, le clavier reprend, la cle n'est pas perdue ;
  3. il est tue pendant qu'un appareil arrive : l'appareil finit par etre connu ;
  4. un programme ordinaire ne peut pas parler a sa place.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_USBD_OK, ou BANC_USBD_ECHEC (code 1).
"""
import argparse
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL, Moniteur  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
# Le clavier est francais : les chiffres sont en majuscule, a et m ailleurs.
TOUCHES = {" ": "spc", "\n": "ret", "a": "q", "m": "semicolon", **{c: f"shift-{c}" for c in "0123456789"}}


class Banc:
    def __init__(self, o, sortie: Path):
        self.o, self.sortie, self.log, self.echecs = o, sortie, sortie / "serie.log", []

    def demarre(self):
        scen = self.sortie / "scen"
        (scen / "bin").mkdir(parents=True)
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str(scen / "bin/commande-gui")], check=True)
        # Bouchaud Commande : tout ce qui suit est tape au clavier USB.
        (scen / "autorun").write_text("lsusb\nexport BO_ATELIER_OUVRE=0\ndesktop\n")
        disque, cle = self.sortie / "disque.img", self.sortie / "cle.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland", env=dict(os.environ, IMAGE=str(disque)),
                       check=True, stdout=subprocess.DEVNULL)
        with cle.open("wb") as f:
            f.truncate(64 << 20)
        subprocess.run(["mkfs.fat", "-F", "32", str(cle)], check=True, stdout=subprocess.DEVNULL)
        prise = tempfile.mktemp(prefix="bo-usbd-", suffix=".sock")
        accel = ["-enable-kvm", "-cpu", "host"] if self.o.accel == "kvm" else ["-cpu", "max"]
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", "pc,i8042=off", *accel, "-m", "2048", "-smp", "2", "-display", "none", "-no-reboot",
             "-drive", f"format=raw,file={self.o.boot}", "-drive", f"format=raw,file={disque}",
             "-device", "qemu-xhci,id=xhci", "-device", "usb-kbd,bus=xhci.0", "-device", "usb-mouse,bus=xhci.0",
             "-drive", f"if=none,id=cle,format=raw,file={cle}", "-device", "usb-storage,bus=xhci.0,drive=cle",
             "-monitor", f"unix:{prise},server,nowait", "-serial", f"file:{self.log}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mon = Moniteur(prise)

    def texte(self) -> str:
        return self.log.read_text(errors="replace") if self.log.exists() else ""

    def attend(self, motif: str, secondes: float, depuis: int = 0):
        fin = time.time() + secondes
        while time.time() < fin and self.qemu.poll() is None:
            m = re.search(motif, self.texte()[depuis:])
            if m:
                return m
            time.sleep(0.2)
        return re.search(motif, self.texte()[depuis:])

    def verifie(self, vrai, quoi: str):
        print(("ok      " if vrai else "ECHEC   ") + quoi, flush=True)
        if not vrai:
            if not self.echecs and self.o.captures:
                self.mon.cmd(f"screendump {self.o.captures / 'premier-echec.ppm'}")
            self.echecs.append(quoi)
        return bool(vrai)

    def tape(self, texte: str, tenue_ms: int = 60):
        for c in texte:
            self.mon.cmd(f"sendkey {TOUCHES.get(c, c)} {tenue_ms if c == chr(10) else 60}")
            time.sleep(0.14)

    def pid(self) -> str:
        return re.findall(r"BOUCHAUD_NATIF pid=(\d+) .*image=/bin/usbd", self.texte())[-1]

    def joue(self):
        if not self.verifie(self.attend(r"FENETRE_GEOMETRIE .*titre=Bouchaud Commande", 150), "le bureau ouvre Bouchaud Commande"):
            return
        time.sleep(4)
        self.verifie(re.search(r"BOUCHAUD_LSUSB peripheriques=3 .*claviers=1 souris=1", self.texte()), "clavier, souris et cle connus au demarrage")
        self.verifie(self.attend(r"BOUCHAUD_USB_STOCKAGE_(OK|PRET|GREEN)|BOUCHAUD_USB_STOCKAGE slot", 20), "la cle est en service")

        avant, ici = self.pid(), len(self.texte())
        self.tape(f"kill {avant}\n", tenue_ms=4000)
        self.verifie(self.attend(r"BOUCHAUD_USBD tombe relances=1", 15, ici), "tue au clavier USB, sa chute est vue")
        self.verifie(self.attend(r"BOUCHAUD_NATIF pid=\d+ .*image=/bin/usbd", 15, ici) and self.pid() != avant, "un autre prend sa place")
        time.sleep(5)
        ici = len(self.texte())
        time.sleep(2)
        self.verifie(len(re.findall(r"(?m)[$#>] *$", self.texte()[ici:])) < 3, "la touche tenue ne se repete pas")
        self.tape("lsusb\n")
        m = self.attend(r"BOUCHAUD_LSUSB peripheriques=(\d+) .*claviers=(\d+) souris=(\d+) branchements=(\d+)", 20, ici)
        self.verifie(m, "le clavier reprend")
        self.verifie(m and m.groups() == ("3", "1", "1", "0"), "rien n'a ete debranche ni enumere de nouveau")

        ici = len(self.texte())
        self.tape(f"kill {self.pid()}")
        self.mon.cmd("device_add usb-tablet,bus=xhci.0,id=arrive")
        self.tape("\n")
        self.verifie(self.attend(r"BOUCHAUD_USBD tombe relances=2", 15, ici), "tue pendant une arrivee")
        self.verifie(self.attend(r"BOUCHAUD_USB_BRANCHEMENT_OK .*souris=2", 30, ici), "l'appareil arrive est connu quand meme")

        ici = len(self.texte())
        self.tape("usbd\n")
        time.sleep(3)
        self.tape("lsusb\n")
        self.verifie(self.attend(r"BOUCHAUD_LSUSB peripheriques=[45] .*claviers=1 souris=2", 20, ici), "un second usbd, lance a la main, ne change rien")

    def fin(self) -> int:
        fatal = re.search(FATAL, self.texte())
        self.verifie(not fatal, "aucune panique noyau")
        self.qemu.kill()
        self.qemu.wait()
        if self.echecs:
            print("BANC_USBD_ECHEC " + " | ".join(self.echecs))
            print("\n".join(self.texte().splitlines()[-40:]))
            return 1
        print("BANC_USBD_OK")
        return 0


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("boot")
    p.add_argument("--accel", choices=("tcg", "kvm"), default="tcg")
    p.add_argument("--journal", type=Path)
    p.add_argument("--captures", type=Path)
    o = p.parse_args()
    with tempfile.TemporaryDirectory(prefix="bo-usbd-") as d:
        b = Banc(o, Path(d))
        b.demarre()
        try:
            b.joue()
        finally:
            code = b.fin()
            if o.journal:
                o.journal.write_text(b.texte())
        return code


if __name__ == "__main__":
    sys.exit(main())
