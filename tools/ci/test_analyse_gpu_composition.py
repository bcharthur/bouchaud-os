#!/usr/bin/env python3
"""L'arrondi des coins bas n'excuse aucune autre faute de la mire."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).parent))
from analyse_gpu_composition import coins_bas

ARC = [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (0, 1), (1, 1), (2, 1), (3, 1), (0, 2), (1, 2), (0, 3), (1, 3), (0, 4)]


def faux(gauche, droite, ailleurs=()):
    return [(x, 399 - y) for x, y in gauche] + [(639 - x, 399 - y) for x, y in droite] + list(ailleurs)


assert coins_bas(faux(ARC, ARC), 640, 400) == 28
for nom, liste in {
    "pixel perdu au milieu": faux(ARC, ARC, [(300, 200)]),
    "coins differents": faux(ARC, ARC[:-1]),
    "coins carres": [],
    "pixel perdu sous l'arc": faux(ARC + [(7, 7)], ARC + [(7, 7)]),
}.items():
    assert coins_bas(liste, 640, 400) is None, nom
print("ANALYSE_GPU_COMPOSITION_OK contre_epreuves=4")
