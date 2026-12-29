#!/usr/bin/env python3
"""Un bureau en miniature, sur l'hote : lance une application graphique, lui
envoie des gestes et enregistre ce qu'elle dessine.

    apercu_client.py PROGRAMME SORTIE.png [GESTE...]

Gestes, dans l'ordre : `clic:X,Y` `droit:X,Y` `double:X,Y` `survol:X,Y`
`molette:N` `touche:CODE[,UNICODE[,MODIFICATEURS]]` `texte:abc` `taille:L,H`
`pause:SECONDES` `image:AUTRE.png` (enregistre maintenant).

Le protocole est celui de `src/gui/protocole.rs`. La police est rendue ici par
Pillow depuis DejaVu Sans : la place des choses est juste, le detail des glyphes
est celui de Pillow, pas celui du bureau. Ce n'est PAS une preuve QEMU.
"""

import mmap
import os
import select
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

MAGIC = 0x55474F42
L_MAX, H_MAX = 1280, 800
POLICE = str(Path(__file__).resolve().parents[2] / "src/assets/fonts/DejaVuSans.ttf")
CODES = [*range(0x20, 0x7F), *range(0xA0, 0x100), 0x152, 0x153, 0x2019, 0x201C, 0x201D, 0x2026, 0x20AC,
         0x2013, 0x2014, 0x203A, 0x232B]


def atlas(px: int) -> bytes:
    police = ImageFont.truetype(POLICE, px)
    entrees, couvertures = b"", b""
    base = 16 + 20 * len(CODES)
    for c in CODES:
        x0, y0, x1, y1 = police.getbbox(chr(c), anchor="ls")
        l, h = x1 - x0, y1 - y0
        im = Image.new("L", (max(l, 1), max(h, 1)))
        ImageDraw.Draw(im).text((-x0, -y0), chr(c), font=police, fill=255, anchor="ls")
        entrees += struct.pack("<IhhhHHHI", c, round(police.getlength(chr(c))), x0, -y0, l, h, 0,
                               base + len(couvertures))
        couvertures += im.tobytes() if l and h else b""
    return b"BOGA" + struct.pack("<HHhHI", 1, px, police.getmetrics()[0], len(CODES), 0) + entrees + couvertures


class Bureau:
    def __init__(self, programme: str, l: int = 774, h: int = 440):
        self.l, self.h = l, h
        self.dossier = tempfile.TemporaryDirectory()
        for px in (12, 13, 14, 16):
            Path(self.dossier.name, f"glyphes-{px}.bin").write_bytes(atlas(px))
        surface = os.memfd_create("surface")
        os.ftruncate(surface, L_MAX * H_MAX * 4)
        self.surface = mmap.mmap(surface, L_MAX * H_MAX * 4)
        self.canal, autre = socket.socketpair()
        self.programme = subprocess.Popen([programme], pass_fds=[surface, autre.fileno()], env={
            **os.environ, "BO_GUI_FD": str(autre.fileno()), "BO_SURFACE_FD": str(surface),
            "BO_SURFACE_WIDTH": str(L_MAX), "BO_SURFACE_HEIGHT": str(H_MAX), "BO_SURFACE_STRIDE": str(L_MAX * 4),
            "BO_ATLAS": self.dossier.name})
        autre.close()
        self.recu, self.trames, self.messages = b"", 0, []
        self.taille(l, h)

    def envoie(self, genre: int, charge: bytes):
        self.canal.sendall(struct.pack("<IHHII", MAGIC, 1, genre, len(charge), 0) + charge)

    def taille(self, l: int, h: int):
        self.l, self.h = l, h
        self.envoie(0x101, struct.pack("<IIIIII", 1, l, h, 1, 120, 60000))

    def pointeur(self, x: int, y: int, boutons: int = 0):
        self.envoie(0x104, struct.pack("<IiiI", 1, x, y, boutons))

    def touche(self, code: int, unicode: int = 0, modificateurs: int = 0):
        for appui in (1, 0):
            self.envoie(0x103, struct.pack("<IIIII", 1, code, modificateurs, unicode, appui))

    def laisse(self, secondes: float = 0.25):
        """Lit ce que l'application envoie jusqu'a ce qu'elle se taise."""
        while select.select([self.canal], [], [], secondes)[0]:
            o = self.canal.recv(65536)
            if not o:
                raise SystemExit(f"APERCU_ECHEC l'application s'est arretee code={self.programme.wait()}")
            self.recu += o
            while len(self.recu) >= 16:
                magic, _, genre, n, _ = struct.unpack_from("<IHHII", self.recu)
                assert magic == MAGIC, "flux invalide"
                if len(self.recu) < 16 + n:
                    break
                charge, self.recu = self.recu[16:16 + n], self.recu[16 + n:]
                if genre == 6:
                    self.trames += 1
                else:
                    self.messages.append((genre, charge))

    def image(self, sortie: str):
        im = Image.frombuffer("RGB", (L_MAX, H_MAX), self.surface[:], "raw", "BGRX", L_MAX * 4, 1)
        im.crop((0, 0, self.l, self.h)).save(sortie)

    def geste(self, g: str):
        nom, _, reste = g.partition(":")
        n = [int(v) for v in reste.split(",")] if nom in ("clic", "droit", "double", "survol", "molette", "touche", "taille") else []
        if nom in ("clic", "droit", "double"):
            for _ in range(2 if nom == "double" else 1):
                self.pointeur(*n, 2 if nom == "droit" else 1)
                self.pointeur(*n, 0)
        elif nom == "survol":
            self.pointeur(*n)
        elif nom == "molette":
            self.envoie(0x105, struct.pack("<Iiii", 1, n[0], self.l // 2, self.h // 2))
        elif nom == "touche":
            self.touche(*n)
        elif nom == "texte":
            for c in reste:
                self.touche(0, ord(c))
        elif nom == "taille":
            self.taille(*n)
        elif nom == "pause":
            time.sleep(float(reste))
        elif nom == "image":
            self.laisse()
            self.image(reste)
        else:
            raise SystemExit(f"geste inconnu : {g}")
        self.laisse()


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    b = Bureau(sys.argv[1])
    b.laisse(1.0)
    for g in sys.argv[3:]:
        b.geste(g)
    b.image(sys.argv[2])
    b.envoie(0x106, struct.pack("<I", 1))
    code = b.programme.wait(timeout=10)
    print(f"APERCU_OK trames={b.trames} code={code} messages={b.messages}")
    return 0 if code == 0 and b.trames else 1


if __name__ == "__main__":
    sys.exit(main())
