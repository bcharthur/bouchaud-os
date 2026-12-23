#!/usr/bin/env python3
"""BOUCHAUD_LANGUE_BLOCAGE_V1 -- le navigateur parle francais et retire les publicites.

1. Langue : sans reglage, Ladybird annonce l'anglais aux sites et formate dates et
   nombres en anglais. Le systeme est francais : `fr-FR` passe devant, l'anglais
   reste en secours. Un choix fait dans les reglages du navigateur est garde
   (`ui-bouchaud/main.cpp`).
2. Publicites : le moteur de filtres est celui d'upstream ; `main.cpp` lui donne
   les listes de `/usr/share/ladybird/blocage/`.
3. YouTube : `blocage/youtube.js` s'execute avant les scripts de la page, sauf si
   le blocage est coupe dans le menu du navigateur.

Ancres strictes, fail-closed, idempotent.

    prepare-langue-blocage.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-langue-blocage.py <ladybird-worktree>")

racine = Path(sys.argv[1])
MARQUE = "BOUCHAUD_LANGUE_BLOCAGE_V1"
SCRIPT = (Path(__file__).parent / "blocage/youtube.js").read_text(encoding="ascii")

MODIFICATIONS = {
    "Libraries/LibWeb/Loader/ResourceLoader.cpp": [
        ('    , m_preferred_languages({ "en-US"_string })\n',
         '    , m_preferred_languages({ "fr-FR"_string, "fr"_string, "en-US"_string, "en"_string }) // ' + MARQUE + "\n"),
    ],
    "Libraries/LibUnicode/Locale.cpp": [
        ('    return Utf16View { "en"sv };\n',
         "    // " + MARQUE + " : dates et nombres comme le reste du systeme.\n"
         '    static bool const francais = is_locale_available("fr-FR"sv);\n'
         '    return francais ? Utf16View { "fr-FR"sv } : Utf16View { "en"sv };\n'),
    ],
    # Dailymotion refuse toute lecture s'il voit un bloqueur : le site passe
    # sans filtre, annonces comprises, plutot que de ne rien montrer.
    "Libraries/LibWeb/Loader/ContentBlocker.cpp": [
        ("ContentBlocker& ContentBlocker::the()\n",
         "// " + MARQUE + "\n"
         "static bool site_sans_filtre(URL::URL const& page)\n{\n"
         "    if (!page.host().has_value())\n        return false;\n"
         "    auto const hote = page.serialized_host();\n"
         '    return hote == "dailymotion.com"sv || hote.bytes_as_string_view().ends_with(".dailymotion.com"sv);\n}\n\n'
         "ContentBlocker& ContentBlocker::the()\n"),
        ('    if (url.scheme() == "data"sv)\n        return false;\n\n    auto url_string = serialized_url_for_matching(url);\n',
         '    if (url.scheme() == "data"sv || site_sans_filtre(source_url))\n        return false;\n\n    auto url_string = serialized_url_for_matching(url);\n'),
        ("    if (!filtering_enabled() || !m_engine || !m_has_cosmetic_rules)\n        return false;\n",
         "    if (!filtering_enabled() || !m_engine || !m_has_cosmetic_rules || site_sans_filtre(url))\n        return false;\n"),
        ("    if (!filtering_enabled() || !m_engine || !m_has_cosmetic_rules)\n        return {};\n",
         "    if (!filtering_enabled() || !m_engine || !m_has_cosmetic_rules || site_sans_filtre(url))\n        return {};\n"),
    ],
    "Libraries/LibWeb/DOM/Document.cpp": [
        # Pas a la creation du document : tant qu'il n'est pas actif,
        # `ClassicScript::run` rend « do not run » sans rien dire, et le script n'a
        # jamais tourne (Trigkey, 2026-12-23). Ici les scripts viennent d'etre
        # permis, et le parseur n'a pas encore execute ceux de la page.
        ("    m_ready_to_run_scripts = true;\n    if (auto callback = m_deferred_parser_start) {\n",
         "    auto const premiere_fois = !m_ready_to_run_scripts;\n"
         "    m_ready_to_run_scripts = true;\n"
         "    // " + MARQUE + " : annonces de YouTube, retirees avant les scripts de la page.\n"
         "    if (auto const& bloqueur = ContentBlocker::the(); premiere_fois && bloqueur.filtering_enabled() && bloqueur.has_rules() && url().host().has_value()) {\n"
         "        auto const hote = url().serialized_host();\n"
         '        if (hote == "www.youtube.com"sv || hote == "m.youtube.com"sv || hote == "music.youtube.com"sv || hote == "www.youtube-nocookie.com"sv) {\n'
         '            auto const source = Utf16String::from_utf8(R"BOUCHAUD(' + SCRIPT + ')BOUCHAUD"sv);\n'
         '            auto& reglages = HTML::relevant_settings_object(*this);\n'
         '            if (HTML::can_run_script(reglages) == HTML::RunScriptDecision::DoNotRun)\n'
         '                warnln("[LB:BLOCAGE] youtube script=refuse");\n'
         '            (void)HTML::ClassicScript::create("bouchaud-blocage.js", source, reglages, url())->run();\n'
         "        }\n    }\n"
         "    if (auto callback = m_deferred_parser_start) {\n"),
    ],
}

for nom, remplacements in MODIFICATIONS.items():
    fichier = racine / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for ancien, nouveau in remplacements:
        if texte.count(ancien) != 1:
            raise SystemExit(f"langue-blocage : ancre absente ou multiple dans {nom} : {ancien.strip()[:90]!r}")
        texte = texte.replace(ancien, nouveau)
    fichier.write_text(texte, encoding="utf-8")

print("Ladybird : francais par defaut, annonces YouTube retirees")
