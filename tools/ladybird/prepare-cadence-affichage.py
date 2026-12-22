#!/usr/bin/env python3
"""BOUCHAUD_CADENCE_AFFICHAGE_V1 -- le battement d'ecran vise des echeances fixes.

Releve sur le Trigkey le 2026-12-11, video locale a 25 images/s : les trames
sortaient a 22 ms ou 45 ms d'intervalle, jamais a 40. Cause : sans
synchronisation materielle, le Compositor bat avec un minuteur a un coup relance
APRES son travail ; la periode valait donc 17 ms PLUS le temps de peinture
(environ 5 ms), soit 44 Hz au lieu de 60.

Correction : chaque battement vise l'echeance precedente plus une periode. Un
retard de plus d'une periode (reprise apres inactivite) repart de maintenant,
sans rafale de rattrapage.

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
     "        auto const periode = AK::Duration::from_microseconds(static_cast<i64>(1'000'000.0 / m_refresh_rate + 0.5));\n"
     "        auto const maintenant = MonotonicTime::now();\n"
     "        if (!m_echeance.has_value())\n"
     "            m_echeance = maintenant;\n"
     "        // Le prochain creneau de la GRILLE : une image de 11 ms en perd un, pas\n"
     "        // deux. Une echeance encore devant nous reste la bonne, sauf reveil en\n"
     "        // avance (moins d'une demi-periode) : c'est le creneau qu'on vient de servir.\n"
     "        auto const retard_us = (maintenant - *m_echeance).to_microseconds();\n"
     "        auto const periode_us = periode.to_microseconds();\n"
     "        if (retard_us * 2 > -periode_us)\n"
     "            m_echeance = *m_echeance + AK::Duration::from_microseconds((max<i64>(retard_us, 0) / periode_us + 1) * periode_us);\n"
     "        auto const reste_us = (*m_echeance - maintenant).to_microseconds();\n"
     "        return reste_us > 1500 ? static_cast<int>((reste_us + 500) / 1000) : 1;\n    }\n\n"
     "    Optional<MonotonicTime> m_echeance;\n\n"
     "    int fallback_interval_ms() const\n    {\n", 1),
    ("#include <LibCore/Timer.h>\n",
     "#include <AK/Time.h>\n#include <LibCore/Timer.h>\n", 1),
]

if MARQUE not in data:
    for ancien, nouveau, attendu in REMPLACEMENTS:
        if data.count(ancien) != attendu:
            raise SystemExit("cadence affichage : motif introuvable dans VSyncScheduler.cpp : " + ancien.strip())
        data = data.replace(ancien, nouveau)
    fichier.write_text(data)

print("Compositor : battement a echeances fixes")
