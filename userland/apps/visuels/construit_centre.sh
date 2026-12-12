#!/bin/sh
# Construit /bin/visuels-centre (statique) depuis les blocs intacts de BouchaudVisuels.
# usage : construit_centre.sh SORTIE_BINAIRE
set -eu
racine=$(cd "$(dirname "$0")/../../.." && pwd)
sortie=$(realpath -m "$1")
obj=$(mktemp -d)
trap 'rm -rf "$obj"' EXIT
cd "$racine"
(cd third_party/visuels && sha256sum -c --quiet SHA256SUMS)  # leur code, intact
C=userland/apps/visuels/compat
P=third_party/plutovg
sh userland/apps/visuels/extrait_central.sh > "$obj/central_extrait.inc"
OPTS="-O2 -fPIE -ffunction-sections -fdata-sections -DPLUTOVG_BUILD_STATIC -I . -I $C -I $P/include -I $obj"
for f in "$P"/source/*.c; do cc $OPTS -c "$f" -o "$obj/$(basename "$f" .c).o"; done
for f in $C/d2d.cpp $C/polices.cpp $C/compat.cpp third_party/visuels/src/shell/liquid.cpp third_party/visuels/src/shell/anim.cpp userland/apps/visuels/centre_app.cpp; do
    c++ -std=c++20 $OPTS -c "$f" -o "$obj/$(basename "$f" .cpp).o"
done
c++ -static-pie -Wl,--gc-sections -s "$obj"/*.o -o "$sortie" -lm -lpthread
