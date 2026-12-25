#!/usr/bin/env python3
"""BOUCHAUD_PERFORMANCE_V1 -- ce que l'indice de Nautile a montre (2026-12-25).

Profil du Trigkey pendant `tools/lab/nautile.py`, chaque point avec sa mesure :

1. Mise en page : un quart du temps de la page partait a remplir de vides les
   colonnes de `WinnerGroups`. Elles s'indexent par identite d'element, et une
   identite retiree n'est jamais rendue ; le budget, lui, ne comptait que les
   elements vivants. Une page qui se redessine le depassait, le cache etait
   vide, puis regonfle a l'element suivant. Le budget compte les identites
   (plafond amont de 64 Mio inchange).
2. WebWorker : chaque worker lisait toutes les polices avant sa premiere ligne
   de JavaScript. Elles se chargent au premier texte dessine, c'est-a-dire
   jamais pour un worker de calcul.
3. Defilement : la fin d'un cran de molette et le defilement doux reclamaient
   un rendu immediat, hors de la cadence de l'ecran. La page se rendait 200
   fois par seconde pour 100 images affichees ; elle passe par `request_frame`.

Ancres strictes, fail-closed, idempotent.

    prepare-performance.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-performance.py <ladybird-worktree>")

racine = Path(sys.argv[1])
MARQUE = "BOUCHAUD_PERFORMANCE_V1"
STYLE = "Libraries/LibWeb/Rust/src/css/style/"

MODIFICATIONS = {
    STYLE + "tree.rs": [
        ("    #[must_use]\n    pub fn is_live(&self, node: StyleNodeID) -> bool {\n",
         "    /// " + MARQUE + " : lignes des colonnes indexees par identite, retirees comprises.\n"
         "    #[must_use]\n    pub fn identity_count(&self) -> u32 {\n"
         "        u32::try_from(self.parent.len() - 1).expect(\"element index space exhausted\")\n    }\n\n"
         "    #[must_use]\n    pub fn is_live(&self, node: StyleNodeID) -> bool {\n"),
    ],
    STYLE + "ordering.rs": [
        ("            connected_element_count: self.tree.connected_element_count(),\n",
         "            // " + MARQUE + " : les colonnes couvrent toutes les identites, le budget aussi.\n"
         "            connected_element_count: self.tree.identity_count(),\n"),
    ],
    "Libraries/LibWeb/Platform/FontPlugin.h": [
        ("    static void install(FontPlugin&);\n",
         "    static void install(FontPlugin&);\n"
         "    // " + MARQUE + " : le greffon se cree au premier usage.\n"
         "    static void install_on_first_use();\n"
         "    static void set_system_font_family_when_used(FlyString);\n"),
    ],
    "Libraries/LibWeb/Platform/FontPlugin.cpp": [
        ("static FontPlugin* s_the;\n",
         "static FontPlugin* s_the;\n"
         "// " + MARQUE + "\n"
         "static bool s_install_on_first_use = false;\n"
         "static Optional<FlyString>& pending_system_font_family()\n{\n"
         "    static NeverDestroyed<Optional<FlyString>> family;\n    return *family;\n}\n"),
        ("    VERIFY(s_the);\n    return *s_the;\n",
         "    if (!s_the && s_install_on_first_use) {\n"
         "        install(*new FontPlugin(false));\n"
         "        if (auto family = move(pending_system_font_family()); family.has_value())\n"
         "            s_the->set_system_font_family(family.release_value());\n"
         "    }\n"
         "    VERIFY(s_the);\n    return *s_the;\n"),
        ("FontPlugin::FontPlugin(bool is_layout_test_mode,",
         "void FontPlugin::install_on_first_use()\n{\n    s_install_on_first_use = true;\n}\n\n"
         "void FontPlugin::set_system_font_family_when_used(FlyString family)\n{\n"
         "    if (s_the)\n        s_the->set_system_font_family(move(family));\n"
         "    else\n        pending_system_font_family() = move(family);\n}\n\n"
         "FontPlugin::FontPlugin(bool is_layout_test_mode,"),
        ("#include <AK/HashTable.h>\n", "#include <AK/HashTable.h>\n#include <AK/NeverDestroyed.h>\n"),
    ],
    "Libraries/LibWeb/HTML/LocalNavigable.cpp": [
        ("    if (queued_any_scrollend_event)\n        main_thread_event_loop().queue_task_to_update_the_rendering();\n",
         "    // " + MARQUE + " : a la cadence de l'ecran, comme toute autre image.\n"
         "    if (queued_any_scrollend_event)\n        document->page().client().request_frame();\n"),
        ("    if (!m_main_thread_smooth_scrolls.is_empty())\n        main_thread_event_loop().queue_task_to_update_the_rendering();\n",
         "    if (!m_main_thread_smooth_scrolls.is_empty()) {\n"
         "        if (auto document = active_document())\n            document->page().client().request_frame();\n    }\n"),
    ],
    "Services/WebWorker/main.cpp": [
        ("    Web::Platform::FontPlugin::install(*new Web::Platform::FontPlugin(false));\n",
         "    // " + MARQUE + "\n    Web::Platform::FontPlugin::install_on_first_use();\n"),
    ],
    "Services/WebWorker/ConnectionFromClient.cpp": [
        ("    Web::Platform::FontPlugin::the().set_system_font_family(FlyString { family });\n",
         "    // " + MARQUE + "\n    Web::Platform::FontPlugin::set_system_font_family_when_used(FlyString { family });\n"),
    ],
}

for nom, remplacements in MODIFICATIONS.items():
    fichier = racine / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for ancien, nouveau in remplacements:
        if texte.count(ancien) != 1:
            raise SystemExit(f"performance : ancre absente ou multiple dans {nom} : {ancien.strip()[:90]!r}")
        texte = texte.replace(ancien, nouveau)
    fichier.write_text(texte, encoding="utf-8")

print("Performance : budget de mise en page par identite, polices des workers au premier texte, defilement a la cadence")
