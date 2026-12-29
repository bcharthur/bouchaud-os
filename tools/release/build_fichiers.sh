#!/usr/bin/env bash
# BOUCHAUD_FICHIERS_RING3_V1 -- construit Fichiers (/bin/fichiers-gui).
#
#   build_fichiers.sh SORTIE
#
# Binaire Linux statique (musl, static-pie), Rust std, sans dependance hors du
# depot. Construit HORS de l'arbre, comme `build_bo_ota.sh` : la configuration
# cargo du depot impose build-std et la cible du noyau.
set -euo pipefail
SORTIE=${1:?usage: build_fichiers.sh SORTIE}
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$RACINE/rust-toolchain.toml")
CIBLE=${BO_FICHIERS_TARGET_DIR:-$RACINE/target/fichiers}
rustup target add --toolchain "$TOOLCHAIN" x86_64-unknown-linux-musl >/dev/null 2>&1 || true
( cd / && CARGO_TARGET_DIR="$CIBLE" cargo +"$TOOLCHAIN" build --release -q --locked \
    --manifest-path "$RACINE/userland/apps/fichiers/Cargo.toml" --target x86_64-unknown-linux-musl )
mkdir -p "$(dirname "$SORTIE")"
cp "$CIBLE/x86_64-unknown-linux-musl/release/fichiers-gui" "$SORTIE"
# Un binaire dynamique ne demarrerait pas : aucun chargeur musl garanti.
if [ "$(readelf -lW "$SORTIE" | grep -c 'INTERP' || true)" != 0 ]; then
  echo "FICHIERS_BUILD_REFUS binaire_dynamique $SORTIE" >&2; exit 1
fi
echo "FICHIERS_BUILD_OK sortie=$SORTIE octets=$(stat -c %s "$SORTIE")"
