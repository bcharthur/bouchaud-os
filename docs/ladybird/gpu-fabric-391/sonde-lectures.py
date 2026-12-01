"""Relie une copie instrumentée du compositeur ou de WebContent avec les objets du build Ninja."""
import argparse
import os
from pathlib import Path
import shlex
import subprocess
import tempfile


def commande(build, cible):
    ligne = subprocess.check_output(["ninja", "-t", "commands", "-s", cible], cwd=build, text=True)
    return shlex.split(ligne)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    parser.add_argument("sortie", type=Path, help="nouveau fichier, hors du navigateur d'origine")
    parser.add_argument("--depots", action="store_true", help="compter les dépôts dans WebContent")
    args = parser.parse_args()
    build = args.build.resolve()
    sortie = args.sortie.resolve()
    if sortie.exists():
        parser.error("le fichier de sortie existe deja")
    if args.depots:
        service, sonde = "WebContent", "temoin-depots-canvas.cpp"
        symbole = "_ZN3Gfx6Bitmap16create_shareableENS_12BitmapFormatENS_9AlphaTypeENS_4SizeIiEE"
    else:
        service, sonde = "Compositor", "temoin-lectures-canvas.cpp"
        symbole = "_ZN9SkSurface10readPixelsERK8SkPixmapii"
    source = Path(__file__).resolve().with_name(sonde)
    compilation = commande(build, f"Services/{service}/CMakeFiles/{service}.dir/main.cpp.o")
    # Conserver les defines et les chemins de la compilation effective.
    compilation = compilation[:compilation.index("-MD")]
    lien = commande(build, f"bin/{service}")
    if lien[:2] != [":", "&&"] or lien[-2:] != ["&&", ":"]:
        parser.error("commande de lien Ninja inattendue")
    lien = lien[2:-2]
    with tempfile.TemporaryDirectory(dir=sortie.parent) as temporaire:
        objet = Path(temporaire) / "temoin.o"
        subprocess.run([*compilation, "-c", source, "-o", objet], cwd=build, check=True)
        binaire = Path(temporaire) / service
        i = lien.index("-o")
        lien[i:i + 2] = [f"-Wl,--wrap={symbole}", objet, "-o", binaire]
        subprocess.run(lien, cwd=build, check=True)
        subprocess.run(["strip", "--strip-debug", binaire], check=True)
        os.link(binaire, sortie)


if __name__ == "__main__":
    main()
