#!/usr/bin/env bash
# Le moteur de l'Assistant (llama.cpp, MIT), statique, pour Zen 2 et suivants :
#   userland/apps/assistant/construit.sh DOSSIER
# puis `BOUCHAUD_ASSISTANT=DOSSIER` pour l'assemblage de l'image.
set -euo pipefail
VERSION=b13708
COMMIT=237d04487aef89b40e1b564bda5843308ac71b48
SORTIE=${1:?usage : construit.sh DOSSIER}
ICI=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$SORTIE"; SORTIE=$(cd "$SORTIE" && pwd)
docker run --rm -v "$ICI/moteur:/moteur:ro" -v "$SORTIE:/sortie" -e VERSION=$VERSION -e COMMIT=$COMMIT -e QUI="$(id -u):$(id -g)" \
  alpine:3.23 sh -euc '
  apk add -q build-base cmake git linux-headers ninja
  git clone -q --depth 1 -b $VERSION https://github.com/ggml-org/llama.cpp /llama 2>/dev/null
  [ "$(git -C /llama rev-parse HEAD)" = "$COMMIT" ] || { echo "ASSISTANT_REFUS commit_different" >&2; exit 1; }
  cmake -G Ninja -S /moteur -B /b -DLLAMA=/llama -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
    -DGGML_NATIVE=OFF -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON -DGGML_BMI2=ON -DGGML_OPENMP=OFF -DGGML_LLAMAFILE=OFF \
    -DLLAMA_BUILD_COMMON=OFF -DLLAMA_BUILD_TOOLS=OFF -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_SERVER=OFF \
    "-DCMAKE_CXX_FLAGS=-ffunction-sections -fdata-sections" "-DCMAKE_C_FLAGS=-ffunction-sections -fdata-sections" \
    "-DCMAKE_EXE_LINKER_FLAGS=-static -Wl,--gc-sections" > /b.log 2>&1 || { tail -20 /b.log >&2; exit 1; }
  cmake --build /b --target assistant-moteur > /b.log 2>&1 || { grep -A8 "error" /b.log | head -40 >&2; exit 1; }
  strip -o /sortie/assistant-moteur /b/assistant-moteur
  cp /llama/LICENSE /sortie/LICENCE-llama.cpp
  chown "$QUI" /sortie/assistant-moteur /sortie/LICENCE-llama.cpp'
echo "ASSISTANT_MOTEUR_OK octets=$(stat -c %s "$SORTIE/assistant-moteur") llama.cpp=$VERSION"
