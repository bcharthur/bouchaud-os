#!/usr/bin/env python3
"""Skia choisit ses routines selon le processeur : encore faut-il le lui demander.

BOUCHAUD_SKIA_INIT_V1

`SkOpts::Init()` range dans des pointeurs de fonctions la meilleure variante
du processeur (AVX2 « ml3 », AVX-512 « ml4 ») ; il n'est appele que par
`SkGraphics::Init()`. Ni Ladybird amont ni Bouchaud ne l'appelaient : le
Compositor dessinait en SSE2 (profil du Trigkey pendant une video YouTube :
100 % dans `sse2::lowp::bilerp_clamp_8888`, `gather_8888`, `rect_memset32`),
alors que les variantes AVX2 sont dans le binaire.

Une ligne, au debut de `ladybird_main` du Compositor. Ancre stricte,
fail-closed, idempotent.
"""
import sys
from pathlib import Path

MARQUEUR = "BOUCHAUD_SKIA_INIT_V1"


def remplace(chemin: Path, ancre: str, nouveau: str) -> None:
    texte = chemin.read_text(encoding="utf-8")
    if MARQUEUR in texte:
        return
    if texte.count(ancre) != 1:
        raise SystemExit(f"skia init : ancre introuvable ou ambigue dans {chemin} :\n{ancre}")
    chemin.write_text(texte.replace(ancre, nouveau, 1), encoding="utf-8")


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: prepare-skia-init.py <arbre-ladybird>", file=sys.stderr)
        return 2
    main_cpp = Path(sys.argv[1]).resolve() / "Services/Compositor/main.cpp"
    remplace(
        main_cpp,
        "#include <LibWebView/Utilities.h>\n",
        "#include <LibWebView/Utilities.h>\n"
        "// Declaration locale : la cible Compositor ne voit pas les en-tetes Skia.\n"
        "class SkGraphics { public: static void Init(); };\n",
    )
    remplace(
        main_cpp,
        "    AK::set_rich_debug_enabled(true);\n",
        f"    // {MARQUEUR} : choisit les routines AVX2 de Skia (sans cet appel, SSE2).\n"
        "    SkGraphics::Init();\n"
        "    AK::set_rich_debug_enabled(true);\n",
    )
    print(f"{MARQUEUR} applique : {main_cpp}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
