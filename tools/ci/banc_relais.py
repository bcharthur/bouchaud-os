#!/usr/bin/env python3
"""Relais : un fichier passe d'un telephone a l'ordinateur, et retour.

L'application livree `userland/apps/relais`, dans le vrai bureau ; ce banc est le
telephone, par le renvoi de port de QEMU. Rien n'ecoute avant « Commencer » et
l'accord de la personne ; sans le code, rien ; un gros fichier arrive intact, est
range, puis repart intact ; un envoi interrompu ne laisse rien ; un fichier recu
attend d'une ouverture a l'autre ; « Arrêter » ferme tout, et le code change.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_RELAIS_OK, ou BANC_RELAIS_ECHEC (code 1).
"""
from __future__ import annotations

import http.client
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path
from urllib.parse import quote

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_service  # noqa: E402
from banc_api_native import CIBLE  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402

FICHIER = bytes((i * i // 7 + i) % 251 for i in range(3_000_000))


class Banc(banc_service.Banc):
    def construit(self):
        scen, cible = self.sortie / "scen", (self.sortie / "cible").resolve()
        livrees = scen / "usr/share/bouchaud/applications"
        for d in (livrees, scen / "tmp", scen / "persist/.bouchaud", scen / "persist/home/root/Documents"):
            d.mkdir(parents=True, exist_ok=True)
        chaine = re.search(r'^channel *= *"(.*)"', (RACINE / "rust-toolchain.toml").read_text(), re.M).group(1)
        subprocess.run(["rustup", "target", "add", "--toolchain", chaine, CIBLE], check=False, capture_output=True)
        subprocess.run(["cargo", f"+{chaine}", "build", "--release", "-q", "--locked", "--target", CIBLE, "--features", "banc",
                        "--manifest-path", str(RACINE / "userland/apps/relais/Cargo.toml")], check=True, cwd="/",
                       env=dict(os.environ, CARGO_TARGET_DIR=str(cible)))
        shutil.copy(cible / CIBLE / "release/relais", livrees / "Relais.bo")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=0\nexport BO_AUTOSTART_APP=/usr/share/bouchaud/applications/Relais.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000
        with socket.create_server(("127.0.0.1", 0)) as s:
            self.port = s.getsockname()[1]
        self.renvois = f",hostfwd=tcp:127.0.0.1:{self.port}-:8080"

    def telephone(self, methode: str, chemin: str, corps: bytes | None = None, delai: float = 60):
        """(statut, corps, en-tetes) ; statut 0 : personne ne repond."""
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=delai)
        try:
            c.request(methode, chemin, body=corps)
            r = c.getresponse()
            return r.status, r.read(), dict(r.getheaders())
        except (OSError, http.client.HTTPException):
            return 0, b"", {}
        finally:
            c.close()

    def situe(self, depuis: int):
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) .*titre=Relais", 20, depuis)
        self.ox, self.oy, self.l, self.h = int(g.group(1)) + 1, int(g.group(2)) + 33, int(g.group(3)) - 2, int(g.group(4)) - 34
        time.sleep(0.8)

    def appuie(self, x: int, y: int) -> int:
        avant = self.taille()
        self.clique(self.ox + x, self.oy + y)
        return avant

    def commence(self, question: bool = False) -> str:
        avant = self.appuie(self.l // 2, self.h // 2 + 57)
        if question:
            self.exige(self.attend(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=voisinage", 15, avant) is not None, "« Commencer » : la personne est interrogee")
            self.capture("02-question")
            self.largeur = int((self.sortie / "02-question.ppm").read_bytes()[:20].split()[1])
            self.repond(True)
        m = self.attend(r"RELAIS lien=http://10\.0\.2\.15:8080(/\w{8})\b", 20, avant)
        self.exige(m is not None, "le code s'affiche")
        time.sleep(0.6)
        return m.group(1)

    def joue(self):
        self.exige(self.attend(r"RELAIS pret attente=0", self.o.attente_boot) is not None, "Relais s'ouvre")
        self.situe(0)
        self.capture("01-accueil")
        self.exige("BOUCHAUD_PERMISSION_DEMANDE" not in self.texte(), "sans rien demander, ni rien ouvrir")
        code = self.commence(question=True)
        self.capture("03-code")

        for chemin in ("/", "/abcdefgh", code[:-1], code + "x"):
            self.exige(self.telephone("GET", chemin)[0] == 404, f"sans le bon code, rien ({len(chemin)} signes)")
        statut, page, _ = self.telephone("GET", code)
        self.exige(statut == 200 and b"Relais" in page and b"/prendre" not in page, "le code ouvre la page ; rien a prendre encore")
        self.exige(self.telephone("GET", code + "/prendre")[0] == 404, "et rien ne se prend")

        avant = self.taille()
        self.exige(self.telephone("POST", f"{code}/donner?nom={quote('../été.bin')}", FICHIER)[0] == 200, "le telephone donne 3 Mo")
        self.exige(self.attend(r'RELAIS recu="été\.bin" octets=3000000', 20, avant) is not None, "ils arrivent, sous un nom sans chemin")
        time.sleep(0.8)
        self.capture("04-recu")
        avant = self.appuie(self.l - 24 - 206 + 60, 300 + 19)
        p = self.panneau(avant, "Enregistrer")
        self.clique(*p["valider"])
        self.exige(self.attend(r'RELAIS range=Ok\(Some\("été\.bin"\)\)', 20, avant) is not None, "la personne le range dans Documents")

        avant = self.appuie(280 + 100, 168 + 20)
        p = self.panneau(avant, "Lire")
        self.clique(*p["rang"](0))
        time.sleep(0.4)
        self.clique(*p["valider"])
        self.exige(self.attend(r'RELAIS pose="été\.bin" octets=3000000', 20, avant) is not None, "elle le propose au telephone")
        self.exige(b"/prendre" in self.telephone("GET", code)[1], "la page l'offre")
        time.sleep(0.5)
        self.capture("05-pose")
        statut, recu, tetes = self.telephone("GET", code + "/prendre")
        self.exige(statut == 200 and recu == FICHIER, "le telephone le prend : les memes octets qu'au depart")
        self.exige("%C3%A9t%C3%A9.bin" in tetes.get("Content-Disposition", ""), "sous son nom")

        avant = self.taille()
        with socket.create_connection(("127.0.0.1", self.port), timeout=20) as s:
            s.sendall(f"POST {code}/donner?nom=moitie HTTP/1.1\r\nHost: x\r\nContent-Length: 1000000\r\n\r\n".encode() + bytes(300_000))
            time.sleep(0.5)
        self.exige(self.attend(r"RELAIS interrompu=1", 40, avant) is not None, "un envoi coupe au milieu est annonce")
        self.exige(self.telephone("POST", code + "/donner?nom=a", b"x" * 10, 20)[0] == 200, "et le suivant passe")

        # Un telephone au milieu de sa demande quand la fenetre se ferme.
        ouverte = socket.create_connection(("127.0.0.1", self.port), timeout=20)
        ouverte.sendall(b"GET ")
        time.sleep(1)

        # Ferme sans l'avoir range : il attend.
        self.ferme("Relais")
        time.sleep(1)
        try:
            fin = ouverte.recv(10)
        except TimeoutError:
            fin = b"toujours ouverte"
        except OSError:
            fin = b""
        ouverte.close()
        self.exige(fin == b"", "Relais ferme : le telephone le voit aussitot")
        self.exige(self.telephone("GET", code, delai=5)[0] == 0, "la fenetre fermee, plus rien n'ecoute")
        avant = self.lance("Relais")
        self.exige(self.attend(r"RELAIS pret attente=1", 20, avant) is not None, "rouvert : le fichier recu attend, l'interrompu a disparu")
        self.situe(avant)
        neuf = self.commence()
        self.exige(neuf != code, "le code a change, sans nouvelle question")
        self.exige(self.telephone("GET", code)[0] == 404 and self.telephone("GET", neuf)[0] == 200, "l'ancien n'ouvre plus rien")
        avant = self.appuie(self.l - 24 - 52, self.h - 26)
        self.exige(self.attend(r"RELAIS arrete=1", 10, avant) is not None, "« Arrêter »")
        time.sleep(1)
        self.exige(self.telephone("GET", neuf, delai=5)[0] == 0, "ferme la porte")
        self.commence()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_RELAIS controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_RELAIS_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_RELAIS_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    sys.exit(banc_service.main(Banc))
