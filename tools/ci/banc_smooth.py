#!/usr/bin/env python3
"""La barre de Smooth (/bin/smooth) sur le bureau, dans QEMU : elle remplace celle du
noyau, ses cases repondent, et sa mort ne coute que la barre.

  tools/ci/banc_smooth.py --boot BOOT --sortie DOSSIER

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

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_assistant import RACINE  # noqa: E402
from banc_commande import Banc as BancCommande  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402

PAS = 42  # `dock::PAS_SMOOTH`


class Banc(BancCommande):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        subprocess.run(["bash", "tools/release/build_smooth.sh", str(scen / "bin/smooth")], cwd=RACINE, check=True)
        subprocess.run(["bash", "tools/release/build_fichiers.sh", str(scen / "bin/fichiers-gui")], cwd=RACINE, check=True)
        subprocess.run(["bash", "tools/release/build_commande.sh", str(scen / "bin/commande-gui")], cwd=RACINE, check=True)
        icones = scen / "usr/share/smooth/icones"
        icones.mkdir(parents=True)
        for i in (RACINE / "src/assets/atelier/apps").glob("*-72.png"):
            shutil.copy(i, icones / i.name.replace("-72", ""))
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_FOND_ANIME=1\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def case(self, n: int) -> tuple[int, int]:
        """Le centre de la case `n`, d'apres la derniere geometrie journalisee."""
        g = re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1]
        x, y, w, h = map(int, g)
        return x + w // 2 + n * PAS, y + h // 2

    def joue(self):
        self.exige(self.attend(r"BOUCHAUD_SMOOTH_PRETE pid=\d+", self.o.attente_boot) is not None, "Smooth dessine la barre")
        self.exige(self.attend(r"BOUCHAUD_ACCUEIL images=", 30) is not None, "le bureau est entre")
        t = self.texte()
        self.exige(t.index("BOUCHAUD_SMOOTH_PRETE") < t.index("BOUCHAUD_ACCUEIL images="), "des l'entree du bureau")
        m = re.search(r"SMOOTH_BARRE premiere_us=(\d+) applications=(\d+)", t)
        self.exige(m is not None and int(m[2]) >= 2, f"elle montre les applications epinglees ({m and m[0]})")
        time.sleep(2)
        self.capture("01-barre")
        self.mon.va(*self.case(2))
        time.sleep(0.6)
        self.capture("02-loupe")

        depuis = self.taille()
        self.clique(*self.case(2))  # le Terminal
        self.exige(self.attend(r"BOUCHAUD_ATELIER_FENETRE_OUVERTE titre=", 15, depuis) is not None, "un clic sur une case ouvre son application")
        time.sleep(2)
        self.capture("03-ouverte")
        x, y = self.case(2)
        self.mon.va(x, y)
        time.sleep(0.2)
        self.mon.cmd("mouse_button 2")  # le droit
        time.sleep(0.2)
        self.mon.cmd("mouse_button 0")
        time.sleep(1)
        self.capture("04-menu-fenetre")
        self.mon.cmd("sendkey esc 40")
        time.sleep(1)
        self.clique(*self.case(0))
        time.sleep(1.5)
        self.capture("05-lanceur")
        self.mon.cmd("sendkey esc 40")
        time.sleep(1)

        self.exige("BOUCHAUD_SMOOTH_ILOTS_REFUSES" not in self.texte(), "aucune place refusee")
        self.exige("BOUCHAUD_SMOOTH_FIN" not in self.texte(), "elle n'est jamais morte")

        # Le Terminal a le clavier : il tue la barre. Le bureau reste, elle revient.
        pid, depuis = re.search(r"BOUCHAUD_SMOOTH_PRETE pid=(\d+)", self.texte())[1], self.taille()
        self.tape(f"kill {pid}\n")
        self.exige(self.attend(rf"BOUCHAUD_SMOOTH_FIN pid={pid}", 10, depuis) is not None, "le Terminal tue la barre")
        time.sleep(0.4)
        self.capture("06-barre-du-noyau")
        self.exige(self.attend(r"BOUCHAUD_SMOOTH_PRETE pid=\d+", 10, depuis) is not None, "elle est relancee")
        time.sleep(1)
        self.capture("07-revenue")
        depuis = self.taille()
        self.clique(*self.case(3))  # Fichiers
        self.exige(self.attend(r"BOUCHAUD_ATELIER_FENETRE_OUVERTE titre=", 15, depuis) is not None, "et ses cases repondent encore")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_SMOOTH controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_SMOOTH_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_SMOOTH_OK")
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
