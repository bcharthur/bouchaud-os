#!/usr/bin/env python3
"""BOUCHAUD_XML_ATTRIBUTS_V1 -- `&amp;` dans un attribut XML.

Sans substitution d'entites, libxml2 rend le caractere `&` d'un attribut sous la
forme `&#38;`. LibXML transmettait ce texte tel quel : dans un manifeste DASH,
toute adresse a plusieurs parametres devenait fausse (Vimeo, 2026-12-23 : 400).
La substitution generale reste coupee : elle ouvrirait les entites externes.

    prepare-xml-attributs.py <arbre-ladybird>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-xml-attributs.py <arbre-ladybird>")

fichier = Path(sys.argv[1]) / "Libraries/LibXML/Parser/Parser.cpp"
MARQUE = "BOUCHAUD_XML_ATTRIBUTS_V1"
REMPLACEMENTS = [
    ("static bool is_known_xhtml_public_id(StringView public_id)\n",
     "// " + MARQUE + " : libxml2 ecrit `&#38;` pour `&` dans un attribut.\n"
     "static ByteString valeur_d_attribut(xmlChar const* debut, int longueur)\n{\n"
     '    return xml_char_to_byte_string(debut, longueur).replace("&#38;"sv, "&"sv, ReplaceMode::All);\n}\n\n'
     "static bool is_known_xhtml_public_id(StringView public_id)\n"),
    ("                Utf16String::from_utf8(xml_char_to_string_view(value_begin, value_len)),\n",
     "                Utf16String::from_utf8(valeur_d_attribut(value_begin, value_len)),\n"),
    ("static StringView xml_char_to_string_view(xmlChar const* str, int len)\n{\n"
     "    if (!str || len <= 0)\n        return {};\n"
     "    return StringView(reinterpret_cast<char const*>(str), static_cast<size_t>(len));\n}\n\n", ""),
    ("        auto value = xml_char_to_byte_string(value_begin, value_len);\n",
     "        auto value = valeur_d_attribut(value_begin, value_len);\n"),
]

texte = fichier.read_text(encoding="utf-8")
if MARQUE not in texte:
    for ancien, nouveau in REMPLACEMENTS:
        if texte.count(ancien) != 1:
            raise SystemExit("xml-attributs : ancre absente ou multiple : " + ancien.strip())
        texte = texte.replace(ancien, nouveau)
    fichier.write_text(texte, encoding="utf-8")
print("XML : & rendu dans les attributs")
