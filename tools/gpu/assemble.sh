#!/usr/bin/env bash
# Assemble les programmes du GPU AMD (GFX 9.0c). Sans argument : verifie que
# chaque .bin versionne est bien celui de sa source. `--ecrit` : les refait.
set -euo pipefail
cd "$(dirname "$0")/../../src/drivers/gpu/amd/programmes"
mc=$(command -v llvm-mc || command -v llvm-mc-19 || command -v llvm-mc-20)
oc=$(command -v llvm-objcopy || command -v llvm-objcopy-19 || command -v llvm-objcopy-20)
tmp=$(mktemp -d); trap 'rm -rf -- "$tmp"' EXIT
for s in *.s; do
  "$mc" -arch=amdgcn -mcpu=gfx90c -filetype=obj "$s" -o "$tmp/o"
  "$oc" -O binary -j .text "$tmp/o" "$tmp/b"
  if [ "${1:-}" = --ecrit ]; then cp "$tmp/b" "${s%.s}.bin"
  else cmp "$tmp/b" "${s%.s}.bin"; fi
  echo "PROGRAMME_GPU ${s%.s} octets=$(stat -c %s "$tmp/b")"
done
