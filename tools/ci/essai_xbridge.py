#!/usr/bin/env python3
"""xbridge contre un vrai Xvfb : presse-papiers dans les deux sens, touches, molette.

  python3 tools/ci/essai_xbridge.py XBRIDGE RACINE_MUSL LD_MUSL
RACINE_MUSL contient usr/bin/Xvfb (volume RustRover deplie) ; elle reste intacte
(superposition jetable dans un espace de noms sans privilege).
"""
import atexit
import os
import select
import socket
import struct
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree


def exterieur(pont, racine, musl):
    d = tempfile.mkdtemp()
    for n in ("h", "t", "r"):
        os.mkdir(f"{d}/{n}")
    script = f"""set -e
mount -t overlay o -o lowerdir={racine},upperdir={d}/h,workdir={d}/t {d}/r
mkdir -p {d}/r/tmp {d}/r/proc {d}/r/dev; cp {pont} {d}/r/xbridge; cp {musl} {d}/r/lib/ld-musl-x86_64.so.1
printf '#include <signal.h>\\n#include <stdio.h>\\n#include <unistd.h>\\nstatic void f(int s){{sleep(1);fclose(fopen("/tmp/reglages","w"));_exit(0);}}int main(void){{signal(SIGTERM,f);for(;;)pause();}}' | gcc -w -static -x c - -o {d}/r/dort; : > {d}/r/dev/null
mount -t tmpfs t {d}/r/tmp; mount --rbind /dev {d}/r/dev
exec python3 {os.path.abspath(__file__)} --dedans {d}/r"""
    return subprocess.call(["unshare", "-rmn", "sh", "-c", script])


