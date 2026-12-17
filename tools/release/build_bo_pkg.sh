#!/usr/bin/env bash
# BOUCHAUD_PAQUETS_V1 -- construit le gestionnaire de paquets de l anneau 3 (/bin/bo-pkg).
#
#   build_bo_pkg.sh SORTIE [--banc]
#
# --banc : feature `banc` (cles et emplacements de test) ; jamais livre.
#
# Binaire Linux statique (musl, static-pie), Rust std, avec la pile TLS du
# depot (system/tls-core : les fichiers du noyau) et system/pkg-core.
#
# Construit HORS de l'arbre : la configuration cargo du depot (.cargo/
# config.toml) impose build-std et la cible du noyau a tout ce qui s'y
# compile, et la decouverte de configuration suit le repertoire courant.
set -euo pipefail
SORTIE=${1:?usage: build_bo_pkg.sh SORTIE [--banc]}
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$RACINE/rust-toolchain.toml")
FEATURES=()
if [ "${2:-}" = --banc ]; then FEATURES=(--features banc); fi
rustup target add --toolchain "$TOOLCHAIN" x86_64-unknown-linux-musl >/dev/null 2>&1 || true
CIBLE=${BO_PKG_TARGET_DIR:-$RACINE/target/bo-pkg}
( cd / && CARGO_TARGET_DIR="$CIBLE" cargo +"$TOOLCHAIN" build --release -q \
    --manifest-path "$RACINE/userland/apps/paquets/Cargo.toml" \
    --target x86_64-unknown-linux-musl "${FEATURES[@]}" )
mkdir -p "$(dirname "$SORTIE")"
cp "$CIBLE/x86_64-unknown-linux-musl/release/bo-pkg" "$SORTIE"
# Un binaire dynamique ne demarrerait pas (aucun chargeur musl dans le systeme).
# (grep -c lit tout : aucun SIGPIPE du producteur sous pipefail.)
if [ "$(readelf -lW "$SORTIE" | grep -c 'INTERP' || true)" != 0 ]; then
  echo "BO_PKG_BUILD_REFUS binaire_dynamique $SORTIE" >&2; exit 1
fi
echo "BO_PKG_BUILD_OK sortie=$SORTIE octets=$(stat -c %s "$SORTIE") banc=$([ "${2:-}" = --banc ] && echo 1 || echo 0) sha256=$(sha256sum "$SORTIE" | cut -c1-16)"
