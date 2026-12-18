#!/usr/bin/env bash
# Même binaire Logiciels pour le banc BIOS et le slot signé du LAB.
set -euo pipefail
out=${1:?destination}
opts=()
if [[ -n ${BO_RR_INDEX:-} && -n ${BO_RR_LOGO:-} ]]; then
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    rustc --edition 2021 tools/gui/logo_logiciels.rs -o "$tmp/logo"
    "$tmp/logo" "$BO_RR_LOGO" > "$tmp/logo.h"
    opts=(-include "$tmp/logo.h" -DBO_RR_LOGO)
fi
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police "${opts[@]}" -o "$out" \
    userland/apps/logiciels/logiciels-gui.c
