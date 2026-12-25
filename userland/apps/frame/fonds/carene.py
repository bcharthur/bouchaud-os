#!/usr/bin/env python3
"""carene.py PHOTO : refait les textures du fond « Carene » (Pillow et numpy).

PHOTO est l'original de https://images.nasa.gov/details/carina_nebula. Le relief
se deduit de l'image : la crete separe le ciel (loin) des falaises (de plus en
plus proches vers le bas)."""
import io, struct, sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageFilter

Image.MAX_IMAGE_PIXELS = None
ICI = Path(__file__).parent / "carene/materials"


def tex(nom, image, genre, **options):
    o = io.BytesIO(); image.save(o, **options); d = o.getvalue(); l, h = image.size
    # Une seule taille, bords tenus (drapeau 2), image encodee telle quelle.
    entete = b"TEXV0005\0TEXI0001\0" + struct.pack("<7I", 0, 2, l, h, l, h, 0)
    corps = b"TEXB0003\0" + struct.pack("<IiI", 1, genre, 1) + struct.pack("<5I", l, h, 0, 0, len(d)) + d
    (ICI / (nom + ".tex")).write_bytes(entete + corps)
    print(nom, image.size, len(d))


photo = Image.open(sys.argv[1]).convert("RGB")
l, h = photo.size; h = min(h, l * 9 // 16)
photo = photo.crop((0, 0, l, h)).resize((2400, 1350), Image.LANCZOS)
tex("photo", photo, 2, format="JPEG", quality=88, optimize=True)

# La crete : dans chaque colonne, la ligne qui separe le mieux le bleu de l'ocre.
p = np.asarray(photo.resize((480, 270), Image.BOX).filter(ImageFilter.MedianFilter(9)), np.float32)
chaud = p[..., 0] - p[..., 2]
chaud = np.clip(chaud / 40, -1, 1)
cumul = np.cumsum(chaud, 0)
crete = np.argmin(cumul, 0).astype(np.float32)
crete = np.array([np.median(crete[max(0, i - 4):i + 5]) for i in range(480)])
# La pente se compte depuis une crete adoucie : pas de couture sous les pics.
g = np.exp(-(np.arange(-90, 91) / 30.) ** 2 / 2); douce = np.convolve(np.pad(crete, 90, "edge"), g / g.sum(), "valid")
y = np.arange(270)[:, None]
sous = np.clip((y - crete) / 6 + .5, 0, 1)
pente = np.clip((y - douce) / (270 - douce), 0, 1)
relief = sous * (.42 + .58 * pente ** .8)
# Les volutes claires avancent un peu.
lum = np.asarray(photo.resize((480, 270), Image.BOX).convert("L").filter(ImageFilter.GaussianBlur(7)), np.float32) / 255
relief = np.clip(relief + sous * (lum - .4) * .22, 0, 1)
im = Image.fromarray((relief * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1.6)).resize((960, 540), Image.BICUBIC)
tex("relief", im.convert("RGB"), 13, format="PNG", optimize=True)
if len(sys.argv) > 2: im.save(sys.argv[2])
