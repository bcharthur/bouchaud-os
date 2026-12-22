#!/usr/bin/env python3
"""BOUCHAUD_CADENCE_AFFICHAGE_V1 -- le battement d'ecran vise des echeances fixes.

Releve sur le Trigkey le 2026-12-11, video locale a 25 images/s : les trames
sortaient a 22 ms ou 45 ms d'intervalle, jamais a 40. Cause : sans
synchronisation materielle, le Compositor bat avec un minuteur a un coup relance
APRES son travail ; la periode valait donc 17 ms PLUS le temps de peinture
(environ 5 ms), soit 44 Hz au lieu de 60.

Correction : chaque battement vise le creneau suivant de la grille de l'ecran
(`chrome/CadenceGrille.h`, prouve par `test_cadence_grille.cpp`).

    prepare-cadence-affichage.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-cadence-affichage.py <ladybird-worktree>")

fichier = Path(sys.argv[1]) / "Services/Compositor/VSyncScheduler.cpp"
data = fichier.read_text()
MARQUE = "BOUCHAUD_CADENCE_AFFICHAGE_V1"

# (motif amont, remplacement, nombre d'occurrences attendu)
REMPLACEMENTS = [
    ("        m_timer->restart(fallback_interval_ms());\n    }\n\nprivate:\n",
     "        m_timer->restart(delai_avant_echeance_ms());\n    }\n\nprivate:\n", 1),
    ("            m_timer->restart(fallback_interval_ms());\n",
     "            m_timer->restart(delai_avant_echeance_ms());\n", 1),
    # `fallback_interval_ms` reste : le constructeur du minuteur s'en sert.
    ("    int fallback_interval_ms() const\n    {\n",
     "    // " + MARQUE + "\n"
     "    int delai_avant_echeance_ms()\n    {\n"
     "        // Deux demandes dans un meme battement (video, puis defilement) visent\n"
     "        // le meme creneau, meme si la peinture entre les deux a ete longue.\n"
     "        auto const reste_us = m_grille.delai_us(MonotonicTime::now().nanoseconds() / 1000, static_cast<long long>(1'000'000.0 / m_refresh_rate + 0.5));\n"
     "        return reste_us > 1500 ? static_cast<int>((reste_us + 500) / 1000) : 1;\n"
     "    }\n"
     "\n"
     "    CadenceGrille m_grille;\n\n"
     "    int fallback_interval_ms() const\n    {\n", 1),
    ("    void fire()\n    {\n        m_tick_callback();\n",
     "    void fire()\n    {\n        m_grille.sert();\n        m_tick_callback();\n", 1),
    ("#include <Compositor/VSyncScheduler.h>\n",
     "#include <Compositor/CadenceGrille.h>\n#include <Compositor/VSyncScheduler.h>\n", 1),
    ("#include <LibCore/Timer.h>\n",
     "#include <AK/Time.h>\n#include <LibCore/Timer.h>\n", 1),
]

grille = "CadenceGrille.h"
(fichier.parent / grille).write_text((Path(__file__).parent / "chrome" / grille).read_text())

if MARQUE not in data:
    for ancien, nouveau, attendu in REMPLACEMENTS:
        if data.count(ancien) != attendu:
            raise SystemExit("cadence affichage : motif introuvable dans VSyncScheduler.cpp : " + ancien.strip())
        data = data.replace(ancien, nouveau)
    fichier.write_text(data)

print("Compositor : battement a echeances fixes")
