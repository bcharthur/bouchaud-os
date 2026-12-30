#!/usr/bin/env python3
"""L'ordinateur s'explique dans les Reglages (BOUCHAUD_DIAGNOSTIC_V1).

Une application se voit refuser un acces : la page Systeme le dit avec des mots
et propose d'ouvrir Permissions ; un clic l'ouvre. Taper cherche une page, Entree
l'ouvre, et la page Materiel nomme ce qui a un pilote.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_REGLAGES_OK, ou BANC_REGLAGES_ECHEC (code 1).
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_permissions  # noqa: E402
from banc_permissions import FATAL, RACINE  # noqa: E402


class Banc(banc_permissions.Banc):
    def construit(self):
        super().construit()
        scen = self.sortie / "scen"
        subprocess.run(["sh", "userland/apps/visuels/construit_reglages.sh", str(scen / "bin/visuels-reglages")], cwd=RACINE, check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices", dirs_exist_ok=True)
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=8\nexport VISUELS_PAGE=systeme\n"
                                      "export BO_AUTOSTART_APP=/home/atelier/Applications/Essai/programme\ndesktop\n")
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def joue(self):
        self.exige(self.attend(r"REGLAGES_PAGE id=systeme", self.o.attente_boot) is not None, "les Reglages s'ouvrent sur Systeme")
        self.exige(self.attend(r'BOUCHAUD_PERMISSION_DEMANDE application="Essai" permission=fichiers', 30) is not None, "une application demande les fichiers")
        time.sleep(1.2)
        self.capture("01-question")
        self.largeur = int((self.sortie / "01-question.ppm").read_bytes()[:20].split()[1])
        self.repond(False)
        for autre in ("reseau", "cles"):
            self.attend(rf'BOUCHAUD_PERMISSION_DEMANDE application="Essai" permission={autre}', 30)
            self.repond(False)
        b = self.attend(r"REGLAGES_BOUTON x=(\d+) y=(\d+) texte=Ouvrir Permissions", 20)
        self.exige(b is not None, "refusee, la page le dit et propose d'ouvrir Permissions")
        time.sleep(1)
        self.capture("02-constat")
        g = re.findall(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=R\S+glages", self.texte())
        if not b or not g:
            return
        ox, oy = int(g[-1][0]) + 1, int(g[-1][1]) + 33
        self.clique(ox + 300, oy + 530)  # devant l'application, sans rien toucher
        time.sleep(1)
        avant = self.taille()
        self.tape("m", "backspace", "semicolon", "q", "t")  # clavier francais : « mat », une faute corrigee
        time.sleep(1)
        self.capture("03-recherche")
        self.tape("ret")
        self.exige(self.attend(r"REGLAGES_PAGE id=materiel", 10, avant) is not None, "taper « mat » et Entree ouvre Materiel")
        time.sleep(1)
        self.capture("04-materiel")
        self.clique(ox + 100, oy + 184)
        self.exige(self.attend(r"REGLAGES_PAGE id=systeme", 10, avant) is not None, "un clic revient a Systeme")
        b = [m for m in re.finditer(r"REGLAGES_BOUTON x=(\d+) y=(\d+) texte=Ouvrir Permissions", self.texte())][-1]
        time.sleep(1)
        self.clique(ox + int(b.group(1)), oy + int(b.group(2)))
        self.exige(self.attend(r"FENETRE_GEOMETRIE .*titre=Permissions", 15, avant) is not None, "et le bouton ouvre Permissions")
        time.sleep(1.5)
        self.capture("05-permissions")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_REGLAGES controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_REGLAGES_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_REGLAGES_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
