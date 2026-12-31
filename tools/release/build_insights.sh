#!/usr/bin/env bash
# BOUCHAUD_INSIGHTS_RING3_V1 -- construit Insights (/bin/insights-gui).
#
#   build_insights.sh SORTIE
#
# Binaire Linux statique (musl, static-pie), Rust std, sans dependance hors du
# depot. Construit HORS de l'arbre, comme `build_bo_ota.sh` : la configuration
# cargo du depot impose build-std et la cible du noyau.
set -euo pipefail
SORTIE=${1:?usage: build_insights.sh SORTIE}
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$RACINE/rust-toolchain.toml")
CIBLE=${BO_INSIGHTS_TARGET_DIR:-$RACINE/target/insights}
rustup target add --toolchain "$TOOLCHAIN" x86_64-unknown-linux-musl >/dev/null 2>&1 || true
( cd / && CARGO_TARGET_DIR="$CIBLE" cargo +"$TOOLCHAIN" build --release -q --locked \
    --manifest-path "$RACINE/userland/apps/insights/Cargo.toml" --target x86_64-unknown-linux-musl )
mkdir -p "$(dirname "$SORTIE")"
cp "$CIBLE/x86_64-unknown-linux-musl/release/insights-gui" "$SORTIE"
# Un binaire dynamique ne demarrerait pas : aucun chargeur musl garanti.
if [ "$(readelf -lW "$SORTIE" | grep -c 'INTERP' || true)" != 0 ]; then
  echo "INSIGHTS_BUILD_REFUS binaire_dynamique $SORTIE" >&2; exit 1
fi
echo "INSIGHTS_BUILD_OK sortie=$SORTIE octets=$(stat -c %s "$SORTIE")"
