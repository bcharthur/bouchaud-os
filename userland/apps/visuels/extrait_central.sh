#!/bin/sh
# Assemble le centre de controle de BouchaudVisuels a partir de SES blocs, copies a
# l'octet pres de central.cpp (fige par SHA256SUMS). Les fonctions qui
# lisaient Windows sont remplacees par centre_app.cpp.
F=third_party/visuels/src/shell/central.cpp
b() { echo "#line $1 \"$F\""; sed -n "$1,$2p" $F; }
cat <<'H'
#include "third_party/visuels/src/shell/shell.h"
#include "third_party/visuels/src/comum/simbolos.h"
#include "third_party/visuels/src/comum/idioma.h"
#include "third_party/visuels/src/comum/nomes.h"
#include "third_party/visuels/src/comum/vidro.h"
#include <algorithm>
#include <array>
#include <atomic>
#include <map>
#include <mutex>
namespace tglass { void Begin(); void Rect(D2D1_RECT_F, float, D2D1_COLOR_F); void End(float, bool); }
namespace veil { void Opacity(float); }
H
b 57 86; b 88 259; b 469 469; b 719 942; b 1150 1187; b 1373 1775
echo '}  // namespace'
