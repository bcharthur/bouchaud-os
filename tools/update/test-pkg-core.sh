#!/bin/bash
# Bibliotheque d'applications (system/pkg-core) : tests hote.
#
# Le `.cargo/config.toml` du depot vise la cible noyau (build-std) : on copie
# les deux crates hors du depot pour tester avec la chaine hote ordinaire.
set -eu
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/system" "$T/src/net/security/tls"
cp "$RACINE/src/net/security/tls/sha256.rs" "$T/src/net/security/tls/"
cp -r "$RACINE/system/update-core" "$RACINE/system/pkg-core" "$T/system/"
rm -rf "$T/system/pkg-core/target" "$T/system/update-core/target"
cd "$T/system/pkg-core"
echo "== pkg-core (hote) =="
cargo +nightly-2026-06-01 test --offline -q
