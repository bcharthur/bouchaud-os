#!/usr/bin/env python3
"""« Pourquoi ? » et « Annuler » (BOUCHAUD_HISTORIQUE_V1).

  1. deux reglages changent depuis le terminal ; la page Historique des Reglages
     dit quoi, quand et d'ou ;
  2. un clic sur « Annuler » rend la valeur d'avant, et s'inscrit a son tour ;
  3. annuler l'annulation revient au changement ;
  4. QEMU est tue : au demarrage suivant, tout y est encore.

Niveau de preuve : QEMU, jamais PHYSICAL.
Sortie : BANC_HISTORIQUE_OK, ou BANC_HISTORIQUE_ECHEC (code 1).
"""
import os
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


class Banc(eff.Banc):
    PERIPHERIQUES = ("-audiodev", "none,id=s", "-device", "AC97,audiodev=s")

    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        subprocess.run(["sh", "userland/apps/visuels/construit_reglages.sh", str(scen / "bin/visuels-reglages")], cwd=RACINE, check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices")
        (scen / "garde-vm-vivante").write_text("")
        self.nvme = self.sortie / "nvme.img"
        self.nvme.unlink(missing_ok=True)
        disque(self.nvme)
        self.disque = self.sortie / "disque.img"
        self.scene("volume 30\nvolume muet\nluminosite 60\napparence claire\n")

    def scene(self, avant: str):
        (self.sortie / "scen/autorun").write_text(f"export BO_ATELIER_OUVRE=8\nexport VISUELS_PAGE=historique\n{avant}desktop\n")
        subprocess.run(["./mkdisk.sh", str(self.sortie / "scen")], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def annule_le_premier(self) -> bool:
        """Le bouton le plus haut de la page."""
        time.sleep(2.5)
        g = re.findall(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=R\S+glages", self.texte())
        b = re.findall(r"REGLAGES_BOUTON x=(\d+) y=(\d+) texte=Annuler", self.texte())
        if not g or not b:
            return False
        haut = min(b[-12:], key=lambda p: int(p[1]))
        self.clique(int(g[-1][0]) + 1 + int(haut[0]), int(g[-1][1]) + 33 + int(haut[1]))
        return True

    def joue(self):
        for quoi in (r"Volume : \d+ → 30 %", "Son coupé", "Luminosité : 100 → 60 %", "Apparence claire"):
            m = self.attend(rf'BOUCHAUD_HISTORIQUE quoi="{quoi}" pourquoi="Depuis le terminal[^"]*" annulable=1', self.o.attente_boot)
            self.exige(m is not None, f"« {quoi} » est note, avec sa raison")
        self.exige(self.attend(r"REGLAGES_PAGE id=historique", 60) is not None, "la page Historique s'ouvre")
        time.sleep(2)
        self.capture("01-historique")
        depuis = self.taille()
        self.exige(self.annule_le_premier(), "le dernier changement propose « Annuler »")
        self.exige(self.attend(r'BOUCHAUD_HISTORIQUE_ANNULE numero=\d+ retour="perso:sombre=1" fait=1', 10, depuis) is not None, "un clic l'annule")
        self.exige(self.attend(r'BOUCHAUD_HISTORIQUE quoi="Apparence sombre" pourquoi="Vous avez annulé un changement" annulable=1', 10, depuis) is not None,
                   "le bureau est redevenu sombre, et c'est note")
        self.capture("02-annule")
        depuis = self.taille()
        self.annule_le_premier()
        self.exige(self.attend(r'BOUCHAUD_HISTORIQUE quoi="Apparence claire" pourquoi="Vous avez annulé un changement"', 10, depuis) is not None,
                   "annuler l'annulation revient au changement")
        time.sleep(6)
        self.qemu.kill()
        self.qemu.wait()
        self.exige(not FATAL.search(self.texte()) and "HISTORIQUE_NON_ECRIT" not in self.texte(), "aucune panique, tout est ecrit")
        self.arrete()

        self.scene("")
        self.demarre()
        self.exige(self.attend(r"REGLAGES_PAGE id=historique", self.o.attente_boot) is not None, "au demarrage suivant, la page s'ouvre")
        time.sleep(3)
        self.capture("03-apres")
        depuis = self.taille()
        # Le plus haut est le dernier geste de la fois d'avant.
        self.exige(self.annule_le_premier(), "les gestes d'hier s'annulent encore")
        self.exige(self.attend(r'BOUCHAUD_HISTORIQUE_ANNULE numero=[5-9] retour="perso:sombre=1" fait=1', 10, depuis) is not None, "le bon, avec son numero")
        self.exige("La version en service" not in self.texte(), "la version du systeme, inchangee, n'est pas notee deux fois")
        self.qemu.kill()
        self.qemu.wait()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_HISTORIQUE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_HISTORIQUE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_HISTORIQUE_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    eff.__doc__, eff.Banc = __doc__, Banc
    sys.exit(eff.main())
