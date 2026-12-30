#!/usr/bin/env python3
"""Le lanceur trouve les programmes installes, et le dit quand il ne trouve rien
(BOUCHAUD_LANCEUR_PROGRAMMES_V1).

    banc_lanceur.py --boot BIN --sortie DIR [--accel kvm]

Le vrai bureau, au clavier. « Essai » est installe comme le fait `/bin/prog`,
« Casse » n'est plus un programme : l'un s'ouvre, l'autre explique pourquoi non.
Le serveur d'affichage est un figurant : ce qui se prouve va jusqu'au pont X11.
Sortie : BANC_LANCEUR_OK, ou BANC_LANCEUR_ECHEC (code 1).
"""
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_permissions  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402


class Banc(banc_permissions.Banc):
    def construit(self):
        scen = (self.sortie / "scen").resolve()
        for d in ("bin", "usr/bin", "Applications/Essai", "Applications/Casse", "Applications/Vide"):
            (scen / d).mkdir(parents=True, exist_ok=True)
        cc = ["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o"]
        subprocess.run(["bash", "userland/apps/logiciels/build.sh", str(scen / "bin/logiciels-gui")], cwd=RACINE, check=True)
        subprocess.run(cc + [str(scen / "bin/prog"), str(RACINE / "userland/apps/executables/prog.c")], check=True)
        subprocess.run(cc + [str(scen / "bin/xbridge"), str(RACINE / "tools/userland/attends.c")], check=True)
        shutil.copy(scen / "bin/xbridge", scen / "usr/bin/Xvfb")
        shutil.copy(scen / "bin/xbridge", scen / "Applications/Essai/programme")
        (scen / "Applications/Casse/programme").write_text("plus rien d'executable\n")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("desktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")

    def cherche(self, image: str, *touches: str) -> int:
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        self.tape(*touches)
        time.sleep(0.8)
        self.capture(image)
        avant = self.taille()
        self.tape("ret")
        return avant

    def joue(self):
        self.exige(self.attend(r"BOUCHAUD_ATELIER_DEMARRER fenetres=0", self.o.attente_boot) is not None, "le bureau s'affiche")
        time.sleep(2)
        avant = self.cherche("1-rien", "z", "z", "z", "z")
        time.sleep(1.5)
        self.exige("APP_LAUNCH" not in self.texte()[avant:], "rien de ce nom : Entree n'ouvre rien")
        self.tape("esc")
        time.sleep(1)
        avant = self.cherche("2-essai", "e", "s", "s", "q", "i")  # clavier francais : « q » donne a
        self.exige(self.attend(r"LOGICIELS_OUVRE nom=Essai commande=/usr/bin/app-Essai", 20, avant) is not None, "un programme installe s'ouvre par son nom")
        self.exige(self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/xbridge", 10, avant) is not None, "le bureau lui donne sa fenetre")
        self.exige(self.attend(r"BOUCHAUD_ATELIER_CLIENT_SORTI[^\n]*code=0|BOUCHAUD_ATELIER_FENETRE_FERMEE", 10, avant) is not None
                   and "BOUCHAUD_INCIDENT" not in self.texte()[avant:], "Logiciels s'efface, sans incident")
        self.capture("3-ouvert")
        avant = self.cherche("4-casse", "c", "q", "s", "s", "e")
        self.exige(self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/logiciels-gui", 10, avant) is not None, "un programme abime passe aussi par Logiciels")
        time.sleep(4)
        self.exige("LOGICIELS_OUVRE nom=Casse" not in self.texte()[avant:], "il n'est pas lance")
        self.capture("5-explique")

    def bilan(self) -> int:
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")
        print(f"BANC_LANCEUR controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_LANCEUR_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_LANCEUR_OK")
        return 1 if self.echecs else 0


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
