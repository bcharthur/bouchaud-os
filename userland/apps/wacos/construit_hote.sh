#!/bin/sh
# Construit le banc hote des widgets WacOS. usage : construit_hote.sh SORTIE
set -eu
racine=$(cd "$(dirname "$0")/../../.." && pwd)
sortie=$1
mkdir -p "$sortie"
C="$racine/userland/apps/wacos/compat"
P="$racine/third_party/plutovg"
for f in "$P"/source/*.c; do
    cc -O2 -ffunction-sections -fdata-sections -DPLUTOVG_BUILD_STATIC -I "$P/include" -c "$f" -o "$sortie/$(basename "$f" .c).o"
done
for f in "$C"/d2d.cpp "$C"/polices.cpp "$C"/compat.cpp "$racine/third_party/wacos/src/shell/liquid.cpp" "$racine/userland/apps/wacos/widgets_hote.cpp"; do
    c++ -std=c++20 -O2 -ffunction-sections -fdata-sections -DPLUTOVG_BUILD_STATIC -I "$C" -I "$P/include" -c "$f" -o "$sortie/$(basename "$f" .cpp).o"
done
c++ -Wl,--gc-sections "$sortie"/*.o -o "$sortie/widgets" -lm -lpthread
