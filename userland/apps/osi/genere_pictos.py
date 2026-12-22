#!/usr/bin/env python3
"""Dessine les pictogrammes Tabler (MIT) dans pictos.h : un chiffre hexadecimal
d'opacite par pixel. Usage : genere_pictos.py DOSSIER_SVG > pictos.h"""
import math
import re
import sys

from PIL import Image, ImageDraw

COTE, SUR = 56, 6
NOMS = ["cpu", "plug-connected", "affiliate", "route", "truck-delivery", "users-group", "lock-code", "world-www"]


def arc(p, rx, ry, rot, grand, sens, q):
    """Arc SVG (centre retrouve comme a l'annexe B.2.4 de la norme)."""
    if p == q:
        return []
    c, s = math.cos(math.radians(rot)), math.sin(math.radians(rot))
    dx, dy = (p[0] - q[0]) / 2, (p[1] - q[1]) / 2
    x, y = c * dx + s * dy, c * dy - s * dx
    k = max(1, math.sqrt((x / rx) ** 2 + (y / ry) ** 2))
    rx, ry = rx * k, ry * k
    d = (rx * y) ** 2 + (ry * x) ** 2
    f = math.sqrt(max(0, (rx * ry) ** 2 - d) / d) * (1 if grand != sens else -1)
    u, v = f * rx * y / ry, -f * ry * x / rx
    cx, cy = c * u - s * v + (p[0] + q[0]) / 2, s * u + c * v + (p[1] + q[1]) / 2
    a = math.atan2((y - v) / ry, (x - u) / rx)
    e = math.atan2((-y - v) / ry, (-x - u) / rx) - a
    e += 2 * math.pi if sens and e < 0 else -2 * math.pi if not sens and e > 0 else 0
    pts = []
    for i in range(1, 25):
        t = a + e * i / 24
        X, Y = rx * math.cos(t), ry * math.sin(t)
        pts.append((c * X - s * Y + cx, s * X + c * Y + cy))
    return pts


def traits(d):
    jetons = re.findall(r"[A-Za-z]|-?(?:\d*\.\d+|\d+)", d)
    i, cmd, p, debut, ligne = 0, "", (0.0, 0.0), (0.0, 0.0), []

    def nombres(n):
        nonlocal i
        i += n
        return [float(v) for v in jetons[i - n:i]]

    while i < len(jetons):
        if jetons[i].isalpha():
            cmd = jetons[i]
            i += 1
        rel, o = cmd.islower(), p
        c = cmd.upper()
        if c == "Z":
            ligne.append(debut)
            p = debut
            continue
        if c in "ML":
            x, y = nombres(2)
        elif c == "H":
            x, y = nombres(1)[0], 0 if rel else p[1]
        elif c == "V":
            x, y = 0 if rel else p[0], nombres(1)[0]
        elif c == "A":
            rx, ry, rot, g, s, x, y = nombres(7)
        elif c == "C":
            x1, y1, x2, y2, x, y = nombres(6)
        else:
            raise SystemExit(f"commande {cmd} inconnue")
        q = (x + o[0], y + o[1]) if rel else (x, y)
        if c == "M":
            if len(ligne) > 0:
                yield ligne
            ligne, debut, cmd = [q], q, "l" if rel else "L"
        elif c == "A":
            ligne += arc(p, rx, ry, rot, g != 0, s != 0, q)
        elif c == "C":
            k = o if rel else (0, 0)
            a, b = (x1 + k[0], y1 + k[1]), (x2 + k[0], y2 + k[1])
            for n in range(1, 17):
                t, r = n / 16, 1 - n / 16
                ligne.append(tuple(r**3 * p[j] + 3 * r * r * t * a[j] + 3 * r * t * t * b[j] + t**3 * q[j] for j in (0, 1)))
        else:
            ligne.append(q)
        p = q
    if ligne:
        yield ligne


print("/* Genere par genere_pictos.py depuis Tabler Icons (MIT, THIRD_PARTY_LICENSES/tabler-icons-MIT.txt). */")
print(f"#define PICTO_COTE {COTE}\nstatic const char *const PICTOS[{len(NOMS)}] = {{")
for nom in NOMS:
    svg = open(f"{sys.argv[1]}/{nom}.svg", encoding="utf-8").read()
    e = COTE * SUR / 24
    im = Image.new("L", (COTE * SUR,) * 2)
    dessin, r = ImageDraw.Draw(im), 0.75 * e
    for d in re.findall(r'<path d="([^"]+)"', svg):
        for l in traits(d):
            for a, b in zip(l, l[1:] or l):
                n = max(1, int(math.dist(a, b) * e / 2))
                for k in range(n + 1):
                    x, y = ((a[j] + (b[j] - a[j]) * k / n) * e for j in (0, 1))
                    dessin.ellipse((x - r, y - r, x + r, y + r), fill=255)
    im = im.resize((COTE, COTE), Image.BOX)
    o = im.tobytes()
    print(f"    /* {nom} */")
    for y in range(COTE):
        print('    "' + "".join("%x" % (v >> 4) for v in o[y * COTE:(y + 1) * COTE]) + ('",' if y == COTE - 1 else '"'))
print("};")
