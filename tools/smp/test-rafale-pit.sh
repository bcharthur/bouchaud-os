#!/bin/bash
# Tics de rattrapage du PIT apres un masquage du BSP : decisions pures (hote).
set -eu
cd "$(dirname "$0")/../.."
SORTIE=${TMPDIR:-/tmp}/bo-test-rafale-pit
rustc --edition 2021 --test -O -o "$SORTIE" tools/smp/test_rafale_pit.rs
"$SORTIE"
rm -f "$SORTIE"
