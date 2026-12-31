#!/usr/bin/env python3
"""« Donner plus de place à mes fichiers », de la souris jusqu'au disque
(BOUCHAUD_DEMENAGEMENT_V1).

  1. une personne a rempli Documents, Images et Téléchargements dans `/persist` ;
  2. un document est ouvert : le bouton des Reglages ne bouge rien, et le dit ;
  3. QEMU est TUE pendant le deplacement, plusieurs fois : tout se relit ensuite ;
  4. le deplacement va au bout pendant qu'un programme enregistre : tout se relit par le
     meme chemin, droits compris ; un fichier du meme nom garde le sien ;
  5. un dernier demarrage retrouve tout, et le petit espace n'a plus rien a deplacer.

Niveau de preuve : QEMU, jamais PHYSICAL.
Sortie : BANC_DEMENAGEMENT_OK, ou BANC_DEMENAGEMENT_ECHEC (code 1).
"""
import os
import random
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_effacement as eff  # noqa: E402
from banc_assistant import RACINE  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from run_atelier_durable import disque  # noqa: E402

# « Déplacer », dans le groupe Place de `page_donnees`.
DEPLACER = (748, 439)
COUPURES = 3


class Banc(eff.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        subprocess.run(["sh", "userland/apps/visuels/construit_reglages.sh", str(scen / "bin/visuels-reglages")], cwd=RACINE, check=True)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/temoin-place"),
                        str(RACINE / "tools/userland/temoin-place.c")], check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices")
        (scen / "garde-vm-vivante").write_text("")
        self.disques = {}
        for nom, de_plus in (("tient", "export TEMOIN_TIENT=1\n"), ("ecrit", "export TEMOIN_ECRIT=1\n")):
            (scen / "autorun").write_text(de_plus + "export BO_ATELIER_OUVRE=8\nexport BO_AUTOSTART_APP=/bin/temoin-place\n"
                                          "export VISUELS_PAGE=donnees\ndesktop\n")
            self.disques[nom] = self.sortie / f"disque-{nom}.img"
            subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                           env=dict(os.environ, IMAGE=str(self.disques[nom])), check=True, stdout=subprocess.DEVNULL)
        self.disque = self.disques["tient"]
        self.nvme = self.sortie / "nvme.img"
        self.nvme.unlink(missing_ok=True)
        disque(self.nvme)

    def tue(self):
        self.qemu.kill()
        self.qemu.wait()
        t = self.texte()
        self.exige(not FATAL.search(t) and "TEMOIN_PLACE_PERDU" not in t and "TEMOIN_PLACE_REFUS" not in t,
                   "aucune panique, aucun enregistrement perdu ni refuse")
        self.arrete()

    def releve(self, quoi: str):
        m = self.attend(r"TEMOIN_PLACE relus=(\d+)/(\d+) liens=(\d) tient=(\d) suivi=(\d+)", 90, self.taille())
        self.exige(m is not None and m.group(1) == m.group(2), f"{quoi} ({m and m.group(0)})")
        return int(m.group(3)) if m else -1

    def deplace(self):
        """Le vrai bouton, a la souris."""
        self.exige(self.attend(r"FENETRE_GEOMETRIE .*titre=R\S+glages", 90) is not None, "les Reglages s'ouvrent")
        time.sleep(2.5)
        self.capture(f"{self.tour:02}-page")
        g = re.findall(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=R\S+glages", self.texte())[-1]
        depuis = self.taille()
        self.clique(int(g[0]) + DEPLACER[0], int(g[1]) + DEPLACER[1])
        return depuis

    def joue(self):
        self.exige(self.attend(r"TEMOIN_PLACE_ECRIT 1", 240) is not None, "une personne a rempli ses dossiers")
        self.tue()

        self.demarre()
        self.exige(self.attend(r"GRAND_VOLUME etat=garde vers=/home/atelier/Documents", self.o.attente_boot) is not None, "un dossier rempli reste ou il est")
        self.exige(self.releve("tout est la, sur le petit espace") == 0, "rien n'a bouge sans la personne")
        depuis = self.deplace()
        m = self.attend(r"BOUCHAUD_DEMENAGEMENT fin=(\S+)", 60, depuis)
        self.exige(m is not None and m.group(1) == "fichier-ouvert", f"un document ouvert ne bouge pas ({m and m.group(0)})")
        time.sleep(1.5)
        self.capture("ouvert")
        self.releve("et rien n'est perdu")
        self.tue()

        self.disque, liens = self.disques["ecrit"], 0
        for i in range(COUPURES):
            self.demarre()
            self.exige(self.attend(r"TEMOIN_PLACE relus=", self.o.attente_boot) is not None, "la machine redemarre")
            liens = self.releve(f"coupure {i} : tout se relit")
            self.deplace()
            time.sleep(random.uniform(0.02, 0.6))
            self.tue()

        self.demarre()
        self.exige(self.attend(r"TEMOIN_PLACE relus=", self.o.attente_boot) is not None, "la machine redemarre")
        liens = self.releve("apres les coupures, tout se relit")
        if liens < 3:
            depuis = self.deplace()
            m = self.attend(r"BOUCHAUD_DEMENAGEMENT fin=(\S+) fichiers=(\d+) ms=(\d+)", 120, depuis)
            self.exige(m is not None and m.group(1) == "ok", f"le deplacement va au bout ({m and m.group(0)})")
            liens = self.releve("tout se relit par le meme chemin")
        self.exige(liens == 3, f"les trois dossiers sont dans le grand volume ({liens})")
        time.sleep(2)
        self.capture("fait")
        dernier = max(map(int, re.findall(r"TEMOIN_PLACE relus=.* suivi=(\d+)", self.texte())), default=0)
        time.sleep(12)  # le plafond de l ecriture differee, et un peu
        self.tue()

        self.demarre()
        m = self.attend(r"TEMOIN_PLACE_SUIVI (\d+)", self.o.attente_boot)
        self.exige(m is not None and int(m.group(1)) >= dernier, f"le dernier enregistrement est la ({m and m.group(1)} >= {dernier})")
        self.exige(self.releve("un demarrage plus tard aussi") == 3, "et les dossiers y restent")
        self.exige("etat=garde" not in self.texte(), "le petit espace n'a plus rien a deplacer")
        self.tue()

    def bilan(self) -> int:
        print(f"BANC_DEMENAGEMENT controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_DEMENAGEMENT_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_DEMENAGEMENT_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    eff.__doc__, eff.Banc = __doc__, Banc
    sys.exit(eff.main())
