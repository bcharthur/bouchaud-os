#!/usr/bin/env bash
# Même vérificateur de signatures en QEMU et dans l'image système.
set -euo pipefail
out=${1:?usage: build.sh SORTIE LIBZ_A_MUSL}
za=${2:?libz.a musl}
ici=$(cd "$(dirname "$0")" && pwd)
travail=$(mktemp -d)
trap 'rm -rf -- "$travail"' EXIT
rustc --edition 2021 --target x86_64-unknown-linux-musl --crate-type staticlib \
    -C opt-level=2 -C panic=abort -C relocation-model=pic -C lto \
    "$ici/confiance.rs" -o "$travail/libconfiance.a"
musl-gcc -O2 -static-pie -fPIE -Wl,--gc-sections -I "$(dirname "$za")/../usr/include" \
    -o "$out" "$ici/bopkg.c" "$za" "$travail/libconfiance.a" \
    "$(rustc --target x86_64-unknown-linux-musl --print target-libdir)/self-contained/libunwind.a"
