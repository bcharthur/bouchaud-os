#!/usr/bin/env bash
# BOUCHAUD_SMOOTH_V1 -- construit l'interface de Smooth (/bin/smooth), statique musl.
#
#   build_smooth.sh SORTIE
#
# Verifie d'abord que les sources d'origine sont intactes. Construit HORS de
# l'arbre, comme `build_fichiers.sh`.
set -euo pipefail
SORTIE=${1:?usage: build_smooth.sh SORTIE}
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
( cd "$RACINE/third_party/smooth" && sha256sum --quiet -c SHA256SUMS )
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$RACINE/rust-toolchain.toml")
CIBLE=${BO_SMOOTH_TARGET_DIR:-$RACINE/target/smooth}
rustup target add --toolchain "$TOOLCHAIN" x86_64-unknown-linux-musl >/dev/null 2>&1 || true
( cd / && CARGO_TARGET_DIR="$CIBLE" cargo +"$TOOLCHAIN" build --release -q --locked \
    --manifest-path "$RACINE/userland/apps/smooth/Cargo.toml" --target x86_64-unknown-linux-musl )
mkdir -p "$(dirname "$SORTIE")"
cp "$CIBLE/x86_64-unknown-linux-musl/release/smooth" "$SORTIE"
if [ "$(readelf -lW "$SORTIE" | grep -c 'INTERP' || true)" != 0 ]; then
  echo "SMOOTH_BUILD_REFUS binaire_dynamique $SORTIE" >&2; exit 1
fi
echo "SMOOTH_BUILD_OK sortie=$SORTIE octets=$(stat -c %s "$SORTIE")"
