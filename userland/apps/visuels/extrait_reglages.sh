#!/bin/sh
# Ecrit sur la sortie les blocs intacts de la fenetre Reglages de BouchaudVisuels
# (third_party/visuels/src/ajustes/main.cpp) : etat, briques, controles, barre
# laterale et dessin. Le theme Leopard n'est pas repris.
set -eu
cd "$(dirname "$0")/../../.."
F=third_party/visuels/src/ajustes/main.cpp
b() { echo "#line $1 \"$F\""; sed -n "$1,$2p" $F; }
echo '#include "third_party/visuels/src/ajustes/ajustes.h"'
for h in simbolos idioma semaforo vidro leopard fonte_cjk ajustes_arquivo; do
    echo "#include \"third_party/visuels/src/comum/$h.h\""
done
printf '#include <set>\n#include <mutex>\n#include <atomic>\n'
echo 'namespace { void RenderLeopard() {} }'
b 34 186; b 296 412; b 485 1127
# Sans leurs trois boutons : la fenetre de Bouchaud porte deja les siens.
echo 'void DrawLights(aj::Ctx&) {}'
# Sans leur ligne « Compte » : Bouchaud OS n'en a pas.
b 1148 1196; echo '    y = SEARCH_Y + SEARCH_H + 14 - g_sideScroll;'
b 1224 1314; b 1678 1893
echo '}'
# Leur verre : capsule, coin continu, panneau flottant, contour de fenetre.
F=third_party/visuels/src/finder/tahoe.cpp
echo '#include "third_party/visuels/src/comum/squircle.h"'
b 322 413
