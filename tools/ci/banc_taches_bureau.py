#!/usr/bin/env python3
"""Gestionnaire de taches et Moniteur systeme du BUREAU : applications ring 3.

  1. `BO_ATELIER_OUVRE=3,13` ouvre les deux (le Gestionnaire en dernier : il a le focus) par le chemin du menu Demarrer ;
  2. le noyau lance /bin/taches-gui et /bin/moniteur-gui (BOUCHAUD_APP_LAUNCH),
     qui chargent la police d'Atelier et lisent /proc (TACHES_RELEVE) ;
  3. Tab (vue Processus), fleches : la selection atteint le processus
     `moniteur-gui` (application de test non critique) ; Maj+Suppr puis Entree -> SIGKILL envoye depuis le ring 3
     (TACHES_ACTION ... signal=9 resultat=0) ;
  4. le releve suivant compte un processus de moins ; aucune panique ;
     captures d'ecran.

Sortie : BANC_TACHES_OK, ou BANC_TACHES_ECHEC (code 1). Niveau de preuve : TCG.
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from banc_bureau_utilisable import Banc as BancUtilisable  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]


class Banc(BancUtilisable):
    def construit(self):
        b = self.sortie / "bin"
        cc = ["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"),
              "-I", str(RACINE / "userland/libs/mesures")]
        subprocess.run(cc + ["-o", str(b / "taches-gui"), str(RACINE / "userland/apps/taches/taches-gui.c")], check=True)
        subprocess.run(cc + ["-o", str(b / "moniteur-gui"), str(RACINE / "userland/apps/moniteur/moniteur-gui.c")], check=True)
        scen = self.sortie / "scen"
        (scen / "bin").mkdir(parents=True)
        for nom in ("taches-gui", "moniteur-gui"):
            shutil.copy(b / nom, scen / "bin" / nom)
            (scen / "bin" / nom).chmod(0o755)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=3,13\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def joue(self):
        t = self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/taches-gui pid=(\d+)", self.o.attente_boot)
        m = self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/moniteur-gui pid=(\d+)", 60)
        self.exige(t is not None, "le bureau ouvre le Gestionnaire de taches : /bin/taches-gui ring 3")
        self.exige(m is not None, "le bureau ouvre le Moniteur systeme : /bin/moniteur-gui ring 3")
        prete = self.attend(r"APP_GUI_PRETE titre=Gestionnaire de \S+ pid=(\d+) police=(\d)", 60)
        self.exige(prete is not None and prete.group(2) == "1", "le Gestionnaire dessine avec la police d'Atelier")
        rel = self.attend(r"TACHES_RELEVE processus=(\d+) fenetres=(\d+) coeurs=(\d+)", 30)
        # Le bureau ouvre les deux fenetres pendant ce premier releve ; le suivant, une
        # seconde plus tard, doit les compter toutes les deux.
        if rel is not None and int(rel.group(2)) < 2:
            rel = self.attend(r"TACHES_RELEVE processus=(\d+) fenetres=([2-9]\d*) coeurs=(\d+)", 5) or rel
        self.exige(rel is not None and int(rel.group(1)) >= 3, "le releve /proc liste des processus")
        self.exige(rel is not None and int(rel.group(2)) >= 2, "/proc/bouchaud/fenetres liste les fenetres ouvertes")
        self.exige(rel is not None and int(rel.group(3)) >= 1, "/proc/stat donne les coeurs logiques")
        if not rel:
            return
        time.sleep(2)
        self.capture("moniteur-taches")
        cible = None
        avant = self.taille()
        self.mon.cmd("sendkey tab")
        time.sleep(0.6)
        vue = self.attend(r"TACHES_SELECTION vue=1 ", 5, avant)
        for _ in range(80):
            avant = self.taille()
            self.mon.cmd("sendkey down")
            time.sleep(0.3)
            s = self.attend(r"TACHES_SELECTION vue=1 pid=(\d+) nom=(\S+)", 3, avant)
            if s and s.group(2) == "moniteur-gui":
                cible = s.group(1)
                break
        self.exige(cible is not None, "la selection clavier atteint le processus moniteur-gui (application de test non critique)")
        if not cible:
            for ligne in self.texte().splitlines():
                if "TACHES_" in ligne or "APP_GUI" in ligne:
                    print("  diag:", ligne.strip()[:200])
        if not cible:
            return
        avant = self.taille()
        self.mon.cmd("sendkey shift-delete")
        time.sleep(1)
        self.capture("taches-confirmation")
        self.mon.cmd("sendkey ret")
        a = self.attend(r"TACHES_ACTION kill pid=(\d+) signal=9 resultat=(-?\d+)", 20, avant)
        self.exige(a is not None and a.group(1) == cible and a.group(2) == "0",
                   f"SIGKILL envoye depuis le ring 3 au PID {cible}")
        # Le releve a lieu chaque seconde : un releve pris avant la mort du
        # client montre encore l'ancien total. On attend donc un releve qui
        # affiche strictement moins de fenetres, sans accepter le premier venu.
        moins = "|".join(str(n) for n in range(int(rel.group(2))))
        r2 = self.attend(rf"TACHES_RELEVE processus=(\d+) fenetres=({moins}) ", 30, avant)
        self.exige(r2 is not None,
                   f"la fenetre du Moniteur disparait apres l'arret force (releve a moins de {rel.group(2)} fenetres)")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_TACHES controles_ok={self.oks} echecs={len(self.echecs)}")
        if self.echecs:
            print("BANC_TACHES_ECHEC " + " | ".join(self.echecs))
            return 1
        print("BANC_TACHES_OK")
        return 0


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--boot", required=True)
    ap.add_argument("--sortie", default="target/taches-bureau")
    ap.add_argument("--accel", choices=("tcg", "kvm"), default="tcg")
    ap.add_argument("--smp", type=int, default=2)
    ap.add_argument("--attente-boot", type=float, default=240)
    o = ap.parse_args(argv)
    banc = Banc(o)
    try:
        banc.construit()
        banc.demarre()
        banc.joue()
    except Exception as exc:  # noqa: BLE001
        banc.echecs.append(f"exception {exc!r}")
        print(f"BANC_TACHES_ECHEC raison={exc!r}")
    finally:
        banc.arrete()
    return banc.bilan()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
