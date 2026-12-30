#!/usr/bin/env python3
"""Les widgets du bureau, dans QEMU : toucher les reglages rapides et le calendrier,
puis ouvrir le lanceur et voir le fond continuer.

  tools/ci/banc_widgets.py --boot BOOT --sortie DOSSIER

Les captures sont a REGARDER : le banc juge le journal, pas l'image.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_assistant import RACINE, Banc as BancAssistant  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402

X, Y = 1280 - 356 - 24, 24  # `widgets::widget_rect`, ecran 1280x720


class Banc(BancAssistant):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        subprocess.run(["sh", "userland/apps/visuels/construit.sh", str(scen / "bin/visuels-widgets")], cwd=RACINE, check=True)
        subprocess.run(["sh", "userland/apps/visuels/construit_reglages.sh", str(scen / "bin/visuels-reglages")], cwd=RACINE, check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_FOND_ANIME=1\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def touche(self, x: int, y: int, motif: str, quoi: str):
        depuis = self.taille()
        self.clique(X + x, Y + y)
        self.exige(self.attend(motif, 8, depuis) is not None, quoi)
        time.sleep(1.2)

    def touche_clavier(self, nom: str):
        self.mon.cmd(f"sendkey {nom} 40")
        time.sleep(1.5)

    def joue(self):
        self.exige(self.attend(r"BOUCHAUD_VISUELS_WIDGETS_AFFICHES", self.o.attente_boot) is not None, "les widgets s'affichent")
        time.sleep(4)
        self.capture("01-widgets")
        self.touche(228, 122, r"REGLAGE luminosite=\d+", "la glissiere regle la luminosite")
        self.capture("02-luminosite")
        self.touche(228, 16, r"REGLAGE luminosite=\d+", "et la remonte")
        self.touche(134, 122, r"REGLAGE sombre=0", "la lune passe en clair")
        self.capture("03-clair")
        self.touche(134, 122, r"REGLAGE sombre=1", "puis en sombre")
        self.touche(134, 42, r"REGLAGE radio=6 lancee=1", "Bluetooth : l'interrupteur atteint la radio")
        # Un appui long ouvre le panneau, sans toucher a la radio.
        depuis = self.taille()
        self.mon.va(X + 50, Y + 42)
        time.sleep(0.2)
        self.mon.bouton(True)
        time.sleep(0.9)
        self.mon.bouton(False)
        self.exige(self.attend(r"VISUELS_REGLAGES_PRET", 15, depuis) is not None, "un appui long sur le Wi-Fi ouvre son panneau")
        time.sleep(1.5)
        self.exige(not re.search(r"REGLAGE radio=1[56]", self.texte()[depuis:]), "et ne bascule pas la radio")
        self.capture("03b-panneau")
        self.clique(X + 326, Y + 188 + 25)
        time.sleep(1.2)
        self.capture("04-mois-suivant")
        depuis = self.taille()
        g = [tuple(map(int, m)) for m in re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())][-1]
        applis = (g[0] + g[2] // 2, g[1] + g[3] // 2)
        self.clique(*applis)
        time.sleep(2)
        self.capture("05-lanceur-a")
        time.sleep(4)
        self.capture("06-lanceur-b")
        a, b = (Image.open(self.sortie / f"{n}.png").convert("RGB").crop((0, 40, 1240, 620)) for n in ("05-lanceur-a", "06-lanceur-b"))
        self.exige(ImageChops.difference(a, b).getbbox() is not None, "le fond bouge sous le lanceur")
        # La carte ne voile pas le bureau : autour d'elle, aucune couleur ne change.
        bureau = Image.open(self.sortie / "04-mois-suivant.png").convert("RGB").crop((20, 40, 120, 100))
        lanceur = Image.open(self.sortie / "05-lanceur-a.png").convert("RGB").crop((20, 40, 120, 100))
        moyens = [[sum(c.getdata()) / 6000 for c in i.split()] for i in (bureau, lanceur)]
        self.exige(all(abs(a - b) < 8 for a, b in zip(*moyens)), f"le lanceur garde les couleurs du fond ({moyens})")
        self.touche_clavier("esc")
        self.clique(applis[0] + 2 * g[2], applis[1])  # le Terminal : le trait « ouverte »
        time.sleep(3)
        self.capture("07-point")
        self.exige(not FATAL.search(self.texte()[depuis:]), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_WIDGETS controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_WIDGETS_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_WIDGETS_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--smp", type=int, default=6)
    p.add_argument("--attente-boot", type=int, default=120)
    o = p.parse_args()
    o.modele = o.moteur = None
    b = Banc(o)
    b.construit()
    b.demarre()
    try:
        b.joue()
    finally:
        b.arrete()
    return b.bilan()


if __name__ == "__main__":
    sys.exit(main())
