#!/bin/bash
# Agent du terminal (system/agent-core) : tests hote, examen compris.
# `--entraine` refabrique d'abord modele.bin depuis phrases.txt.
#
# Le `.cargo/config.toml` du depot vise la cible noyau (build-std) : on copie
# le crate hors du depot pour tester avec la chaine hote ordinaire.
set -eu
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
cp -r "$RACINE/system/agent-core" "$T/"
rm -rf "$T/agent-core/target"
cd "$T/agent-core"
if [ "${1:-}" = --entraine ]; then
  [ -s modele.bin ] || : > modele.bin
  cargo +nightly-2026-06-01 run --offline -q --release --example entraine -- "$RACINE/system/agent-core/modele.bin"
  cp "$RACINE/system/agent-core/modele.bin" modele.bin
fi
cargo +nightly-2026-06-01 test --offline -q -- --nocapture
