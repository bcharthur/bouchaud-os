#!/usr/bin/env bash
# Même binaire Logiciels pour les bancs et le slot signé du LAB. Les logos sont
# ceux des éditeurs ; celui de RustRover n'est pas dans le dépôt (BO_RR_LOGO).
set -euo pipefail
out=${1:?destination}
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
rustc --edition 2021 -A warnings tools/gui/logo_logiciels.rs -o "$tmp/logo"
logos=(doom src/assets/atelier/apps/doom-104.png)
opts=()
if [[ -n ${BO_RR_INDEX:-} && -n ${BO_RR_LOGO:-} ]]; then
    logos+=(rustrover "$BO_RR_LOGO")
    opts=(-DBO_RR_LOGO)
fi
"$tmp/logo" "${logos[@]}" > "$tmp/logos.h"
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -include "$tmp/logos.h" "${opts[@]}" -o "$out" \
    userland/apps/logiciels/logiciels-gui.c
