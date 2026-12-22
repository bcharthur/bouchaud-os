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
    "Libraries/LibWeb/DOM/Document.cpp": [
        ("    // 22. Return document.\n    return document;\n",
         "    // " + MARQUE + " : annonces de YouTube, retirees avant les scripts de la page.\n"
         "    if (auto const& bloqueur = ContentBlocker::the(); bloqueur.filtering_enabled() && bloqueur.has_rules() && document->url().host().has_value()) {\n"
         "        auto const hote = document->url().serialized_host();\n"
         '        if (hote == "www.youtube.com"sv || hote == "m.youtube.com"sv || hote == "music.youtube.com"sv || hote == "www.youtube-nocookie.com"sv) {\n'
         '            auto const source = Utf16String::from_utf8(R"BOUCHAUD(' + SCRIPT + ')BOUCHAUD"sv);\n'
         '            (void)HTML::ClassicScript::create("bouchaud-blocage.js", source, HTML::relevant_settings_object(*window), document->url())->run();\n'
         "        }\n    }\n\n"
         "    // 22. Return document.\n    return document;\n"),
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
