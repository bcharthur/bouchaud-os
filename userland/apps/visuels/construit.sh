#!/bin/sh
# Construit /bin/visuels-widgets (statique) , les widgets du bureau.
# usage : construit.sh SORTIE_BINAIRE
set -eu
racine=$(cd "$(dirname "$0")/../../.." && pwd)
sortie=$(realpath -m "$1")
obj=$(mktemp -d)
trap 'rm -rf "$obj"' EXIT
cd "$racine"
C=userland/apps/visuels/compat
P=third_party/plutovg
OPTS="-O2 -fPIE -ffunction-sections -fdata-sections -DPLUTOVG_BUILD_STATIC -I $C -I $P/include"
for f in "$P"/source/*.c; do cc $OPTS -c "$f" -o "$obj/$(basename "$f" .c).o"; done
for f in $C/polices.cpp userland/apps/visuels/widgets_app.cpp; do
    c++ -std=c++20 $OPTS -c "$f" -o "$obj/$(basename "$f" .cpp).o"
done
c++ -static-pie -Wl,--gc-sections -s "$obj"/*.o -o "$sortie" -lm -lpthread
