#!/usr/bin/env python3
"""exporte.py MODELE.pt SORTIE : les poids d'EfficientViT-Seg B1 (ADE20K) pour `src/voit.rs`.

Le fichier de PyTorch est une archive dont le sommaire est un pickle : seuls les
constructeurs de tenseurs y sont admis. Les normalisations sont fondues dans les
convolutions, les poids ramenes a un octet, 7 bits pour les plus grosses couches."""
import array, io, math, pickle, struct, sys, zipfile
from collections import OrderedDict

z = zipfile.ZipFile(sys.argv[1]); racine = z.namelist()[0].split("/")[0]


class Lit(pickle.Unpickler):
    def find_class(self, module, nom):
        if (module, nom) == ("collections", "OrderedDict"): return OrderedDict
        if (module, nom) == ("torch._utils", "_rebuild_tensor_v2"): return lambda s, debut, forme, *_: (s, debut, forme)
        if module == "torch" and nom in ("FloatStorage", "LongStorage"): return nom
        raise pickle.UnpicklingError(f"refuse : {module}.{nom}")

    def persistent_load(self, pid): return pid[1], pid[2]


sommaire = Lit(io.BytesIO(z.read(f"{racine}/data.pkl"))).load()
sommaire = sommaire.get("state_dict", sommaire)


def lit(nom):
    if nom not in sommaire: return None, None
    (genre, cle), debut, forme = sommaire[nom]
    assert genre == "FloatStorage", nom
    a = array.array("f", z.read(f"{racine}/data/{cle}"))
    if sys.byteorder == "big": a.byteswap()
    return a[debut:debut + math.prod(forme)], forme


def couche(sortie, nom, brute=False):
    c = nom if brute else nom + ".conv"
    w, (o, i, k, _) = lit(c + ".weight")
    b = lit(c + ".bias")[0] or [0.0] * o
    g = [1.0] * o
    n = lit(nom + ".norm.weight")[0]
    if n:
        d, m, v = (lit(f"{nom}.norm.{x}")[0] for x in ("bias", "running_mean", "running_var"))
        g = [x / math.sqrt(y + 1e-5) for x, y in zip(n, v)]
        b = [d[j] + (b[j] - m[j]) * g[j] for j in range(o)]
    t = i * k * k; q = 63 if len(w) > 200_000 else 127
    pas, octets = [], bytearray()
    for j in range(o):
        ligne = [x * g[j] for x in w[j * t:(j + 1) * t]]
        haut = max(map(abs, ligne)) / q or 1e-9
        mieux = None
        for f in (1, .92, .85, .75):
            s = haut * f; e = 0.0; r = []
            for x in ligne:
                y = round(x / s); y = -q if y < -q else q if y > q else y
                r.append(y); e += (y * s - x) ** 2
            if mieux is None or e < mieux[0]: mieux = e, s, r
        pas.append(mieux[1]); octets += array.array("b", mieux[2]).tobytes()
    sortie.write(struct.pack("<3I", o, i, k) + struct.pack(f"<{o}f", *pas) + struct.pack(f"<{o}f", *b) + octets)


def mobile(s, n):
    for x in ("inverted_conv", "depth_conv", "point_conv"): couche(s, f"{n}.{x}")


# L'ordre est celui ou `voit.rs` les relit.
with open(sys.argv[2], "wb") as s:
    s.write(b"BOVISION1\0\0\0")
    b = "backbone.input_stem.op_list."
    couche(s, b + "0"); couche(s, b + "1.main.depth_conv"); couche(s, b + "1.main.point_conv")
    for e, d in enumerate((2, 3, 4, 5)):
        for i in range(d):
            n = f"backbone.stages.{e}.op_list.{i}."
            if i and e > 1:
                m = n + "context_module.main."
                couche(s, m + "qkv"); couche(s, m + "aggreg.0.0", True); couche(s, m + "aggreg.0.1", True); couche(s, m + "proj")
                mobile(s, n + "local_module.main")
            else:
                mobile(s, n + "main")
    for x in ("input_ops.0.op_list.0", "input_ops.1.op_list.0", "input_ops.2"): couche(s, "head." + x)
    for i in range(3): mobile(s, f"head.middle.op_list.{i}.main")
    couche(s, "head.output_ops.0.op_list.0")
