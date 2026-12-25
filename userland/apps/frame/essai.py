#!/usr/bin/env python3
"""Un faux bureau pour frame-fond : essai.py PROGRAMME DOSSIER SECONDES [X,Y...]
Lui donne surface et canal, demande des images comme le bureau, ecrit chaque
seconde DOSSIER/fond.png (l'ecran) et DOSSIER/flou.png (le verre). La souris
tient chaque point X,Y deux secondes, garde dans DOSSIER/X,Y.png. FILM=1 :
chaque image recue est gardee dans DOSSIER/film."""
import mmap, os, socket, struct, subprocess, sys, time
from PIL import Image
prog, sortie, duree = sys.argv[1], sys.argv[2], float(sys.argv[3])
L, H = 1920, 1080
T = H + (H + 15) // 16
fd = os.memfd_create("surface"); os.ftruncate(fd, L * 4 * T * 2)
m = mmap.mmap(fd, L * 4 * T * 2)
a, b = socket.socketpair()
env = dict(os.environ, BO_SURFACE_FD=str(fd), BO_GUI_FD=str(b.fileno()), BO_SURFACE_WIDTH=str(L), BO_SURFACE_HEIGHT=str(T),
           BO_SURFACE_STRIDE=str(L * 4), BO_SURFACE_TAMPONS="2", BO_FOND_HAUTEUR=str(H), BO_FOND_GRAINE="1")
p = subprocess.Popen([prog], env=env, pass_fds=(fd, b.fileno())); b.close()
recu = b""
def messages():
    global recu
    try: d = a.recv(65536)
    except TimeoutError: return
    if not d: sys.exit("ESSAI_ECHEC canal ferme")
    recu += d
    while len(recu) >= 16 and len(recu) >= 16 + (n := struct.unpack_from("<I", recu, 8)[0]):
        genre, charge, recu = struct.unpack_from("<H", recu, 6)[0], recu[16:16 + n], recu[16 + n:]
        yield genre, charge
def envoie(genre, *c): a.sendall(struct.pack("<IHHII", 0x55474F42, 1, genre, 4 * len(c), 0) + struct.pack(f"<{len(c)}i", *c))
a.settimeout(60); assert next(messages())[0] == 1
a.settimeout(.05)
points = [tuple(map(int, x.split(","))) for x in sys.argv[4:]] or [(960, 540)]
def main_(): return points[int((time.monotonic() - t0) / 2) % len(points)]
face, n, t0 = None, 0, time.monotonic(); vu = t0
envoie(0x104, 1, *main_(), 0)
while time.monotonic() - t0 < duree:
    for g, c in messages():
        assert g == 6, g
        t = struct.unpack_from("<I", c, 4)[0]; assert t != face, "ecriture sur la face"
        if face is not None: envoie(0x108, 1, face)
        face, n = t, n + 1
        if os.environ.get("FILM"):
            i = t * L * 4 * T; film = globals().get("film", 0) + 1; os.makedirs(f"{sortie}/film", exist_ok=True)
            Image.frombuffer("RGBX", (L, H), m[i:i + L * H * 4], "raw", "BGRX", 0, 1).convert("RGB").resize((960, 540)).save(f"{sortie}/film/{film:04}.jpg", quality=92)
        envoie(0x104, 1, *main_(), 0)
    if time.monotonic() - vu >= 1:
        print(f"ESSAI t={time.monotonic() - t0:.0f} images={n}", flush=True); vu, n = time.monotonic(), 0
        if face is None: continue
        o = m[face * L * 4 * T:(face + 1) * L * 4 * T]
        for nom, l, h, d in (("fond", L, H, 0), ("flou", L // 4, H // 4, L * 4 * H)):
            Image.frombuffer("RGBX", (l, h), o[d:d + l * h * 4], "raw", "BGRX", 0, 1).convert("RGB").save(f"{sortie}/.{nom}.png")
            os.replace(f"{sortie}/.{nom}.png", f"{sortie}/{nom}.png")
        if len(points) > 1: Image.open(f"{sortie}/fond.png").save(f"{sortie}/{main_()[0]},{main_()[1]}.png")
envoie(0x106); assert p.wait(5) == 0
