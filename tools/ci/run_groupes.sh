#!/usr/bin/env bash
# BOUCHAUD_GROUPES_PROCESSUS_V1 -- groupes de processus, sessions et ^C d'un pty
# dans le vrai noyau (tools/userland/groupes-probe.c, glibc statique).
#
#   tools/ci/run_groupes.sh BOOTIMAGE [SMP]
#
# Code 0 si GROUPES_PROBE_OK sans faute noyau. BO_QEMU_KVM=1 impose KVM.
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_groupes.sh BOOTIMAGE [SMP]}
SMP=${2:-2}
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
gcc -O2 -static-pie -fPIE -Wl,-z,noexecstack tools/userland/groupes-probe.c -o "$T/groupes-probe"
mkdir -p "$T/scenario/bin"
cp "$T/groupes-probe" "$T/scenario/bin/"
cp "$BOOT" "$T/boot.bin"
echo "echo GROUPES_BANC ; /bin/groupes-probe ; echo GROUPES_FIN" > "$T/scenario/autorun"
(cd tools/userland && IMAGE="$T/probe.img" ./mkdisk.sh "$T/scenario" >/dev/null)
accel=(-accel tcg -cpu max)
if [ "${BO_QEMU_KVM:-0}" = 1 ]; then
  test -r /dev/kvm && test -w /dev/kvm || { echo 'KVM indisponible' >&2; exit 1; }
  accel=(-accel kvm -cpu host)
fi
set +e
timeout 600 qemu-system-x86_64 \
  -drive format=raw,file="$T/boot.bin" \
  -drive format=raw,file="$T/probe.img" \
  -m 1024 -smp "$SMP" "${accel[@]}" -display none -no-reboot \
  -netdev user,id=net0 -device e1000,netdev=net0 \
  -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
  -serial file:"$T/serie.log"
code=$?
set -e
sed 's/\x1b\[[0-9;]*[A-Za-z]//g' "$T/serie.log" > "$T/emis.log"
if [ -n "${GROUPES_JOURNAL:-}" ]; then cp "$T/emis.log" "$GROUPES_JOURNAL"; fi
grep -aE '^  (ok|ECHEC) |GROUPES_PROBE_[A-Z]+.*' "$T/emis.log" || true
[ "$code" -ne 124 ] || { echo 'QEMU : delai depasse' >&2; exit 1; }
if grep -aqE '\*\*\* KERNEL PANIC \*\*\*|DOUBLE FAULT|panicked at' "$T/serie.log"; then
  echo 'faute noyau pendant la sonde' >&2
  grep -aE -A6 'KERNEL PANIC|panicked at' "$T/serie.log" | awk 'NR<=20' >&2
  exit 1
fi
grep -aq '^GROUPES_PROBE_OK' "$T/emis.log"
