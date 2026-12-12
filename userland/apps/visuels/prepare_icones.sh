#!/bin/sh
# BOUCHAUD_VISUELS_ICONES_V1 : les icones d'origine de BouchaudVisuels, si on les a.
#
# Elles ne sont PAS dans le depot : leur archive dit « usage personnel, ne pas
# distribuer » (SF Symbols d'Apple, packs d'icones tiers). On les lit dans
# $BOUCHAUD_VISUELS_ICONES (defaut ~/.local/share/bouchaud-os/visuels-icones) et on
# les depose dans le systeme construit pour CETTE machine. Absentes, le systeme
# garde les icones d'Atelier.
#
# usage : prepare_icones.sh DESTINATION
set -eu
racine=$(cd "$(dirname "$0")/../../.." && pwd)
src=${BOUCHAUD_VISUELS_ICONES:-$HOME/.local/share/bouchaud-os/visuels-icones}
dest=$(realpath -m "$1")
if [ ! -d "$src/simbolos" ]; then
    echo "VISUELS_ICONES absentes ($src) : icones d'Atelier"
    exit 0
fi
obj=$(mktemp -d)
trap 'rm -rf "$obj"' EXIT
P="$racine/third_party/plutovg"
cc -O2 -DPLUTOVG_BUILD_STATIC -I "$P/include" "$racine/userland/apps/visuels/redimensionne.c" "$P"/source/*.c -o "$obj/redimensionne" -lm
mkdir -p "$dest/simbolos" "$dest/dock"
cp "$src"/simbolos/*.svg "$dest/simbolos/"
# Rang de la tuile (src/gui/icones.rs) : nom que BouchaudVisuels cherche.
n=0
while IFS=: read -r rang nom; do
    # L'ordre de leur ui::PackIcon en theme Tahoe : extra, tahoe, sequoia.
    for jeu in extra tahoe sequoia; do
        if [ -f "$src/$jeu/$nom.png" ]; then
            for cote in 18 48 56 64 72 104; do
                "$obj/redimensionne" "$src/$jeu/$nom.png" "$dest/dock/$rang-$cote.png" "$cote"
            done
            n=$((n + 1))
            break
        fi
    done
done <<'LISTE'
0:Safari
1:Calculator
2:Terminal
3:Finder
4:TextEdit
5:Settings
6:Notes
7:Stocks
8:Activity Monitor
9:Console
10:Settings
12:Launchpad
LISTE
echo "VISUELS_ICONES dock=$n symboles=$(ls "$dest/simbolos" | wc -l)"
