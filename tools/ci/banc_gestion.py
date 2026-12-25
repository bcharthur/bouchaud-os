#!/usr/bin/env python3
"""Energie, Stockage et Connexions dans le vrai bureau, une a la fois (KVM).

  tools/ci/banc_gestion.py --boot BOOT --sortie DOSSIER

Stockage doit retrouver au fichier pres un dossier fabrique ici ; Connexions,
a l'octet pres, ce que la sonde a echange avec un serveur de l'hote. QEMU n'a pas
de mesure de puissance : Energie doit dire « non mesuree », jamais zero.

Niveau de preuve : QEMU (KVM), jamais PHYSICAL. Captures a REGARDER.
"""
import argparse
import os
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_assistant import RACINE, Banc as BancAssistant  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402

KINDS = {"energie": 19, "stockage": 20, "connexions": 21}
FICHIERS = {"gros/film": 3_000_000, "gros/dossier/copie": 1_500_000, "petit/note": 1234, "seul": 77}


def serveur() -> int:
    """Recoit 1000 octets, en rend 5000, garde la voie ouverte."""
    s = socket.create_server(("127.0.0.1", 0))

    def sert():
        gardees = []
        while True:
            c, _ = s.accept()
            recu = 0
            while recu < 1000 and (m := c.recv(4096)):
                recu += len(m)
            c.sendall(b"y" * 5000)
            gardees.append(c)
    threading.Thread(target=sert, daemon=True).start()
    return s.getsockname()[1]


class Banc(BancAssistant):
    def __init__(self, o, app: str, port: int):
        self.app, self.port = app, port
        super().__init__(o)

    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        cc = ["musl-gcc", "-O2", "-static-pie", "-fPIE"]
        subprocess.run(cc + ["-I", "userland/libs/police", "-I", "userland/libs/mesures", "-o", str(scen / f"bin/{self.app}-gui"),
                             f"userland/apps/{self.app}/{self.app}-gui.c"], cwd=RACINE, check=True)
        subprocess.run(cc + [f"-DPORT={self.port}", "-o", str(scen / "bin/correspondants-probe"),
                             "tools/userland/correspondants-probe.c"], cwd=RACINE, check=True)
        for nom, taille in FICHIERS.items():
            f = scen / "essai" / nom
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(b"\0" * taille)
        (scen / "garde-vm-vivante").write_text("")
        auto = f"export BO_ATELIER_OUVRE={KINDS[self.app]}\n"
        if self.app == "connexions":
            auto += "export BO_AUTOSTART_APP=/bin/correspondants-probe\n"
        (scen / "autorun").write_text(auto + "desktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def joue(self):
        titre = {"energie": "Énergie", "stockage": "Stockage", "connexions": "Connexions"}[self.app]
        g = self.attend(rf"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) .*titre={titre}", self.o.attente_boot)
        self.exige(g is not None, f"{titre} s'ouvre")
        if g:
            self.ox, self.oy = int(g.group(1)) + 1, int(g.group(2)) + 33
            self.l = int(g.group(3)) - 2
            getattr(self, self.app)()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def energie(self):
        r = self.attend(r"ENERGIE_RELEVE puissance=(\S+) limite=\d+ temperature=\d+ programmes=(\d+)", 15)
        self.exige(r is not None and r.group(1) == "NA", "sans capteur, la puissance est dite non mesuree")
        self.exige(r is not None and int(r.group(2)) > 0, "les programmes sont releves")
        time.sleep(6)
        self.capture("energie")

    def stockage(self):
        r = self.attend(r"STOCKAGE_FINI chemin=/ octets=(\d+) fichiers=(\d+) elements=(\d+)", 60)
        self.exige(r is not None and int(r.group(1)) > sum(FICHIERS.values()), "tout le disque est parcouru")
        time.sleep(1)
        self.capture("stockage-1")
        # Le dossier d'essai (4,5 Mo) vient juste apres /usr.
        depuis = self.taille()
        self.clique(self.ox + 60, self.oy + 191)
        r = self.attend(r"STOCKAGE_FINI chemin=(\S+) octets=(\d+) fichiers=(\d+) elements=(\d+)", 20, depuis)
        vu = r and r.groups()
        self.exige(vu == ("/essai", str(sum(FICHIERS.values())), "4", "3"), f"le dossier d'essai est compte juste ({vu})")
        time.sleep(1)
        self.capture("stockage-2")
        self.clique(self.ox + self.l - 80, self.oy + 25)
        time.sleep(1.2)
        self.capture("stockage-3")
        depuis = self.taille()
        self.clique(self.ox + 60, self.oy + 25)
        self.exige(self.attend(r"STOCKAGE_FINI chemin=/ ", 60, depuis) is not None, "« Remonter » revient a la racine")

    def connexions(self):
        r = self.attend(r"CORRESPONDANTS serveur=(\d) emis=(-?\d+) recus=(\d+)", 60)
        self.exige(r is not None and r.groups() == ("1", "1000", "5000"), f"la sonde a parle au serveur ({r and r.groups()})")
        nom = self.attend(r"CORRESPONDANTS nom octets=(-?\d+) web=(\d)", 60)
        time.sleep(3)
        releves = re.findall(r"CONNEXIONS_RELEVE lignes=(\d+) ouvertes=(\d+) nommees=(\d+)", self.texte())
        self.exige(bool(releves) and int(releves[-1][1]) >= 1, f"la connexion est montree ouverte ({releves[-1:]})")
        r = self.attend(r"CORRESPONDANTS releve (\S+)\t\d+\ttcp\t10\.0\.2\.2\t(\d+)\t\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t", 10)
        vu = r and r.groups()[1:]
        self.exige(vu == (str(self.port), "1", "1", "5000", "1000"), f"et comptee a l'octet pres ({vu})")
        if nom and nom.group(2) == "1":
            self.exige(int(releves[-1][2]) >= 1, "le correspondant porte le nom demande")
        else:
            print("NOT_RUN le nom : pas d'Internet sur l'hote")
        self.clique(self.ox + 90, self.oy - 16)  # devant la fenetre vide de la sonde
        time.sleep(1.2)
        self.capture("connexions-1")
        self.clique(self.ox + 260, self.oy + 25)
        time.sleep(1.5)
        self.capture("connexions-2")

    def bilan(self) -> int:
        print(f"BANC_GESTION_{self.app.upper()} controles_ok={self.oks} echecs={len(self.echecs)}")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--app", choices=KINDS, action="append")
    p.add_argument("--smp", type=int, default=6)
    p.add_argument("--attente-boot", type=int, default=120)
    o = p.parse_args()
    o.modele = o.moteur = None
    base, port, rate = Path(o.sortie), serveur(), 0
    for app in o.app or KINDS:
        o.sortie = str(base / app)
        b = Banc(o, app, port)
        b.construit()
        b.demarre()
        try:
            b.joue()
        finally:
            b.arrete()
        rate += b.bilan()
    print("BANC_GESTION_ECHEC" if rate else "BANC_GESTION_OK")
    return bool(rate)


if __name__ == "__main__":
    sys.exit(main())
