#!/usr/bin/env bash
# Assemble toutes les chaines (base musl, Java, Rust, Node + Claude Code).
#   prepare_tout.sh DOSSIER_SORTIE
set -euo pipefail
OUT=${1:?usage: prepare_tout.sh DOSSIER_SORTIE}
ICI=$(cd "$(dirname "$0")" && pwd)
"$ICI/prepare_base.sh" "$OUT"
"$ICI/prepare_java.sh" "$OUT"
"$ICI/prepare_rust.sh" "$OUT"
"$ICI/prepare_claude.sh" "$OUT"
"$ICI/materialise_liens.sh" "$OUT"
