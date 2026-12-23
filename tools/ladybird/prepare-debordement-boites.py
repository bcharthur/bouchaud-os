#!/usr/bin/env python3
"""BOUCHAUD_DEBORDEMENT_BOITES_V1 -- retirer un element ne tue plus la page.

Le calcul du debordement garde, d'une mise en page a l'autre, une table de
pointeurs vers les boites. Retirer un element en flux detache sa boite sans
reconstruire l'arbre (`Node::remove`) ; la mise en page partielle qui suit
relisait la table, donc une boite liberee : l'assertion fermait l'onglet
(Dailymotion, 2026-12-23). Toute boite detachee perime desormais la table, qui
est refaite avant d'etre relue.

    prepare-debordement-boites.py <arbre-ladybird>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-debordement-boites.py <arbre-ladybird>")

MARQUE = "BOUCHAUD_DEBORDEMENT_BOITES_V1"
WEB = Path(sys.argv[1]) / "Libraries/LibWeb"

TABLE = "    Layout::ContainedBoxesMap m_scrollable_overflow_contained_boxes_from_last_layout;\n"
PUBLIC = "    void schedule_scrollable_overflow_recalculation(Layout::Node const&);\n"
PLEIN = "    if (needs_full_recalculation) {\n        m_scrollable_overflow_contained_boxes_from_last_layout ="
REFAITE = ("    if (layout_tree_changed == LayoutTreeChanged::Yes && !m_needs_full_scrollable_overflow_recalculation)\n"
           "        m_scrollable_overflow_contained_boxes_from_last_layout = Layout::collect_scrollable_overflow_contained_boxes(*m_layout_root);\n")
DETACHE = "void Node::prepare_for_detach_from_layout_tree()\n{\n"

for nom, remplacements in {
    "DOM/Document.h": [
        (TABLE, TABLE + "    bool m_scrollable_overflow_contained_boxes_are_stale { false };\n"),
        (PUBLIC, "    // " + MARQUE + " : une boite quitte l'arbre.\n"
                 "    void layout_node_was_detached() { m_scrollable_overflow_contained_boxes_are_stale = true; }\n" + PUBLIC),
    ],
    "DOM/Document.cpp": [
        # Refaite une seule fois, au moment de la relire.
        (REFAITE, "    if (layout_tree_changed == LayoutTreeChanged::Yes)\n"
                  "        m_scrollable_overflow_contained_boxes_are_stale = true;\n"),
        (PLEIN, "    // " + MARQUE + " : jamais de boite liberee dans la table.\n"
                "    if (exchange(m_scrollable_overflow_contained_boxes_are_stale, false) && !needs_full_recalculation)\n"
                "        m_scrollable_overflow_contained_boxes_from_last_layout = Layout::collect_scrollable_overflow_contained_boxes(*m_layout_root);\n\n" + PLEIN),
    ],
    "Layout/Node.cpp": [
        (DETACHE, DETACHE + "    document().layout_node_was_detached(); // " + MARQUE + "\n"),
    ],
}.items():
    fichier = WEB / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for ancien, nouveau in remplacements:
        if texte.count(ancien) != 1:
            raise SystemExit("debordement-boites : ancre absente ou multiple dans " + nom + " : " + ancien.strip()[:60])
        texte = texte.replace(ancien, nouveau)
    fichier.write_text(texte, encoding="utf-8")
print("Debordement : la table des boites est refaite des qu'une boite est detachee")
