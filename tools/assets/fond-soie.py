#!/usr/bin/env python3
"""La premiere « Soie », image originale de Bouchaud OS, calculee ici.

Le bureau tisse maintenant la sienne a chaque demarrage
(`src/gui/atelier/soie.rs`) ; celle-ci sert d'image d'epreuve aux tests.

    python3 tools/assets/fond-soie.py   (numpy, pillow)

Des plis de tissu bleus et violets sur un ciel profond : chaque pli est une
courbe, ombree sous son arete et soulignee d'un fil de lumiere. Aucune image
d'un tiers n'entre dans ce calcul.
"""
from pathlib import Path
import numpy as np
from PIL import Image, ImageFilter

L, H, SUR = 1920, 1080, 2
x = np.linspace(0, 1, L * SUR, dtype=np.float32)[None, :]
y = np.linspace(0, 1, H * SUR, dtype=np.float32)[:, None]

def rgb(c):
    return np.array([(c >> 16) & 255, (c >> 8) & 255, c & 255], dtype=np.float32)

def degrade(t, arrets):
    t = np.clip(t, 0, 1)
    pos = [p for p, _ in arrets]
    return np.stack([np.interp(t, pos, [rgb(c)[k] for _, c in arrets]) for k in range(3)], -1)

def lisse(a, b, v):
    t = np.clip((v - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)

def melange(img, couleur, alpha):
    a = np.clip(alpha, 0, 1)[..., None]
    return img * (1 - a) + couleur * a

# Ciel : violet en haut a gauche, bleu nuit vers la droite.
img = degrade(x * 0.65 + y * 0.35, [(0.0, 0x3b22b8), (0.35, 0x4a2ad0), (0.7, 0x16228f), (1.0, 0x040a3c)])
halo = np.exp(-(((x - 0.20) / 0.30) ** 2 + ((y - 0.52) / 0.22) ** 2))
img = melange(img, rgb(0x8f78d8), halo * 0.75)

def pli(img, courbe, ombrage, epais, fil, force_fil, flou_haut):
    """Remplit sous `courbe` : degrade selon la profondeur, arete lumineuse."""
    d = y - courbe
    dedans = lisse(-flou_haut, flou_haut, d)
    couleur = degrade(d / epais, ombrage)
    img = melange(img, couleur, dedans)
    # le fil de lumiere, plus vif au milieu de sa course
    vie = np.exp(-((x - 0.42) / 0.38) ** 2) * 0.8 + 0.2
    img = melange(img, rgb(fil), np.exp(-((d - 0.002) / 0.0022) ** 2) * force_fil * vie)
    img = melange(img, rgb(fil), np.exp(-((d - 0.012) / 0.016) ** 2) * force_fil * 0.28 * vie)
    return img

# Le grand pli qui monte de gauche a droite.
c1 = 1.08 - 1.55 * x + 0.42 * x * x + 0.035 * np.sin(x * 7.0)
img = pli(img, c1, [(0.0, 0x2c5cc8), (0.10, 0x0a2c92), (0.30, 0x020b4e), (0.55, 0x0636a8), (1.0, 0x021a7c)],
          0.85, 0xcfe4ff, 0.85, 0.0025)
# Une vague claire au centre droit.
c2 = 0.80 - 0.52 * np.exp(-((x - 0.66) / 0.24) ** 2) + 0.10 * x
img2 = pli(img, c2, [(0.0, 0x5f8fd8), (0.14, 0x2a63c4), (0.42, 0x0442a8), (1.0, 0x00208a)],
           0.60, 0x9fc4f2, 0.22, 0.030)
fenetre = lisse(0.18, 0.55, x)[..., None]
img = img * (1 - fenetre) + img2 * fenetre
# Le pli du bas, a gauche.
c3 = 0.70 + 0.34 * x - 0.10 * np.sin(x * 4.2 + 0.7)
img = pli(img, c3, [(0.0, 0x2f6fd6), (0.12, 0x0b3fae), (0.45, 0x001a7a), (1.0, 0x000b46)],
          0.40, 0x86b8ff, 0.45, 0.006)
# Reflet argente en bas a droite.
reflet = np.exp(-(((x - 0.98) / 0.16) ** 2 + ((y - 0.86 + (x - 0.98) * 0.9) / 0.10) ** 2))
img = melange(img, rgb(0xa9c0ee), reflet * 0.8)

out = Image.fromarray(np.clip(img + 0.5, 0, 255).astype(np.uint8), "RGB")
out = out.resize((L, H), Image.LANCZOS).filter(ImageFilter.GaussianBlur(0.6))
sortie = Path(__file__).resolve().parents[2] / "assets/atelier/sources/fond/soie.png"
out.save(sortie, optimize=True)
print(sortie, sortie.stat().st_size)
