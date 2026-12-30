#!/usr/bin/env python3
"""Une application native que le reseau local joint (BOUCHAUD_SERVICE_V1).

`userland/apps/essai-natif/src/service.rs` ecoute le port 8080 ; ce banc est
l'appareil d'en face, par le renvoi de port de QEMU. Rien n'ecoute avant l'accord
de la personne ; des octets nombreux et plusieurs clients a la fois reviennent
intacts ; l'accord retire, la connexion ouverte est coupee et plus rien ne repond.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_SERVICE_OK, ou BANC_SERVICE_ECHEC (code 1).
"""
from __future__ import annotations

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
import banc_api_native  # noqa: E402
from banc_api_native import compile_essai  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402


class Banc(banc_api_native.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        installees = scen / "home/atelier/Applications"
        for d in (installees, scen / "bin", scen / "tmp", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        shutil.copy(compile_essai(self.sortie / "cible", "10.0.2.2:1", "10.0.2.2:1", "10.0.2.2:1") / "essai-service", installees / "Service.bo")
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"),
                        "-I", str(RACINE / "userland/libs/mesures"), "-o", str(scen / "bin/permissions-gui"),
                        str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=17\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Service.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000
        with socket.create_server(("127.0.0.1", 0)) as s:
            self.port = s.getsockname()[1]
        self.renvois = f",hostfwd=tcp:127.0.0.1:{self.port}-:8080"

    def client(self, delai: float = 30) -> socket.socket:
        s = socket.create_connection(("127.0.0.1", self.port), timeout=delai)
        s.settimeout(delai)
        return s

    def echange(self, n: int, graine: int = 0, delai: float = 60) -> bool:
        """Envoie `n` octets, attend les memes a l'envers."""
        envoi = bytes((i * 7 + i // 251 + graine) % 256 for i in range(n))
        try:
            with self.client(delai) as s:
                s.sendall(n.to_bytes(4, "big") + envoi)
                recu = b""
                while bloc := s.recv(65536):
                    recu += bloc
            return recu == envoi[::-1]
        except OSError:
            return False

    def sonde_service(self, nom: str, delai: float = 30, depuis: int = 0) -> str | None:
        m = self.attend(rf"SONDE_SERVICE {nom}=(\S*)", delai, depuis)
        return m.group(1) if m else None

    def joue(self):
        q = self.attend(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=voisinage.*", self.o.attente_boot)
        self.exige(q is not None and "port 8080" in q.group(0), "ouvrir un port : la personne est interrogee, port nomme")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=Permissions", 30)
        self.exige(self.sonde_service("autre_port") == "Some(Refuse)", "un port que le manifeste n'annonce pas : refuse")
        self.exige(not self.echange(10, delai=3), "avant la reponse, rien n'ecoute")
        self.capture("01-question")
        self.largeur = int((self.sortie / "01-question.ppm").read_bytes()[:20].split()[1])
        self.repond(True)
        self.exige(self.sonde_service("pret") == "1", "permise : elle ecoute")
        self.exige(self.sonde_service("deux_fois") == "Some(ExisteDeja)", "un port deja pris le dit")
        self.exige(self.sonde_service("adresse") == "10.0.2.15:8080", "elle sait dire ou la joindre")

        self.exige(self.echange(11), "un appareil s'y connecte et recoit sa reponse")
        self.exige(self.echange(0), "meme pour ne rien envoyer")
        self.exige(self.echange(1_000_000), "1 Mo aller et retour, intact")
        faits: list[bool] = []
        fils = [threading.Thread(target=lambda i=i: faits.append(self.echange(60_000, i))) for i in range(12)]
        for f in fils:
            f.start()
        for f in fils:
            f.join(120)
        self.exige(faits == [True] * 12, f"douze clients a la fois, chacun le sien ({faits.count(True)}/12)")
        with self.client() as s:
            s.sendall((100).to_bytes(4, "big") + b"coupe")
        self.exige(self.sonde_service("perdu") is not None, "un client qui raccroche au milieu est une erreur, pas une reponse")
        self.exige(self.echange(500), "et les suivants sont servis")

        # Changer d'avis.
        lignes = re.findall(r"PERMISSIONS_BOUTON application=(\d+) permission=voisinage etat=1 x=\d+ y=\d+ nom=Service\b", self.texte())
        self.exige(bool(lignes) and g is not None, "l'application Permissions montre l'acces")
        self.numero, self.ox, self.oy = lignes[-1], int(g.group(1)) + 1, int(g.group(2)) + 33
        self.clique(self.ox + 60, self.oy + 480)
        time.sleep(0.8)
        self.capture("02-permissions")
        ouverte, avant = self.client(20), self.taille()
        ouverte.sendall((100).to_bytes(4, "big") + b"en cours")
        time.sleep(1)
        self.exige(self.interrupteur("voisinage", avant) is not None, "la personne le retire")
        self.exige(self.sonde_service("guichet", 20, avant) == "Refuse", "l'application n'ecoute plus")
        try:
            fin = ouverte.recv(10)
        except TimeoutError:
            fin = b"toujours ouverte"
        except OSError:
            fin = b""
        self.exige(fin == b"", "et la connexion deja ouverte est coupee")
        self.exige(not self.echange(10, delai=5), "plus personne ne la joint")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_SERVICE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_SERVICE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_SERVICE_OK")
        return bool(self.echecs)


def main(banc=Banc) -> int:
    p = argparse.ArgumentParser(description=sys.modules[banc.__module__].__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--accel", default="tcg", choices=["tcg", "kvm"])
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--attente-boot", type=int, default=180)
    b = banc(p.parse_args())
    b.construit()
    b.demarre()
    try:
        b.joue()
    finally:
        b.arrete()
    return b.bilan()


if __name__ == "__main__":
    sys.exit(main())
