#!/usr/bin/env python3
"""BOUCHAUD_ETAPES_V1 -- ou passe le temps du fil principal d'une page.

`[LB:PAGE]` dit combien coute un rendu, pas ce qui coute. `[LB:ETAPES]` suit la
meme ligne, une fois par seconde, et separe : style, mises en page completes et
partielles (dont celles forcees par un script, avec la raison la plus chere),
construction de l'arbre, suites de la mise en page, enregistrement de l'image,
ramasse-miettes, arrivee des polices web. Les durees sont en microsecondes sur la fenetre ecoulee.
Ce que ces etapes n'expliquent pas est du JavaScript ou de l'attente.

Ancres strictes, fail-closed, idempotent.

    prepare-etapes.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-etapes.py <ladybird-worktree>")

racine = Path(sys.argv[1])
MARQUE = "BOUCHAUD_ETAPES_V1"

ENTETE = """#pragma once
// BOUCHAUD_ETAPES_V1 : compteurs du fil principal, lus par [LB:ETAPES].
#include <AK/Time.h>
#include <AK/Types.h>

namespace AK::Etapes {

struct Etape {
    i64 nombre { 0 };
    i64 duree_us { 0 };
    i64 pire_us { 0 };
};

struct Releve {
    Etape style, completes, partielles, forcees, arbre, moteur, suites, image, miettes, polices;
    i64 raisons_us[96] {};
};

inline thread_local Releve releve;

class Chrono {
public:
    explicit Chrono(Etape& etape)
        : m_etape(etape)
        , m_debut(MonotonicTime::now())
    {
    }
    ~Chrono()
    {
        auto const duree = ecoule_us();
        ++m_etape.nombre;
        m_etape.duree_us += duree;
        if (duree > m_etape.pire_us)
            m_etape.pire_us = duree;
    }
    i64 ecoule_us() const { return (MonotonicTime::now() - m_debut).to_microseconds(); }

private:
    Etape& m_etape;
    MonotonicTime m_debut;
};

}
"""

INCLUSION = "#include <AK/Etapes.h> // " + MARQUE + "\n"

MODIFICATIONS = {
    "Libraries/LibGC/Heap.cpp": [
        ("    VERIFY(!m_collecting_garbage);\n\n    finish_pending_incremental_sweep();\n",
         "    VERIFY(!m_collecting_garbage);\n    AK::Etapes::Chrono const chrono { AK::Etapes::releve.miettes };\n\n    finish_pending_incremental_sweep();\n"),
        ("#include <AK/", INCLUSION + "#include <AK/"),
    ],
    "Libraries/LibWeb/CSS/UpdateStyle.cpp": [
        ("void Document::update_style()\n{\n",
         "void Document::update_style()\n{\n    AK::Etapes::Chrono const chrono { AK::Etapes::releve.style };\n"),
        ("#include <AK/", INCLUSION + "#include <AK/"),
    ],
    "Libraries/LibWeb/CSS/FontComputer.cpp": [
        ("void FontComputer::clear_computed_font_cache(Utf16FlyString const& family_name)\n{\n",
         "void FontComputer::clear_computed_font_cache(Utf16FlyString const& family_name)\n{\n    AK::Etapes::Chrono const chrono { AK::Etapes::releve.polices };\n"),
        ("#include <AK/", INCLUSION + "#include <AK/"),
    ],
    "Libraries/LibWeb/HTML/LocalNavigable.cpp": [
        ("        display_list = document->record_display_list(paint_config, m_display_list_resource_storage, Painting::PaintCommandCacheMode::ReadWrite);\n",
         "        {\n            AK::Etapes::Chrono const chrono { AK::Etapes::releve.image };\n"
         "            display_list = document->record_display_list(paint_config, m_display_list_resource_storage, Painting::PaintCommandCacheMode::ReadWrite);\n        }\n"),
        ("#include <AK/", INCLUSION + "#include <AK/"),
    ],
    "Libraries/LibWeb/DOM/Document.cpp": [
        ("        auto registered_partial_relayout_roots = m_partial_relayout_invalidation.take_registered_roots();\n",
         "        auto const etape_debut = MonotonicTime::now();\n"
         "        bool etape_partielle = false;\n"
         "        ScopeGuard const etape_mesure = [&] {\n"
         "            auto const duree = (MonotonicTime::now() - etape_debut).to_microseconds();\n"
         "            auto noter = [&](AK::Etapes::Etape& etape) {\n"
         "                ++etape.nombre;\n                etape.duree_us += duree;\n                etape.pire_us = max(etape.pire_us, duree);\n            };\n"
         "            noter(etape_partielle ? AK::Etapes::releve.partielles : AK::Etapes::releve.completes);\n"
         "            if (reason != UpdateLayoutReason::HTMLEventLoopRenderingUpdate) {\n"
         "                noter(AK::Etapes::releve.forcees);\n"
         "                AK::Etapes::releve.raisons_us[to_underlying(reason)] += duree;\n            }\n        };\n"
         "        auto registered_partial_relayout_roots = m_partial_relayout_invalidation.take_registered_roots();\n"),
        ("        case PartialRelayoutResult::Done:\n            return;\n        case PartialRelayoutResult::NeedsAnotherLayoutPass:\n            continue;\n",
         "        case PartialRelayoutResult::Done:\n            etape_partielle = true;\n            return;\n        case PartialRelayoutResult::NeedsAnotherLayoutPass:\n            etape_partielle = true;\n            continue;\n"),
        ("            auto tree_build_result = Layout::build_layout_tree(*this);\n            m_layout_root",
         "            AK::Etapes::Chrono const chrono { AK::Etapes::releve.arbre };\n            auto tree_build_result = Layout::build_layout_tree(*this);\n            m_layout_root"),
        ("        bridge.run_root_layout(\n            *m_layout_root,\n            viewport_rect.width(),\n            viewport_rect.height(),\n            should_collect_devtools_layout_data);\n",
         "        {\n            AK::Etapes::Chrono const chrono { AK::Etapes::releve.moteur };\n            bridge.run_root_layout(\n                *m_layout_root,\n                viewport_rect.width(),\n                viewport_rect.height(),\n                should_collect_devtools_layout_data);\n        }\n"),
        ("        after_layout_commit(LayoutTreeChanged::Yes);\n",
         "        {\n            AK::Etapes::Chrono const chrono { AK::Etapes::releve.suites };\n            after_layout_commit(LayoutTreeChanged::Yes);\n        }\n"),
        ("#include <AK/", INCLUSION + "#include <AK/"),
    ],
    "Libraries/LibWeb/HTML/EventLoop/EventLoop.cpp": [
        ("            depuis = fin;\n            rendus = total_us = pire_us = 0;\n",
         "            auto& e = AK::Etapes::releve; // " + MARQUE + "\n"
         "            size_t chere = 0;\n"
         "            for (size_t i = 1; i < array_size(e.raisons_us); ++i)\n"
         "                chere = e.raisons_us[i] > e.raisons_us[chere] ? i : chere;\n"
         "            warnln(\"[LB:ETAPES] style={}/{}/{} completes={}/{}/{} partielles={}/{}/{} forcees={}/{}/{} raison={}:{} arbre={}/{}/{} moteur={}/{}/{} suites={}/{}/{} image={}/{}/{} miettes={}/{}/{} polices={}/{}/{}\",\n"
         + "".join(f"                e.{n}.nombre, e.{n}.duree_us, e.{n}.pire_us,\n" for n in ("style", "completes", "partielles", "forcees"))
         + "                e.raisons_us[chere] ? DOM::to_string(static_cast<DOM::UpdateLayoutReason>(chere)) : u\"-\"sv, e.raisons_us[chere],\n"
         + ",\n".join(f"                e.{n}.nombre, e.{n}.duree_us, e.{n}.pire_us" for n in ("arbre", "moteur", "suites", "image", "miettes", "polices"))
         + ");\n            e = {};\n"
         "            depuis = fin;\n            rendus = total_us = pire_us = 0;\n"),
        ("#include <AK/Time.h>\n", "#include <AK/Time.h>\n" + INCLUSION),
    ],
}

entete = racine / "AK/Etapes.h"
if not entete.exists() or entete.read_text(encoding="utf-8") != ENTETE:
    entete.write_text(ENTETE, encoding="utf-8")

for nom, remplacements in MODIFICATIONS.items():
    fichier = racine / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for ancien, nouveau in remplacements:
        # La premiere inclusion d'AK sert de repere ; toute autre ancre est unique.
        if ancien == "#include <AK/":
            if ancien not in texte:
                raise SystemExit(f"etapes : aucune inclusion d'AK dans {nom}")
            texte = texte.replace(ancien, nouveau, 1)
            continue
        if texte.count(ancien) != 1:
            raise SystemExit(f"etapes : ancre absente ou multiple ({texte.count(ancien)}) dans {nom} : {ancien.strip()[:90]!r}")
        texte = texte.replace(ancien, nouveau)
    fichier.write_text(texte, encoding="utf-8")
