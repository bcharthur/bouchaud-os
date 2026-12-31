#!/usr/bin/env python3
"""Personnalisation dans le vrai bureau : chaque choix s'applique, se garde et
revient au demarrage suivant (BOUCHAUD_PERSONNALISATION_V1).

  tools/ci/banc_personnalisation.py --boot BOOT --sortie DOSSIER

Les clics visent les commandes que l'application declare elle-meme
(PERSO_ZONE) ; le noyau dit ce qu'il a accepte (BOUCHAUD_PERSONNALISATION).
Niveau de preuve : QEMU (KVM), jamais PHYSICAL. Captures a REGARDER.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL, Moniteur  # noqa: E402
from banc_bureau_utilisable import Banc as BancUtilisable  # noqa: E402
from run_atelier_durable import disque as disque_durable  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
KIND = 22


class Banc(BancUtilisable):
    # Ce qu'un banc branche en plus.
    materiel = []

    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", "userland/libs/police", "-I",
                        "userland/libs/mesures", "-o", str(scen / "bin/personnalisation-gui"),
                        "userland/apps/personnalisation/personnalisation-gui.c"], cwd=RACINE, check=True)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text(f"export BO_ATELIER_OUVRE={KIND}\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["sh", "userland/apps/visuels/construit.sh", str(scen / "bin/visuels-widgets")], cwd=RACINE, check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices")
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)
        disque_durable(self.sortie / "nvme.img")

    def demarre(self):
        self.socket = tempfile.mktemp(prefix="bo-perso-", suffix=".sock")
        self.log.unlink(missing_ok=True)
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-m", "2048", "-smp", str(self.o.smp),
             "-drive", f"format=raw,snapshot=on,file={self.o.boot}", "-drive", f"format=raw,snapshot=on,file={self.disque}",
             "-drive", f"format=raw,if=none,id=n,cache=writeback,file={self.sortie / 'nvme.img'}",
             "-device", "nvme,drive=n,serial=ATELIER", "-display", "none", "-no-reboot",
             "-monitor", f"unix:{self.socket},server,nowait", "-serial", f"file:{self.log}", *self.materiel],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mon = Moniteur(self.socket)

    # --- l'application ---------------------------------------------------------
    def ouverte(self) -> bool:
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) .*titre=Personnalisation", self.o.attente_boot)
        vu = g is not None and self.attend(r"PERSO_ZONE cle=origine", 20) is not None
        self.exige(vu, "la fenetre s'ouvre")
        if vu:
            self.ox, self.oy = int(g.group(1)) + 1, int(g.group(2)) + 33
            self.lis_zones(0)
            time.sleep(2)
        return vu

    def lis_zones(self, depuis: int):
        self.zones = [(m.group(1), *map(int, m.groups()[1:])) for m in re.finditer(
            r"PERSO_ZONE cle=(\S+) valeur=(-?\d+) x=(\d+) y=(\d+) l=(\d+) h=(\d+)", self.texte()[depuis:])]

    def zone(self, cle: str, valeur: int | None = None):
        return next(z for z in self.zones if z[0] == cle and valeur in (None, z[1]))

    def page(self, rang: int):
        depuis = self.taille()
        _, _, x, y, l, h = self.zone("page", rang)
        self.clique(self.ox + x + l // 2, self.oy + y + h // 2)
        self.exige(self.attend(rf"PERSO_PAGE rang={rang}[\s\S]*PERSO_ZONE cle=origine", 5, depuis) is not None, f"page {rang}")
        self.lis_zones(depuis)

    def accepte(self, demande: str, depuis: int):
        self.exige(self.attend(rf"BOUCHAUD_PERSONNALISATION {re.escape(demande)} ok=1", 5, depuis) is not None, demande)

    def choisit(self, cle: str, zone: int | None, demande: str):
        depuis = self.taille()
        _, _, x, y, l, h = self.zone(cle, zone)
        self.clique(self.ox + x + l // 2, self.oy + y + h // 2)
        self.accepte(demande, depuis)

    def tire(self, cle: str, part: float, demande: str):
        """Prend le curseur au milieu, le mene a `part` de sa piste, puis lache."""
        depuis = self.taille()
        _, _, x, y, l, h = self.zone(cle)
        yy = self.oy + y + h // 2
        self.mon.va(self.ox + x + l // 2, yy)
        time.sleep(0.3)
        self.mon.bouton(True)
        time.sleep(0.2)
        self.mon.bouge(int(l * (part - 0.5)), 0)
        time.sleep(0.4)
        self.mon.bouton(False)
        time.sleep(0.3)
        self.accepte(demande, depuis)

    # --- la loupe ----------------------------------------------------------------
    def image(self, nom: str):
        """Les pixels de l'ecran : (largeur, octets RVB)."""
        self.capture(nom)
        entete, _, reste = (self.sortie / f"{nom}.ppm").read_bytes().partition(b"\n255\n")
        return int(entete.split()[1]), reste

    def loupe(self):
        """A 200 %, l'ecran montre le meme pixel sous le pointeur, et chaque pixel
        voisin deux fois plus loin."""
        x, y = self.ox + 330, self.oy + 90  # au milieu d'un texte
        self.mon.va(x, y)
        time.sleep(0.6)
        l, avant = self.image("08c-taille-normale")
        for i, touche in enumerate(("equal", "equal", "equal"), 1):
            depuis = self.taille()
            self.mon.cmd(f"sendkey ctrl-alt-{touche}")
            self.accepte(f"zoom={i}", depuis)
            time.sleep(0.3)
        time.sleep(0.6)
        _, apres = self.image("08d-loupe-200")
        px = lambda v, a, b: v[3 * (b * l + a):3 * (b * l + a) + 3]
        points = [(i, j) for i in range(-120, 101) for j in range(-24, 25) if abs(i) > 22 or abs(j) > 22]  # hors du pointeur
        egaux = sum(all(abs(p - q) <= 3 for p, q in zip(px(avant, x + i, y + j), px(apres, x + 2 * i, y + 2 * j))) for i, j in points)
        nets = len({px(avant, x + i, y + j) for i, j in points})
        self.exige(nets > 8 and egaux >= len(points) * 0.99, f"l'ecran est agrandi autour du pointeur ({egaux}/{len(points)}, {nets} couleurs)")
        # Cliquer sous la loupe tombe juste.
        self.choisit("zoom", 2, "zoom=2")
        depuis = self.taille()
        self.mon.cmd("sendkey ctrl-alt-0")  # « à », sans Maj, sur un clavier francais
        self.accepte("zoom=0", depuis)
        time.sleep(0.6)
        self.choisit("zoom", 2, "zoom=2")

    def sans_souris(self):
        """BOUCHAUD_POINTEUR_CLAVIER_V1 : la souris ne sert plus ; des fleches menent a
        l'interrupteur du contraste, Entree le bascule."""
        _, _, x, y, l, h = self.zone("contraste")
        self.mon.va(self.ox + x + l // 2 - 40, self.oy + y + h // 2 + 40)
        time.sleep(0.5)
        depuis = self.taille()
        self.mon.cmd("sendkey ret")
        time.sleep(0.6)
        self.exige("BOUCHAUD_PERSONNALISATION" not in self.texte()[depuis:], "Entree seule ne clique pas")
        for touche in ("right", "up"):
            for _ in range(10):
                self.mon.cmd(f"sendkey ctrl-alt-{touche} 60")
                time.sleep(0.25)
        for demande in ("contraste=0", "contraste=1"):
            depuis = self.taille()
            self.mon.cmd("sendkey ctrl-alt-ret")
            self.accepte(demande, depuis)
            time.sleep(0.4)

    def joue(self):
        if not self.ouverte():
            return
        self.capture("01-origine")
        self.choisit("accent", 0xF0883E, "accent=f0883e")
        time.sleep(1)
        self.capture("02-orange")
        self.choisit("sombre", 0, "sombre=0")
        time.sleep(1)
        self.capture("03-clair")
        self.choisit("sombre", 1, "sombre=1")
        self.page(1)
        self.capture("04-verre")
        self.tire("verre", 0.0, "verre=30")
        self.choisit("contour", 2, "contour=2")
        time.sleep(0.6)
        self.capture("05-transparent")
        self.tire("verre", 1.0, "verre=95")
        self.tire("coins", 0.0, "coins=0")
        self.tire("ombres", 0.0, "ombres=0")
        self.choisit("contour", 0, "contour=0")
        self.choisit("flou", 2, "flou=2")
        time.sleep(0.6)
        self.capture("06-plein-carre")
        self.page(2)
        self.choisit("vitesse", 2, "vitesse=2")
        self.choisit("souple", None, "souple=0")
        self.capture("07-mouvement")
        self.page(3)
        self.choisit("processeur", None, "processeur=0")
        self.choisit("calendrier", None, "calendrier=0")
        time.sleep(0.8)
        self.capture("08a-sans-calendrier")
        self.choisit("controle", None, "controle=0")
        self.choisit("machine", None, "machine=0")
        self.tire("loupe", 0.0, "loupe=0")
        time.sleep(0.8)
        self.capture("08-barre")
        self.page(4)
        self.choisit("contraste", None, "contraste=1")
        time.sleep(0.8)
        self.capture("08b-contraste")
        self.sans_souris()
        self.loupe()
        self.page(5)
        self.choisit("barre", 11, "barre=6,0,1,9,4,3,7,16,8,11")
        self.choisit("barre", 0, "barre=6,1,9,4,3,7,16,8,11")
        time.sleep(0.8)
        self.capture("09-applications")
        self.exige(self.attend(r"BOUCHAUD_PERSONNALISATION gardee=1", 5) is not None, "les choix sont ecrits")
        time.sleep(3)
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def rejoue(self):
        """Apres redemarrage."""
        self.exige(self.attend(r"BOUCHAUD_PERSONNALISATION relue lignes=23", self.o.attente_boot) is not None, "les vingt-trois choix sont relus")
        if not self.ouverte():
            return
        self.capture("10-redemarre")
        self.page(1)
        depuis = self.taille()
        _, _, x, y, l, h = self.zone("origine")
        for _ in range(2):
            self.clique(self.ox + x + l // 2, self.oy + y + h // 2)
        self.accepte("origine=1", depuis)
        time.sleep(1.5)
        self.capture("11-remis")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_PERSONNALISATION controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_PERSONNALISATION_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_PERSONNALISATION_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--attente-boot", type=int, default=90)
    o = p.parse_args()
    b = Banc(o)
    b.construit()
    for etape in (b.joue, b.rejoue):
        b.demarre()
        try:
            etape()
        finally:
            b.arrete()
            shutil.copy(b.log, b.sortie / f"serie-{etape.__name__}.log")
    return b.bilan()


if __name__ == "__main__":
    sys.exit(main())
