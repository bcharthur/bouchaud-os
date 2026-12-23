#!/usr/bin/env python3
"""La fenetre Logiciels contre un faux bureau, avec un `bopkg` lent.

    tools/ci/essai_logiciels.py            (gcc et musl requis, sans privilege)

Verifie qu'une installation ne fige pas la fenetre, qu'elle survit a des
messages recus pendant l'installation, et que deux clics lus d'un coup visent
la bonne ligne.
"""
import os
import pathlib
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time

RACINE = pathlib.Path(__file__).resolve().parents[2]
W, H, VH = 640, 472, 440
TOUCHE, POINTEUR, FERME = 0x103, 0x104, 0x106
BOPKG = """#include <stdio.h>
#include <unistd.h>
int main(int c, char **v) { FILE *f = fopen("/ordres", "a"); fprintf(f, "%s %s\\n", v[1], c > 2 ? v[2] : "");
  fclose(f); usleep(400000); return 0; }
"""


def verifie(vrai, nom):
    print(("ok    " if vrai else "ECHEC ") + nom)
    if not vrai:
        sys.exit(1)


class Fenetre:
    def __init__(self, racine):
        self.bureau, app = socket.socketpair()
        self.surface = os.memfd_create("surface", 0)
        os.ftruncate(self.surface, W * H * 4)
        env = {"BO_GUI_FD": str(app.fileno()), "BO_SURFACE_FD": str(self.surface), "BO_SURFACE_WIDTH": str(W),
               "BO_SURFACE_HEIGHT": str(H), "BO_SURFACE_STRIDE": str(W * 4)}
        self.p = subprocess.Popen(["unshare", "-r", "chroot", str(racine), "/lg"],
                                  env={**env, "PATH": os.environ["PATH"]}, pass_fds=(app.fileno(), self.surface),
                                  stderr=subprocess.DEVNULL)
        app.close()
        # Le bureau lit ce que l'application annonce ; sinon la socket se remplit.
        threading.Thread(target=self.vide, daemon=True).start()
        time.sleep(0.6)

    def vide(self):
        while self.bureau.recv(65536):
            pass

    def envoie(self, *messages):
        self.bureau.sendall(b"".join(struct.pack("<IHHII", 0x55474F42, 1, g, len(c), 1) + c for g, c in messages))

    def barre(self):
        return os.pread(self.surface, 480, ((VH - 11) * W + W - 132) * 4)

    def finie(self, delai=8):
        """La barre ne bouge plus."""
        fin = time.time() + delai
        while time.time() < fin:
            avant = self.barre()
            time.sleep(0.25)
            if self.barre() == avant:
                return True
        return False


def clic(x, y):
    return [(POINTEUR, struct.pack("<IiiI", 1, x, y, b)) for b in (0, 1, 0)]


ENTREE = (TOUCHE, struct.pack("<5I", 1, 1, 0, 0, 1))

with tempfile.TemporaryDirectory() as d:
    r = pathlib.Path(d, "r")
    for x in ("bin", "Downloads", "var/lib/bopkg", "tmp"):
        (r / x).mkdir(parents=True)
    subprocess.run([RACINE / "userland/apps/logiciels/build.sh", r / "lg"], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    pathlib.Path(d, "b.c").write_text(BOPKG)
    subprocess.run(["gcc", "-static", "-o", r / "bin/bopkg", pathlib.Path(d, "b.c")], check=True)
    for nom in ("aaa-1.0-r0.apk", "bbb-1.0-r0.apk"):
        (r / "Downloads" / nom).touch()
    ordres = r / "ordres"

    f = Fenetre(r)
    verifie(f.finie(1), "au repos, rien ne bouge")
    f.envoie(ENTREE)
    time.sleep(0.3)
    vues = set()
    for _ in range(8):
        vues.add(f.barre())
        time.sleep(0.05)
    verifie(len(vues) > 4, f"barre en mouvement pendant l'installation ({len(vues)} images)")
    f.envoie(*clic(300, 60), ENTREE)
    verifie(f.finie() and f.p.poll() is None, "vivante apres l'installation et des clics recus pendant")

    # Choisir la seconde ligne puis « Installer », dans une seule lecture.
    ordres.unlink()
    lignes = [y for y in range(56, VH - 90, 12)]
    vise = None
    for y in lignes:
        f.envoie(*clic(100, y), *clic(60, VH - 66))
        time.sleep(0.3)
        f.finie()
        dit = [l.split()[1] for l in ordres.read_text().splitlines() if l.startswith("install") and l.split()[1] in ("aaa", "bbb")] if ordres.exists() else []
        if dit and dit[-1] == "bbb":
            vise = y
            break
    verifie(vise is not None and f.p.poll() is None, "deux clics lus d'un coup : la ligne choisie est installee")

    # Un fichier arrive avant la ligne choisie : elle reste choisie.
    (r / "Downloads" / "aab-1.0-r0.apk").touch()
    time.sleep(3)
    ordres.unlink(missing_ok=True)
    f.envoie(ENTREE)
    time.sleep(0.3)
    f.finie()
    dit = ordres.read_text().split() if ordres.exists() else []
    verifie("bbb" in dit and "aab" not in dit, "la selection suit le programme, pas son rang")

    f.envoie(ENTREE)
    time.sleep(0.2)
    f.envoie((FERME, b""))
    time.sleep(0.1)
    verifie(f.p.poll() is None, "fermeture remise a la fin de l'installation")
    verifie(f.p.wait(10) == 0, "puis fermee proprement")
print("LOGICIELS_ESSAI_OK")
