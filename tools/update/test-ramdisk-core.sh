#!/bin/bash
# Decompression du systeme d'un slot (system/ramdisk-core) : tests hote.
#
# Le `.cargo/config.toml` du depot vise la cible noyau (build-std) : on copie
# la crate hors du depot pour tester avec la chaine hote ordinaire.
set -eu
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/system"
cp -r "$RACINE/system/ramdisk-core" "$T/system/"
rm -rf "$T/system/ramdisk-core/target"
cd "$T/system/ramdisk-core"
echo "== ramdisk-core (hote) =="
cargo +nightly-2026-06-01 test -q
