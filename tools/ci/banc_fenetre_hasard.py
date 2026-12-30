#!/usr/bin/env python3
"""Malmene une fenetre du vrai bureau : glisser, aimanter, agrandir,
redimensionner, reduire, au hasard mais rejouable (BOUCHAUD_FENETRE_HASARD_V1).

  tools/ci/banc_fenetre_hasard.py --boot BOOT --sortie DOSSIER --graine N --gestes N

Reussi si le noyau ne panique pas et si la souris agit encore a la fin.
Niveau de preuve : QEMU (KVM), jamais PHYSICAL.
"""
import argparse
import random
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_personnalisation import Banc as BancPerso, FATAL  # noqa: E402

LARGEUR, HAUTEUR = 1280, 720


class Banc(BancPerso):
    def cadre(self):
        g = re.findall(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())
        return tuple(map(int, g[-1]))

    def tire(self, de, *etapes):
        self.mon.va(*de)
        self.mon.bouton(True)
        x, y = de
        for nx, ny in etapes:
            n = self.hasard.randint(1, 6)
            for i in range(n):
                self.mon.bouge((nx - x) * (i + 1) // n - (nx - x) * i // n, (ny - y) * (i + 1) // n - (ny - y) * i // n)
                time.sleep(0.01)
            x, y = nx, ny
        self.mon.bouton(False)
        time.sleep(0.05)

    def joue(self):
        if not self.ouverte():
            return
        h = self.hasard = random.Random(self.o.graine)
        partout = lambda: (h.randint(-60, LARGEUR + 60), h.randint(-60, HAUTEUR + 60))
        for n in range(self.o.gestes):
            x, y, l, t = self.cadre()
            geste = h.choice(("titre", "titre", "bord", "bord", "double", "bouton", "coin_ecran"))
            print(f"GESTE {n} {geste} cadre={x},{y},{l},{t}", flush=True)
            if geste == "titre":
                self.tire((x + l // 2, y + 14), *[partout() for _ in range(h.randint(1, 4))])
            elif geste == "coin_ecran":
                self.tire((x + l // 2, y + 14), h.choice(((0, 300), (LARGEUR - 1, 300), (600, 0), (0, 0), (LARGEUR - 1, HAUTEUR - 1), (600, HAUTEUR - 1))))
            elif geste == "bord":
                cx = h.choice((x + 1, x + l // 2, x + l - 2))
                cy = h.choice((y + 1, y + t // 2, y + t - 2))
                self.tire((cx, cy), *[partout() for _ in range(h.randint(1, 3))])
            elif geste == "double":
                for _ in range(2):
                    self.clique(x + l // 2, y + 14)
            else:
                # Reduire ou agrandir ; jamais fermer.
                self.clique(x + h.choice((38, 61)), y + 16)
                time.sleep(h.choice((0.05, 0.6)))
                self.clique(LARGEUR // 2, HAUTEUR - 36)
            if FATAL.search(self.texte()) or self.cadre()[1] < 0:
                break
        self.exige(all(int(y) >= 0 for y in re.findall(r"FENETRE_GEOMETRIE x=-?\d+ y=(-?\d+)", self.texte())),
                   "la barre de titre reste a l'ecran")
        self.exige(not FATAL.search(self.texte()), f"aucune panique en {self.o.gestes} gestes, graine {self.o.graine}")

    def bilan(self) -> int:
        print("BANC_FENETRE_HASARD_" + ("ECHEC " + " | ".join(self.echecs) if self.echecs else "OK"))
        return bool(self.echecs)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--boot", type=Path, required=True)
    p.add_argument("--sortie", type=Path, required=True)
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--graine", type=int, default=1)
    p.add_argument("--gestes", type=int, default=150)
    p.add_argument("--attente-boot", type=float, default=90)
    o = p.parse_args()
    b = Banc(o)
    b.construit()
    b.demarre()
    try:
        b.joue()
    finally:
        b.arrete()
    sys.exit(b.bilan())
