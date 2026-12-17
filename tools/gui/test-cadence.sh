#!/bin/bash
# Tests d'unite de la cadence de composition a phase fixe (hote).
set -eu
cd "$(dirname "$0")/../.."
SORTIE=${TMPDIR:-/tmp}/bo-test-cadence
echo "== cadence de composition a phase fixe (hote) =="
rustc --edition 2021 --test -O -o "$SORTIE" tools/gui/test_cadence.rs
"$SORTIE" --nocapture
rm -f "$SORTIE"
