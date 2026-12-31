#!/usr/bin/env python3
"""Insights (/bin/insights-gui, anneau 3), dans QEMU : l'arbre des services du
systeme, relu chaque seconde, et le bouton du navigateur.

Une copie du meme programme sous un autre nom fait les memes gestes : le bureau
la refuse. Les captures sont a REGARDER.

  tools/ci/banc_insights.py --boot BOOT --sortie DOSSIER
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
from banc_partage import Banc as BancPartage, RACINE  # noqa: E402

GEOMETRIE = r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) fermer_x=(\d+) fermer_y=(\d+) titre=%s\b"


class Banc(BancPartage):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        vrai = (scen / "bin/insights-gui").resolve()
        subprocess.run([str(RACINE / "tools/release/build_insights.sh"), str(vrai)], check=True)
        shutil.copy(vrai, scen / "bin/imposteur")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=10\nexport BO_AUTOSTART_APP=/bin/imposteur\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def demande(self, g):
        """Choisit la derniere ligne (le navigateur est la derniere racine), puis son bouton."""
        x, y, l = map(int, g[:3])
        zone = l - 2
        arbre = zone - 340 if zone >= 1100 else zone
        self.mon.cmd("sendkey end")
        time.sleep(1)
        avant = self.taille()
        self.clique(x + 1 + arbre - 90, y + 33 + 22)
        return self.attend(r"BOUCHAUD_NAVIGATEUR_DEMANDE action=(\d) acceptee=(\d)", 10, avant)

    def joue(self):
        m = self.attend(r"(?s)INSIGHTS pret services=(\d+).*INSIGHTS pret services=(\d+)", self.o.attente_boot)
        self.exige(m is not None, "les deux fenetres sont ouvertes")
        self.exige(self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/insights-gui pid=\d+", 5) is not None, "Insights est une application, en anneau 3")
        self.exige(min(map(int, m.groups())) >= 67, f"toute la topologie est lue ({m.group(1)} services)")
        time.sleep(2)
        fenetres = re.findall(GEOMETRIE % r"[^\n]*", self.texte())
        self.capture("01-imposteur")
        r = self.demande(fenetres[-1])
        self.exige(r is not None and r.groups() == ("1", "0"), "une copie sous un autre nom est refusee")
        avant = self.taille()
        self.clique(int(fenetres[-1][4]), int(fenetres[-1][5]))
        self.exige(self.attend(r"FENETRE_FERMEE titre=", 10, avant) is not None, "elle se ferme")
        time.sleep(1.5)
        g = re.findall(GEOMETRIE % "Insights", self.texte())[0]
        self.capture("02-insights")
        time.sleep(3)
        self.capture("03-trois-secondes-apres")
        a, b = ((self.sortie / f"{n}.png").read_bytes() for n in ("02-insights", "03-trois-secondes-apres"))
        self.exige(a != b, "les chiffres avancent seuls")
        r = self.demande(g)
        self.exige(r is not None and r.groups() == ("1", "1"), "Insights, lui, est entendu")
        self.capture("04-navigateur-choisi")
        self.exige("INSIGHTS" in self.texte() and not re.search(r"KERNEL PANIC|panicked at", self.texte()), "le noyau continue")

    def bilan(self) -> int:
        print(f"BANC_INSIGHTS controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_INSIGHTS_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_INSIGHTS_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--attente-boot", type=int, default=240)
    o = p.parse_args()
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
