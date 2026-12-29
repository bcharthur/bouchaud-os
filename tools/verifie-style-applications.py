#!/usr/bin/env python3
"""Une application ne choisit pas ses couleurs : elle demande un role a Atelier.

Refuse toute teinte ecrite en dur dans une application ring 3 qui dessine avec
`composants.h`. Une teinte a elle ne suit ni l'apparence claire ou sombre, ni un
changement de charte.

    python3 tools/verifie-style-applications.py [--test]
"""
from pathlib import Path
import re
import sys

RACINE = Path(__file__).resolve().parents[1]
TEINTE = re.compile(r"\b0x(?:[fF]{2}|00)?[0-9a-fA-F]{6}\b")
COMMENTAIRE = re.compile(r'"(?:\\.|[^"\\])*"|/\*.*?\*/|//[^\n]*', re.S)
# Des bornes et des masques, pas des couleurs.
PAS_UNE_TEINTE = {
    ("notes/edition.h", "0x10ffff"),    # dernier caractere Unicode
    ("xbridge/xbridge.c", "0xffffff"),  # masque : le pixel est-il peint ?
}


def dessine(source: str) -> bool:
    return "at_debut" in source or "AT_ENCRE" in source


def teintes(source: str) -> list[tuple[int, str]]:
    """PURE. (ligne, teinte) hors commentaires et chaines."""
    nu = COMMENTAIRE.sub(lambda m: re.sub(r"[^\n]", " ", m[0]), source)
    return [(nu.count("\n", 0, m.start()) + 1, m[0]) for m in TEINTE.finditer(nu)]


def controle(fichiers: dict[str, str]) -> list[str]:
    """PURE. `fichiers` : chemin sous userland/apps -> contenu."""
    applications = {nom.split("/")[0] for nom, source in fichiers.items() if dessine(source)}
    if not applications:
        return ["aucune application Atelier trouvee : la garde ne regarde rien"]
    return [
        f"userland/apps/{nom}:{ligne} : {teinte} en dur ; demander un role (AT_...) a composants.h"
        for nom, source in sorted(fichiers.items()) if nom.split("/")[0] in applications
        for ligne, teinte in teintes(source) if (nom, teinte.lower()) not in PAS_UNE_TEINTE
    ]


def test() -> None:
    bon = "at_debut(); at_pave(t, 0, 0, 1, 1, 0, AT_ACCENT, 255); /* 0x123456 */ // 0xffffff\n"
    assert controle({"a/a.c": bon}) == []
    assert controle({"a/a.c": bon + "x = 0xff8800;"}) != []
    assert ":2 " in controle({"a/a.c": bon + "x = 0xff8800;"})[0]
    assert controle({"a/a.c": bon, "a/b.h": "#define C 0x264f78"}) != []
    assert controle({"a/a.c": bon, "b/b.c": "int masque = 0xffffff;"}) == []
    assert controle({"b/b.c": "int masque = 0xffffff;"}) != []


def main() -> int:
    test()
    if "--test" in sys.argv:
        print("ok  verifie-style-applications : 6 temoins")
        return 0
    base = RACINE / "userland/apps"
    fichiers = {str(f.relative_to(base)): f.read_text(encoding="utf-8", errors="replace")
                for f in base.rglob("*") if f.suffix in (".c", ".h")}
    erreurs = controle(fichiers)
    for e in erreurs:
        print("erreur:", e, file=sys.stderr)
    if not erreurs:
        print("ok  applications Atelier : aucune teinte en dur")
    return 1 if erreurs else 0


if __name__ == "__main__":
    raise SystemExit(main())
