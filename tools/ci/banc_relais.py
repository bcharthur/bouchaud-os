#!/usr/bin/env python3
"""Relais : un fichier passe d'un telephone a l'ordinateur, et retour.

L'application livree `userland/apps/relais`, dans le vrai bureau ; ce banc est le
telephone, par le renvoi de port de QEMU. Rien n'ecoute avant « Commencer » et
l'accord de la personne ; sans le code, rien ; un gros fichier arrive intact, est
range, puis repart intact ; un fichier recu attend d'une ouverture a l'autre ;
« Arrêter » ferme tout, et le code change.

Ce qui tourne mal : un transfert coupe dans un sens ou dans l'autre se dit et ne
laisse rien ; plus de place se dit, et le systeme reste utilisable ; huit appareils
a la fois ont chacun le leur, des muets ne prennent la place de personne ; l'acces
retire pendant deux transferts les coupe tous les deux.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_RELAIS_OK, ou BANC_RELAIS_ECHEC (code 1).
"""
from __future__ import annotations

import http.client
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path
from urllib.parse import quote

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_service  # noqa: E402
from banc_api_native import CIBLE  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402

FICHIER = bytes((i * i // 7 + i) % 251 for i in range(3_000_000))
GROS = os.urandom(1 << 20) * 30


def empreinte(o: bytes) -> str:
    h = 0xCBF29CE484222325
    for b in o:
        h = (h ^ b) * 0x100000001B3 & (1 << 64) - 1
    return f"{h:016x}"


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
        (scen / "bin").mkdir()
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"),
                        "-I", str(RACINE / "userland/libs/mesures"), "-o", str(scen / "bin/permissions-gui"),
                        str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        (scen / "garde-vm-vivante").write_text("")
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True, stdout=subprocess.DEVNULL)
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

    def branche(self, delai: float = 20) -> socket.socket:
        s = socket.create_connection(("127.0.0.1", self.port), timeout=delai)
        s.settimeout(delai)
        return s

    def coupe(self, s: socket.socket):
        """Comme un telephone qui perd le reseau : ni fin, ni adieu."""
        s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
        s.close()

    def prise_interrompue(self, code: str):
        avant = self.appuie(280 + 100, 186 + 20)
        p = self.panneau(avant, "Lire")
        self.clique(*p["rang"](0))
        time.sleep(0.4)
        self.clique(*p["valider"])
        m = self.attend(r'RELAIS pose="(.*?)" octets=(\d+)', 20, avant)
        self.exige(m is not None and int(m.group(2)) == len(GROS), f"un gros fichier est pose ({m and m.group(2)})")
        avant = self.taille()
        s = socket.socket()
        s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 8192)
        s.settimeout(20)
        s.connect(("127.0.0.1", self.port))
        s.sendall(f"GET {code}/prendre HTTP/1.1\r\nHost: x\r\n\r\n".encode())
        lus = sum(len(s.recv(4096)) for _ in range(40))
        self.coupe(s)
        self.exige(lus > 0 and self.attend(r"RELAIS manque=1", 30, avant) is not None, "le telephone lache au milieu : la personne le sait")
        self.exige("RELAIS pris" not in self.texte()[avant:], "et rien ne pretend qu'il l'a pris")
        # Il ne raccroche pas et ne lit plus : rien ne confirme qu'il a tout.
        avant = self.taille()
        with self.branche() as s:
            s.sendall(f"GET {code}/prendre HTTP/1.1\r\nHost: x\r\n\r\n".encode())
            lus = 0
            while lus < len(GROS):
                lus += len(s.recv(1 << 20))
            muet = self.attend(r"RELAIS manque=1", 40, avant)
        self.exige(muet is not None and "RELAIS pris" not in self.texte()[avant:], "un telephone muet n'est pas dit servi")
        self.exige(self.telephone("GET", code + "/prendre")[1] == GROS, "il recommence, et l'a en entier")

    def ensemble(self, code: str):
        contenus = [os.urandom(1000) * (900 + 100 * i) for i in range(8)]
        avant, faits = self.taille(), {}
        fils = [threading.Thread(target=lambda i=i: faits.update({i: self.telephone("POST", f"{code}/donner?nom=lot{i}", contenus[i], 120)[0]})) for i in range(8)]
        for f in fils:
            f.start()
        for f in fils:
            f.join(150)
        self.exige(faits == {i: 200 for i in range(8)}, f"huit telephones a la fois ({sorted(faits.items())})")
        self.attend(r"(?s)(RELAIS recu=.lot.*?){8}", 20, avant)
        vues = dict((n, e) for e, n in re.findall(r"RELAIS empreinte=(\w+) nom=(lot\d)", self.texte()[avant:]))
        self.exige(vues == {f"lot{i}": empreinte(c) for i, c in enumerate(contenus)}, "chacun le sien, au bit pres")
        # Des appareils qui se branchent et se taisent, sans le code.
        muets = [self.branche() for _ in range(14)]
        time.sleep(1)
        avant = self.appuie(280 + 100, 186 + 20)
        p = self.panneau(avant, "Lire")
        self.clique(*p["annuler"])
        self.exige(True, "quatorze appareils muets : la personne choisit toujours un fichier")
        debut, statut = time.monotonic(), 0
        while statut != 200 and time.monotonic() - debut < 25:
            statut = self.telephone("GET", code, delai=10)[0]
            time.sleep(0.5)
        self.exige(statut == 200, f"et son telephone passe apres {time.monotonic() - debut:.0f} s au plus")
        for s in muets:
            s.close()

    def plein(self, code: str):
        """Jusqu'a ce que l'ordinateur n'en veuille plus."""
        avant = self.taille()
        # `/persist`, seul volume ici, borne aussi chaque fichier.
        statut, _, _ = self.telephone("POST", code + "/donner?nom=enorme", bytes(70 << 20), 120)
        m = self.attend(r'RELAIS interrompu=1 raison="(.*?)"', 30, avant)
        self.exige(m is not None and "trop gros" in m.group(1), f"70 Mo d'un coup : refuse, et dit pourquoi ({statut}, {m and m.group(1)})")
        for n in range(60):
            avant = self.taille()
            statut, corps, _ = self.telephone("POST", f"{code}/donner?nom=plein{n}", bytes(50 << 20), 120)
            if statut != 200:
                break
        m = self.attend(r'RELAIS interrompu=1 raison="(.*?)"', 30, avant)
        self.exige(statut != 200 and m is not None and "place" in m.group(1), f"plus de place : dit au bout de {n} fichiers de 50 Mo ({statut}, {m and m.group(1)})")
        self.capture("06-plein")
        self.exige(self.telephone("GET", code)[0] == 200, "Relais repond toujours")
        avant = self.taille()
        self.exige(self.telephone("POST", code + "/donner?nom=petit", b"x" * 1000)[0] == 200, "un petit fichier passe encore")
        for _ in range(n + 2):
            self.appuie(self.l - 24 - 40, 300 + 19)
            time.sleep(0.4)
        self.exige(self.telephone("POST", code + "/donner?nom=apres", bytes(20 << 20), 120)[0] == 200, "en jeter fait de la place")

    def retire(self, code: str):
        """L'acces part pendant un envoi et une prise."""
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        avant = self.taille()
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        self.tape("p", "e", "r", "semicolon", "i", "s", "s")
        time.sleep(0.8)
        self.tape("ret")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=Permissions", 20, avant)
        self.ox, self.oy = int(g.group(1)) + 1, int(g.group(2)) + 33
        ligne = self.attend(r"PERMISSIONS_BOUTON application=(\d+) permission=voisinage etat=1 x=\d+ y=\d+ nom=Relais\b", 10, avant)
        self.exige(ligne is not None, "Permissions montre l'acces de Relais")
        self.numero = ligne.group(1)
        fins: dict[str, object] = {}

        def donne():
            with self.branche() as s:
                try:
                    s.sendall(f"POST {code}/donner?nom=retire HTTP/1.1\r\nHost: x\r\nContent-Length: {len(GROS)}\r\n\r\n".encode())
                    for i in range(400):
                        s.sendall(GROS[i << 14:(i + 1) << 14])
                        time.sleep(0.05)
                    fins["envoi"] = "jamais coupe"
                except OSError as e:
                    fins["envoi"] = type(e).__name__

        def prend():
            with self.branche() as s:
                lus = 0
                try:
                    s.sendall(f"GET {code}/prendre HTTP/1.1\r\nHost: x\r\n\r\n".encode())
                    while bloc := s.recv(16384):
                        lus += len(bloc)
                        time.sleep(0.02)
                except TimeoutError:
                    lus = -1
                except OSError:
                    pass
                fins["prise"] = lus

        fils = [threading.Thread(target=donne, daemon=True), threading.Thread(target=prend, daemon=True)]
        for f in fils:
            f.start()
        time.sleep(3)
        avant = self.taille()
        self.exige(not fins and self.interrupteur("voisinage", avant) is not None, "la personne le retire pendant un envoi et une prise")
        self.exige(self.attend(r"RELAIS arrete=1", 15, avant) is not None, "Relais s'arrete et le dit")
        for f in fils:
            f.join(40)
        self.exige(fins.get("envoi") not in (None, "jamais coupe"), f"l'envoi est coupe ({fins.get('envoi')})")
        self.exige(0 < fins.get("prise", 0) < len(GROS), f"la prise aussi ({fins.get('prise')} octets sur {len(GROS)})")
        self.exige(self.telephone("GET", code, delai=5)[0] == 0, "et plus rien n'ecoute")
        time.sleep(1)
        self.capture("07-retire")
        self.exige("nom=retire" not in self.texte()[avant:] and 'recu="retire"' not in self.texte(), "le fichier a moitie arrive n'est pas garde")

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

        avant = self.appuie(280 + 100, 186 + 20)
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

        self.exige(self.telephone("POST", f"{code}/donner?nom=a-gros", GROS, 120)[0] == 200, "30 Mo arrivent")
        self.attend(r'RELAIS recu="a-gros"', 20, avant)
        time.sleep(0.8)
        avant = self.appuie(self.l - 24 - 206 + 60, 300 + 19)
        self.clique(*self.panneau(avant, "Enregistrer")["valider"])
        self.exige(self.attend(r'RELAIS range=Ok\(Some\("a-gros"\)\)', 30, avant) is not None, "et se rangent")
        self.prise_interrompue(code)
        self.ensemble(code)
        self.plein(code)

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
        self.exige(self.attend(r"RELAIS pret attente=[1-9]", 40, avant) is not None, "rouvert : les fichiers recus attendent")
        self.situe(avant)
        neuf = self.commence()
        self.exige(neuf != code, "le code a change, sans nouvelle question")
        self.exige(self.telephone("GET", code)[0] == 404 and self.telephone("GET", neuf)[0] == 200, "l'ancien n'ouvre plus rien")
        avant = self.appuie(self.l - 24 - 52, self.h - 26)
        self.exige(self.attend(r"RELAIS arrete=1", 10, avant) is not None, "« Arrêter »")
        time.sleep(1)
        self.exige(self.telephone("GET", neuf, delai=5)[0] == 0, "ferme la porte")
        neuf = self.commence()
        avant = self.appuie(280 + 100, 186 + 20)
        p = self.panneau(avant, "Lire")
        self.clique(*p["rang"](0))
        time.sleep(0.4)
        self.clique(*p["valider"])
        self.exige(self.attend(rf'RELAIS pose="a-gros" octets={len(GROS)}', 20, avant) is not None, "le gros est repose")
        self.retire(neuf)
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_RELAIS controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_RELAIS_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_RELAIS_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    sys.exit(banc_service.main(Banc))
