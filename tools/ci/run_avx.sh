#!/usr/bin/env bash
# BOUCHAUD_AVX_V1 : AVX2 offert au ring 3 et registres YMM conserves.
#   tools/ci/run_avx.sh BOOTIMAGE [SMP]      (KVM requis : TCG n'a pas AVX2 partout)
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=$1; SMP=${2:-4}
T=${AVX_SORTIE:-$(mktemp -d)}; mkdir -p "$T"; [ -n "${AVX_SORTIE:-}" ] || trap 'rm -rf "$T"' EXIT
mkdir -p "$T/scenario/bin"
gcc -O2 -static-pie -fPIE -pthread -Wl,-z,noexecstack tools/userland/avx-probe.c -o "$T/scenario/bin/avx-probe"
echo "/bin/avx-probe ; echo AVX_FIN ; poweroff" > "$T/scenario/autorun"
(cd tools/userland && IMAGE="$T/disque.img" ./mkdisk.sh "$T/scenario") >/dev/null
timeout 240 qemu-system-x86_64 -drive format=raw,file="$BOOT" -drive format=raw,file="$T/disque.img" \
  -m 2048 -smp "$SMP" -accel kvm -cpu host -display none -no-reboot -serial file:"$T/serie.log" &
Q=$!
for _ in $(seq 1 220); do
  # Le shell rejoue la commande (`+ ... echo AVX_FIN`) : attendre le VERDICT, pas ce mot.
  grep -aqE 'AVX_PROBE_(OK|KO|ABSENT)' "$T/serie.log" 2>/dev/null && break
  kill -0 $Q 2>/dev/null || break
  sleep 1
done
kill $Q 2>/dev/null || true; wait $Q 2>/dev/null || true
grep -a 'BOUCHAUD_AVX_ACTIF\|AVX_PROBE' "$T/serie.log" || true
grep -aq 'AVX_PROBE_OK' "$T/serie.log"
