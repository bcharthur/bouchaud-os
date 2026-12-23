#!/usr/bin/env python3
"""Un faux bureau pour frame-fond : essai.py PROGRAMME SCENE SORTIE.png [GRAINE] [X Y] [IMAGES]
Lui donne surface et canal, demande des images, garde la derniere (nette et floue)."""
import mmap, os, socket, struct, subprocess, sys, time
prog, scene, png = sys.argv[1:4]
graine = sys.argv[4] if len(sys.argv) > 4 else "1"
x, y = (int(v) for v in sys.argv[5:7]) if len(sys.argv) > 6 else (960, 540)
images = int(sys.argv[7]) if len(sys.argv) > 7 else 40
L, H = 1920, 1080
T = H + (H + 15) // 16
fd = os.memfd_create("surface"); os.ftruncate(fd, L * 4 * T * 2)
m = mmap.mmap(fd, L * 4 * T * 2)
a, b = socket.socketpair()
env = dict(os.environ, BO_SURFACE_FD=str(fd), BO_GUI_FD=str(b.fileno()), BO_SURFACE_WIDTH=str(L), BO_SURFACE_HEIGHT=str(T),
           BO_SURFACE_STRIDE=str(L * 4), BO_SURFACE_TAMPONS="2", BO_FOND_HAUTEUR=str(H), BO_FOND_GRAINE=graine)
p = subprocess.Popen([prog, scene], env=env, pass_fds=(fd, b.fileno())); b.close()
def message():
    e = b""
    while len(e) < 16:
        d = a.recv(16 - len(e))
        if not d: sys.exit("ESSAI_ECHEC canal ferme")
        e += d
    n = struct.unpack_from("<I", e, 8)[0]
    return struct.unpack_from("<H", e, 6)[0], a.recv(n) if n else b""
def envoie(genre, *c): a.sendall(struct.pack("<IHHII", 0x55474F42, 1, genre, 4 * len(c), 0) + struct.pack(f"<{len(c)}i", *c))
a.settimeout(60); assert message()[0] == 1
face, t0 = None, time.monotonic()
for i in range(images):
    envoie(0x104, 1, x, y, 0)
    g, c = message(); assert g == 6, g
    t = struct.unpack_from("<I", c, 4)[0]; assert t != face, "ecriture sur la face"
    if face is not None: envoie(0x108, 1, face)
    face = t
print(f"ESSAI images={images} par_seconde={images / (time.monotonic() - t0):.0f}")
envoie(0x106); assert p.wait(5) == 0
from PIL import Image
o = m[face * L * 4 * T:(face + 1) * L * 4 * T]
Image.frombuffer("RGBX", (L, H), o, "raw", "BGRX", 0, 1).convert("RGB").save(png)
Image.frombuffer("RGBX", (L // 4, H // 4), o[L * 4 * H:], "raw", "BGRX", 0, 1).convert("RGB").save(png[:-4] + "-flou.png")
