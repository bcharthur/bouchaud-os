#!/bin/bash
# Icones : echelle, cadrage, formes, HiDPI, cache (hote).
set -eu
cd "$(dirname "$0")/../.."
SORTIE=${TMPDIR:-/tmp}/bo-test-icone-image
echo "== icone_image (hote) =="
rustc --edition 2021 --test -O -o "$SORTIE" tools/gui/test_icone_image.rs
"$SORTIE"
rm -f "$SORTIE"