class X:
    """Un logiciel X minimal : il copie, il colle, il ecoute le clavier."""

    def __init__(self, chemin):
        self.s = socket.socket(socket.AF_UNIX)
        self.s.connect(chemin)
        self.s.sendall(struct.pack("<BxHHHHxx", ord("l"), 11, 0, 0, 0))
        t = self.lit(8)
        r = self.lit(struct.unpack("<H", t[6:8])[0] * 4)
        self.f = struct.unpack("<I", r[4:8])[0]
        self.racine = struct.unpack("<I", r[32 + (struct.unpack("<H", r[16:18])[0] + 3 & ~3) + r[21] * 8:][:4])[0]
        self.evenements = []
        # Fenetre visible : KeyPress et ButtonPress.
        self.s.sendall(struct.pack("<BBHIIhhHHHHIII", 1, 0, 9, self.f, self.racine, 0, 0, 400, 300, 0, 1, 0, 0x800, 5))
        self.s.sendall(struct.pack("<BxHI", 8, 2, self.f))
        self.s.sendall(struct.pack("<BBHII", 42, 1, 3, self.f, 0))
        self.presse, self.utf8, self.cibles = (self.atome(n) for n in (b"CLIPBOARD", b"UTF8_STRING", b"TARGETS"))

    def lit(self, n):
        b = b""
        while len(b) < n:
            m = self.s.recv(n - len(b))
            assert m, "X ferme"
            b += m
        return b

    def paquet(self):
        p = self.lit(32)
        assert p[0] != 0, f"erreur X {p[1]} opcode {p[10]}"
        return p + (self.lit(struct.unpack("<I", p[4:8])[0] * 4) if p[0] == 1 else b"")

    def reponse(self):
        while (p := self.paquet())[0] != 1:
            self.evenements.append(p)
        return p

    def attend(self, genre, delai=3):
        fin = time.time() + delai
        while time.time() < fin:
            for e in self.evenements:
                if e[0] & 127 == genre:
                    self.evenements.remove(e)
                    return e
            if select.select([self.s], [], [], 0.1)[0]:
                self.evenements.append(self.paquet())
        raise AssertionError(f"evenement {genre} jamais recu")

    def atome(self, nom):
        self.s.sendall(struct.pack("<BBHHxx", 16, 0, 2 + (len(nom) + 3) // 4, len(nom)) + nom + b"\0" * (-len(nom) % 4))
        return struct.unpack("<I", self.reponse()[8:12])[0]

    def keysym(self, code):
        self.s.sendall(struct.pack("<BxHBBxx", 101, 2, code, 1))
        return struct.unpack("<I", self.reponse()[32:36])[0]

    def copie(self, texte):
        self.s.sendall(struct.pack("<BxHIII", 22, 4, self.f, self.presse, 0))
        e = self.attend(30)
        _, _, dem, sel, cible, prop = struct.unpack("<IIIIII", e[4:28])
        assert cible == self.utf8
        self.s.sendall(struct.pack("<BBHIIIBxxxI", 18, 0, 6 + (len(texte) + 3) // 4, dem, prop, cible, 8, len(texte))
                       + texte + b"\0" * (-len(texte) % 4))
        self.s.sendall(struct.pack("<BxHII", 25, 11, dem, 0)
                       + struct.pack("<BxHIIIII8x", 31, 0, 0, dem, sel, cible, prop))

    def colle(self, cible):
        self.s.sendall(struct.pack("<BxHIIIII", 24, 6, self.f, self.presse, cible, self.cibles, 0))
        e = self.attend(31)
        assert struct.unpack("<I", e[20:24])[0], "collage refuse"
        self.s.sendall(struct.pack("<BBHIIIII", 20, 1, 6, self.f, self.cibles, 0, 0, 2000))
        r = self.reponse()
        return r[32:32 + struct.unpack("<I", r[16:20])[0] * (r[1] // 8)]


def dedans(racine):
    ici, la = socket.socketpair()
    surface = os.memfd_create("s", 0)
    os.ftruncate(surface, 800 * 540 * 4)
    env = {"BO_GUI_FD": str(la.fileno()), "BO_SURFACE_FD": str(surface), "BO_SURFACE_WIDTH": "800",
           "BO_SURFACE_HEIGHT": "540", "BO_SURFACE_STRIDE": "3200", "BO_XBRIDGE_CMD": "/dort",
           "PATH": "/usr/bin:/bin", "HOME": "/tmp/maison"}
    # Le cache de polices de Java est oublie, et lui seul.
    java = racine + "/tmp/maison/.java/fonts/25"
    os.makedirs(java)
    os.makedirs(racine + "/usr/share/x11-bouchaud", exist_ok=True)
    for f in (java + "/fcinfo-1-hote-fr.properties", java + "/autre", racine + "/usr/share/x11-bouchaud/fonts.conf"):
        open(f, "w").close()
    # L'editeur de l'IDE recoit sa police, sauf si l'utilisateur a deja choisi.
    options = [racine + "/tmp/maison/.config/JetBrains/" + ide + "/options" for ide in ("Neuf", "Choisi", "Existant")]
    for d in options:
        os.makedirs(d)
    with open(options[1] + "/editor-font.xml", "w") as f:
        f.write('<application><component name="DefaultFont"><option name="FONT_FAMILY" value="Mienne" /></component></application>')
    # Ce que l'IDE ecrit seul, releve sur le Trigkey, plus une taille choisie.
    with open(options[2] + "/editor-font.xml", "w") as f:
        f.write('<application>\n  <component name="DefaultFont">\n    <option name="VERSION" value="1" />\n'
                '    <option name="FONT_SIZE" value="15" />\n  </component>\n</application>\n')
    p = subprocess.Popen(["/xbridge"], env=env, pass_fds=(la.fileno(), surface), preexec_fn=lambda: os.chroot(racine),
                         cwd=racine, stderr=subprocess.PIPE, text=True)
    # Un essai rouge ne laisse pas Xvfb derriere lui.
    atexit.register(p.terminate)
    for ligne in p.stderr:
        if "XBRIDGE_PRET" in ligne:
            break
        print("pont:", ligne.strip())
    assert os.listdir(java) == ["autre"], os.listdir(java)
    regle = [{o.get("name"): o.get("value") for o in xml.etree.ElementTree.parse(d + "/editor-font.xml").iter("option")} for d in options]
    assert regle == [{"VERSION": "1", "FONT_FAMILY": "JetBrains Mono"}, {"FONT_FAMILY": "Mienne"},
                     {"VERSION": "1", "FONT_SIZE": "15", "FONT_FAMILY": "JetBrains Mono"}], regle
    assert [os.listdir(d) for d in options] == [["editor-font.xml"]] * 3
    la.close()
    tampon = b""
    demandes = []

    def envoie(genre, charge):
        ici.sendall(struct.pack("<IHHII", 0x55474F42, 1, genre, len(charge), 1) + charge)

    def recoit(genre, delai=3):
        nonlocal tampon
        fin = time.time() + delai
        while time.time() < fin:
            while len(tampon) >= 16:
                g, n = struct.unpack("<HI", tampon[6:12])
                if len(tampon) < 16 + n:
                    break
                c, tampon = tampon[16:16 + n], tampon[16 + n:]
                if g == 10:
                    demandes.append(struct.unpack("<3I", c))
                if g == genre:
                    return c
            if select.select([ici], [], [], 0.1)[0]:
                tampon += ici.recv(65536)
        raise AssertionError(f"message {genre} jamais recu")

    def ecoute(delai):
        """Lit tout ce qui arrive pendant `delai`."""
        try:
            recoit(0, delai)
        except AssertionError:
            pass

    def touche(code, unicode=0, mods=0):
        envoie(0x103, struct.pack("<IIIII", 1, code, mods, unicode, 1))

    x = X(racine + "/tmp/.X11-unix/X64")
    time.sleep(0.3)
    # Deux dessins separes sur la vraie surface XWD. Verifier le rectangle
    # GUI et les pixels, sans supposer la position initiale du curseur X.
    gc = x.f + 1
    x.s.sendall(struct.pack("<BxHIIII", 55, 5, gc, x.f, 4, 0x123456))
    # Rien de dessine : la fenetre montre l'ouverture, animee, jamais du noir.
    fond = os.pread(surface, 4, 0)
    assert fond[:3] != b"\0\0\0", "fenetre noire pendant l'ouverture"
    barre = lambda: os.pread(surface, 168 * 4, ((540 // 2 + 16) * 800 + (800 - 168) // 2) * 4)
    vues = set()
    for _ in range(6):
        vues.add(barre())
        time.sleep(0.1)
    assert len(vues) > 3, "ouverture immobile"
    x.s.sendall(struct.pack("<BxHIIhhHH", 70, 5, x.f, gc, 300, 200, 50, 50))
    fin = time.time() + 3
    while os.pread(surface, 4, (210 * 800 + 310) * 4) != bytes.fromhex("563412ff"):
        assert time.time() < fin, "premiere image absente"
        time.sleep(0.05)
    assert os.pread(surface, 4, 0)[:3] == b"\0\0\0", "ouverture restee sous l'application"
    # Les trames de l'ouverture ne comptent pas dans la suite.
    ecoute(0.5)
    print("PASS ouverture animee puis premiere image")
    for px, py in ((52, 33), (213, 135)):
        x.s.sendall(struct.pack("<BxHIIhhHH", 70, 5, x.f, gc, px, py, 3, 5))
        for _ in range(10):
            _, _, a, b, w, h = struct.unpack("<6I", recoit(6))
            if (a, b, w, h) == (px & ~3, py, 4, 5):
                break
        else:
            raise AssertionError("rectangle absent")
        assert os.pread(surface, 4, (py * 800 + px) * 4) == bytes.fromhex("563412ff")
    print("PASS rectangles Xvfb et pixels")
    texte = "https://exemple/?code=é€".encode()
    x.copie(texte)
    assert recoit(7) == texte
    x.copie(("é" * 3000).encode())
    assert recoit(7) == ("é" * 2048).encode()
    x.copie(("a" + "é" * 3000).encode())
    assert recoit(7) == ("a" + "é" * 2047).encode()
    print("PASS X vers bureau")
    for c in ("bonjour é".encode(), b"a" * 4096):
        envoie(0x107, c)
        time.sleep(0.2)
        assert x.colle(x.utf8) == c
    assert struct.unpack("<3I", x.colle(x.cibles))[1] == x.utf8
    print("PASS bureau vers X")
    for args, sym, etat in (((0, 0xE9), 0xE9, 0), ((0, ord("a")), ord("a"), 0), ((15, 5), 0xFFC2, 0), ((15, 12), 0xFFC9, 0),
                            ((5, 0, 1), 0xFF54, 1), ((1, 0, 4), 0xFF0D, 8), ((0, ord("c"), 2), ord("c"), 4), ((14, 0), 0xFF63, 0)):
        touche(*args)
        while True:
            e = x.attend(2)
            if x.keysym(e[1]) not in (0xFFE1, 0xFFE3, 0xFFE9):
                break
        vu = (x.keysym(e[1]), struct.unpack("<H", e[28:30])[0] & 13)
        assert vu == (sym, etat), f"touche {args} : {[hex(v) for v in vu]}"
    print("PASS touches")
    envoie(0x104, struct.pack("<IiiI", 1, 50, 50, 0))
    for delta, bouton in ((2, 4), (-1, 5)):
        envoie(0x105, struct.pack("<Iiii", 1, delta, 50, 50))
        for _ in range(abs(delta)):
            assert x.attend(4)[1] == bouton
    print("PASS molette")
    # BOUCHAUD_FENETRE_A_LA_TAILLE_V1 : 400 x 300 dans 800 x 540, le pont demande
    # au bureau un cadre a sa taille ; une seule fois.
    ecoute(3)
    assert demandes == [(1, 400, 300)], demandes
    print("PASS taille demandee")
    # BOUCHAUD_XBRIDGE_TAILLE_V1 : l'ecran X suit la fenetre du bureau et le
    # logiciel la remplit, dans les deux sens. 400 x 300 couvre plus de la moitie
    # de 480 x 360 ; au depart, elle ne couvrait pas la moitie de 800 x 540.
    def geometrie(f):
        x.s.sendall(struct.pack("<BxHI", 14, 2, f))
        return struct.unpack("<HH", x.reponse()[16:20])
    assert geometrie(x.f) == (400, 300)
    for l, h in ((480, 360), (800, 540), (640, 400)):
        envoie(0x101, struct.pack("<IIII", 1, l, h, 0))
        fin = time.time() + 5
        while (geometrie(x.racine), geometrie(x.f)) != ((l, h), (l, h)):
            assert time.time() < fin, f"taille {l}x{h} non suivie : {geometrie(x.racine)} {geometrie(x.f)}"
            time.sleep(0.05)
    print("PASS changement de taille")
    # Deux applications a la fois, chacune son ecran ; l'ecran rendu resert.
    os.link(racine + "/dort", racine + "/seconde")
    for _ in range(2):
        ici2, la2 = socket.socketpair()
        surface2 = os.memfd_create("s2", 0)
        os.ftruncate(surface2, 800 * 540 * 4)
        env2 = env | {"BO_GUI_FD": str(la2.fileno()), "BO_SURFACE_FD": str(surface2), "BO_XBRIDGE_CMD": "/seconde"}
        q = subprocess.Popen(["/xbridge"], env=env2, pass_fds=(la2.fileno(), surface2), preexec_fn=lambda: os.chroot(racine),
                             cwd=racine, stderr=subprocess.PIPE, text=True)
        atexit.register(q.terminate)
        la2.close()
        pret = next((ligne for ligne in q.stderr if "XBRIDGE_PRET" in ligne), "")
        assert " ecran=65 " in pret, pret or "seconde application refusee"
        y = X(racine + "/tmp/.X11-unix/X65")
        x.copie(b"premiere")
        assert recoit(7) == b"premiere"
        y.copie(b"seconde")
        time.sleep(0.3)
        x.s.sendall(struct.pack("<BxHI", 23, 2, x.presse))
        assert struct.unpack("<I", x.reponse()[8:12])[0] == x.f, "presse-papiers partage entre deux ecrans"
        ici2.close()
        q.wait(15)
        assert p.poll() is None, "la premiere application est tombee avec la seconde"
    print("PASS deux applications")
    envoie(0x106, b"")
    p.wait(8)
    assert os.path.exists(f"{racine}/tmp/reglages"), "application tuee avant d'avoir enregistre"
    print("PASS fermeture enregistree")
    print("XBRIDGE_VERT")


if __name__ == "__main__":
    if sys.argv[1] == "--dedans":
        dedans(sys.argv[2])
    else:
        sys.exit(exterieur(os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3])))
