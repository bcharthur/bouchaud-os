#!/usr/bin/env python3
"""DOOM on this PC behind a fake Bouchaud desktop: how many DIFFERENT images
per second does it draw while the player walks and turns?

  tools/doom/test_fluide.py BINARY WAD [--mhz 100000] [--minimum 90]

The desktop announces --mhz, holds Up and Right, and hashes the surface at
each frame message. Exit 1 below --minimum."""
import argparse, mmap, os, select, socket, struct, subprocess, sys, time, zlib

p = argparse.ArgumentParser()
p.add_argument("binaire"); p.add_argument("wad")
p.add_argument("--mhz", type=int, default=100000)
p.add_argument("--minimum", type=float, default=90)
p.add_argument("--tampons", type=int, default=2)
p.add_argument("--duree", type=float, default=6)
a = p.parse_args()
L, H = 640, 400
bureau, client = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
fd = os.memfd_create("surface"); os.ftruncate(fd, L * H * 4 * a.tampons)
m = mmap.mmap(fd, L * H * 4 * a.tampons)
env = dict(os.environ, BO_GUI_FD=str(client.fileno()), BO_SURFACE_FD=str(fd),
           BO_SURFACE_WIDTH=str(L), BO_SURFACE_HEIGHT=str(H), BO_SURFACE_STRIDE=str(L * 4),
           BO_SURFACE_TAMPONS=str(a.tampons), HOME="/nonexistent")
doom = subprocess.Popen([os.path.abspath(a.binaire), "-iwad", os.path.abspath(a.wad), "-warp", "1", "1", "-skill", "1"],
                        env=env, pass_fds=(client.fileno(), fd), cwd="/tmp", stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
client.close()
seq = 0
def envoie(genre, corps):
    global seq
    seq += 1
    bureau.sendall(struct.pack("<IHHII", 0x55474F42, 1, genre, len(corps), seq) + corps)
envoie(0x101, struct.pack("<6I", 1, L, H, 1, 256, a.mhz))
tampon, images, debut = b"", [], None
face, fautes = None, 0
depart = time.monotonic()
try:
    while time.monotonic() - depart < a.duree + 6:
        if not select.select([bureau], [], [], 1)[0]:
            continue
        recu = bureau.recv(65536)
        if not recu:
            break
        tampon += recu
        while len(tampon) >= 16:
            _, _, genre, n, _ = struct.unpack_from("<IHHII", tampon)
            if len(tampon) < 16 + n:
                break
            corps, tampon = tampon[16:16 + n], tampon[16 + n:]
            if genre != 6:
                continue
            if a.tampons == 2:   # the desktop now shows this buffer and gives the other one back
                neuve = struct.unpack_from("<I", corps, 4)[0]
                fautes += neuve == face
                if face is not None and neuve != face:
                    envoie(0x108, struct.pack("<II", 1, face))
                face = neuve
            t = time.monotonic()
            if debut is None and t - depart > 3:   # the level is up: walk and turn
                for code in (4, 7):
                    envoie(0x103, struct.pack("<5I", 1, code, 0, 0, 1))
                debut = t + 0.5
            if debut and t >= debut:
                images.append((t, zlib.crc32(m[(face or 0) * L * H * 4:][:L * H * 4])))
        if images and images[-1][0] - images[0][0] > a.duree:
            break
finally:
    doom.kill()
    erreurs = doom.stderr.read().decode(errors="replace")
if len(images) < 2:
    print("DOOM_FLUIDE_FAIL aucune_image", erreurs[-600:]); sys.exit(1)
duree = images[-1][0] - images[0][0]
neuves = [t for (t, c), (_, d) in zip(images[1:], images) if c != d]
pire = max(b - a for a, b in zip(neuves, neuves[1:])) * 1000
controle = " monde=" + ("MODIFIE" if "FLUIDE_MONDE_MODIFIE" in erreurs else "intact" if "INTACT" in erreurs else "non_controle")
ok = len(neuves) / duree >= a.minimum and "MODIFIE" not in erreurs and not fautes
print(f"DOOM_FLUIDE_{'OK' if ok else 'FAIL'} images_par_s={len(images)/duree:.1f} differentes_par_s={len(neuves)/duree:.1f} pire_ecart_ms={pire:.1f} ecritures_sous_l_ecran={fautes}{controle}")
sys.exit(not ok)
